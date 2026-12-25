// Port of KiCad 10.0.8 common/libeval_compiler/libeval_compiler.cpp (prepareTree, squashParamList, COMPILER::generateUCode).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::compiler::{
    CompilationStage, Compiler, TR_ARG_LIST, TR_IDENTIFIER, TR_NULL, TR_NUMBER, TR_STRING, TR_STRUCT_REF, TR_UNIT, TreeNode,
};
use super::units::{EdaUnits, double_value_from_string};
use super::value::{Value, VarType};
use super::vm::{
    Context, EnvFamily, TR_OP_BOOL_AND, TR_OP_BOOL_OR, TR_OP_FUNC_CALL, TR_OP_JNZ, TR_OP_JZ, TR_OP_METHOD_CALL, TR_UOP_PUSH_VALUE,
    TR_UOP_PUSH_VAR, Ucode, Uop,
};

impl<F: EnvFamily> Compiler<F> {
    fn text_of(&self, node: usize) -> String {
        self.nodes[node].text.clone().unwrap_or_default()
    }

    fn prepare_tree(&mut self, node: usize) {
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            self.nodes[node].is_visited = false;
            pending.extend(self.nodes[node].leaf.into_iter().flatten());
        }
    }

    fn squash_param_list(&self, root: Option<usize>) -> Vec<usize> {
        let mut args = Vec::new();
        let mut next = root;
        while let Some(node) = next {
            let tree = &self.nodes[node];
            if tree.op != TR_ARG_LIST && (tree.op != TR_NULL || root != Some(node)) {
                args.push(node);
                break;
            }
            let [rest, last] = tree.leaf;
            args.extend(last);
            next = rest;
        }

        args.reverse();
        args
    }

    fn set_value_uop(&mut self, node: usize, value: f64, units: EdaUnits) {
        let mut val = Value::from_f64(value);
        val.set_units(units);
        self.finish(node, Uop::with_value(TR_UOP_PUSH_VALUE, val));
    }

    fn finish(&mut self, node: usize, uop: Uop<F>) {
        let node = &mut self.nodes[node];
        node.uop = Some(uop);
        node.is_terminal = true;
    }

    fn mark_visited(&mut self, nodes: &[usize]) {
        for &node in nodes {
            self.nodes[node].is_visited = true;
        }
    }

    fn codegen_error(&mut self, message: &str, pos: i32) {
        self.report_error(CompilationStage::Codegen, message, Some(pos));
    }

    fn text_start(&self, node: usize) -> i32 {
        let node = &self.nodes[node];
        node.src_pos - node.text.as_ref().map_or(0, |text| text.chars().count() as i32)
    }
}

impl<F: EnvFamily> Compiler<F> {
    pub(super) fn generate_ucode(&mut self, code: &mut Ucode<F>, preflight: &mut Context<'_, F>) -> bool {
        let mut stack: Vec<usize> = Vec::new();
        let mut numeric_value_count = 0;
        let mut missing_units_msg = String::new();
        let mut missing_units_src_pos = 0;
        let mut sc_jumps: HashMap<usize, usize> = HashMap::new();

        let Some(root) = self.tree else {
            code.add_op(Uop::with_value(TR_UOP_PUSH_VALUE, Value::from_f64(1.0)));
            return true;
        };

        self.prepare_tree(root);
        stack.push(root);

        while let Some(&node) = stack.last() {
            match self.nodes[node].op {
                TR_OP_FUNC_CALL => {
                    if self.nodes[node].uop.is_none() {
                        self.codegen_error("Unknown parent of function parameters", self.nodes[node].src_pos);
                        self.set_value_uop(node, 0.0, EdaUnits::Unscaled);
                    }
                    self.nodes[node].is_terminal = true;
                }

                TR_STRUCT_REF => {
                    let [Some(object), Some(field)] = self.nodes[node].leaf else { unreachable!("struct ref has an object and a field") };
                    self.mark_visited(&[object, field]);

                    let field_op = self.nodes[field].op;
                    if self.nodes[object].op != TR_IDENTIFIER {
                        self.codegen_error("Unknown parent of property", self.text_start(object));
                        self.set_value_uop(node, 0.0, EdaUnits::Unscaled);
                    } else if field_op == TR_OP_FUNC_CALL {
                        let params = self.method_call(object, field, code, preflight);
                        stack.pop();
                        stack.push(field);
                        stack.extend(params);
                        self.nodes[node].is_terminal = false;
                    } else {
                        let item_name = self.text_of(object);
                        let prop_name = self.text_of(field);
                        let vref = code.create_var_ref(&item_name, &prop_name);
                        if vref.is_none() {
                            self.codegen_error(&format!("Unrecognized item '{item_name}'"), self.text_start(object));
                        }
                        if field_op != TR_IDENTIFIER {
                            self.codegen_error(&format!("Unrecognized property '{prop_name}'"), self.nodes[object].src_pos + 1);
                            self.set_value_uop(node, 0.0, EdaUnits::Unscaled);
                        } else {
                            if vref.as_ref().is_some_and(|v| v.var_type() == VarType::ParseError) {
                                self.codegen_error(&format!("Unrecognized property '{prop_name}'"), self.text_start(field));
                            }
                            self.finish(node, Uop::with_ref(TR_UOP_PUSH_VAR, vref));
                        }
                    }
                }

                TR_NUMBER => {
                    let TreeNode { leaf: [son, _], src_pos, .. } = self.nodes[node];
                    let mut units_type = EdaUnits::Unscaled;

                    let value = match self.nodes[node].text.clone() {
                        None => 0.0,
                        Some(text) => match son.filter(|&s| self.nodes[s].op == TR_UNIT) {
                            Some(son) => {
                                if self.unit_resolver.supported_units().is_empty() {
                                    self.codegen_error(&format!("Unexpected units for '{text}'"), src_pos);
                                }
                                self.mark_visited(&[son]);
                                let units = self.nodes[son].idx;
                                units_type = self.unit_resolver.supported_units_types().get(units as usize).copied().unwrap_or(EdaUnits::Unscaled);
                                self.unit_resolver.convert(&text, units)
                            }
                            None => {
                                let message = self.unit_resolver.supported_units_message();
                                if !message.is_empty() {
                                    missing_units_msg = format!("Missing units for '{text}'| ({message})");
                                    missing_units_src_pos = src_pos;
                                }
                                double_value_from_string(&text)
                            }
                        },
                    };

                    self.set_value_uop(node, value, units_type);
                    numeric_value_count += 1;
                }

                TR_STRING => {
                    let text = self.text_of(node);
                    let is_wildcard = text.contains(['?', '*']);
                    self.finish(node, Uop::with_value(TR_UOP_PUSH_VALUE, Value::from_string(&text, is_wildcard)));
                }

                TR_IDENTIFIER => {
                    let name = self.text_of(node);
                    let vref = code.create_var_ref(&name, "");
                    if vref.is_none() {
                        self.codegen_error(&format!("Unrecognized item '{name}'"), self.text_start(node));
                    }
                    self.finish(node, Uop::with_ref(TR_UOP_PUSH_VAR, vref));
                }

                op => {
                    self.finish(node, Uop::bare(op));
                    self.nodes[node].is_terminal = self.nodes[node].leaf.into_iter().flatten().all(|leaf| self.nodes[leaf].is_visited);
                }
            }

            if !self.nodes[node].is_terminal {
                let TreeNode { op, leaf: [left, right], .. } = self.nodes[node];
                if let Some(left) = left.filter(|&l| !self.nodes[l].is_visited) {
                    stack.push(left);
                    self.mark_visited(&[left]);
                } else if let Some(right) = right.filter(|&r| !self.nodes[r].is_visited) {
                    if op == TR_OP_BOOL_AND || op == TR_OP_BOOL_OR {
                        let jump = Uop::bare(if op == TR_OP_BOOL_AND { TR_OP_JZ } else { TR_OP_JNZ });
                        code.add_op(jump);
                        code.mark_has_jumps();
                        sc_jumps.insert(node, code.ops().len() - 1);
                    }
                    stack.push(right);
                    self.mark_visited(&[right]);
                }
                continue;
            }

            self.mark_visited(&[node]);

            if let Some(uop) = self.nodes[node].uop.take() {
                code.add_op(uop);
                if let Some(&jump_index) = sc_jumps.get(&node) {
                    let target = code.size();
                    code.op_mut(jump_index).set_jump_target(target);
                }
            }

            stack.pop();
        }

        if !missing_units_msg.is_empty() && numeric_value_count == 1 {
            self.codegen_error(&missing_units_msg, missing_units_src_pos);
        }

        true
    }

    fn method_call(&mut self, object: usize, call: usize, code: &mut Ucode<F>, preflight: &mut Context<'_, F>) -> Vec<usize> {
        let item_name = self.text_of(object);
        let vref = code.create_var_ref(&item_name, "");
        if vref.is_none() {
            self.codegen_error(&format!("Unrecognized item '{item_name}'"), self.text_start(object));
        }

        let [Some(callee), Some(args_node)] = self.nodes[call].leaf else { unreachable!("a call has a callee and arguments") };
        let function_name = self.text_of(callee);
        let func = code.create_func_call(&function_name);
        let params = self.squash_param_list(Some(args_node));

        if let Some(func) = &func {
            for &param_node in &params {
                let mut param = Value::undefined();
                param.set_string(&self.text_of(param_node));
                preflight.push(Arc::new(param));
            }

            let sink: Arc<Mutex<Vec<String>>> = Arc::default();
            let writer = sink.clone();
            preflight.set_error_callback(Box::new(move |message, _| writer.lock().expect("the lock is not poisoned").push(message.to_string())));

            func(preflight, vref.as_deref());
            preflight.pop();

            let loc = self.nodes[args_node].src_pos;
            for message in std::mem::take(&mut *sink.lock().expect("the lock is not poisoned")) {
                self.codegen_error(&message, loc - 1);
            }
        } else {
            self.codegen_error(&format!("Unrecognized function '{function_name}'"), self.nodes[object].src_pos + 1);
        }

        self.mark_visited(&[callee, args_node]);
        self.nodes[call].uop = Some(Uop::with_func(TR_OP_METHOD_CALL, func, vref));
        params
    }
}
