// Port of KiCad 10.0.8 include/libeval_compiler/libeval_compiler.h and common/libeval_compiler/libeval_compiler.cpp (CONTEXT, UOP, UCODE, VAR_REF).

use std::any::Any;
use std::sync::Arc;

use super::units::EdaUnits;
use super::value::{Value, VarType};

pub const TR_OP_BINARY_MASK: i32 = 0x200;
pub const TR_OP_UNARY_MASK: i32 = 0x100;
pub const TR_OP_MUL: i32 = 0x201;
pub const TR_OP_DIV: i32 = 0x202;
pub const TR_OP_ADD: i32 = 0x203;
pub const TR_OP_SUB: i32 = 0x204;
pub const TR_OP_LESS: i32 = 0x205;
pub const TR_OP_GREATER: i32 = 0x206;
pub const TR_OP_LESS_EQUAL: i32 = 0x207;
pub const TR_OP_GREATER_EQUAL: i32 = 0x208;
pub const TR_OP_EQUAL: i32 = 0x209;
pub const TR_OP_NOT_EQUAL: i32 = 0x20a;
pub const TR_OP_BOOL_AND: i32 = 0x20b;
pub const TR_OP_BOOL_OR: i32 = 0x20c;
pub const TR_OP_BOOL_NOT: i32 = 0x100;
pub const TR_OP_FUNC_CALL: i32 = 24;
pub const TR_OP_METHOD_CALL: i32 = 25;
pub const TR_UOP_PUSH_VAR: i32 = 1;
pub const TR_UOP_PUSH_VALUE: i32 = 2;
pub const TR_OP_JZ: i32 = 0x401;
pub const TR_OP_JNZ: i32 = 0x402;

pub type ErrorCallback = Box<dyn FnMut(&str, i32) + Send>;

pub trait EnvFamily: 'static {
    type Env<'a>;
}

impl EnvFamily for () {
    type Env<'a> = ();
}

pub trait VarRef<F: EnvFamily>: Send + Sync {
    fn var_type(&self) -> VarType;
    fn get_value(&self, ctx: &mut Context<'_, F>) -> Value;
    fn as_any(&self) -> &dyn Any;
}

pub type FuncCall<F> = Arc<dyn Fn(&mut Context<'_, F>, Option<&dyn VarRef<F>>) + Send + Sync>;

pub trait Resolver<F: EnvFamily>: Send + Sync {
    fn create_var_ref(&mut self, var: &str, field: &str) -> Option<Box<dyn VarRef<F>>>;
    fn create_func_call(&mut self, name: &str) -> Option<FuncCall<F>>;

    fn has_geometry_dependent_functions(&self) -> bool {
        false
    }

    fn reads_only_item_classes(&self) -> bool {
        false
    }

    fn reads_only_places(&self) -> bool {
        false
    }

    fn reads_peer_identity(&self) -> bool {
        true
    }
}

pub struct NullResolver;

impl<F: EnvFamily> Resolver<F> for NullResolver {
    fn create_var_ref(&mut self, _var: &str, _field: &str) -> Option<Box<dyn VarRef<F>>> {
        None
    }

    fn create_func_call(&mut self, _name: &str) -> Option<FuncCall<F>> {
        None
    }
}

pub struct Context<'a, F: EnvFamily> {
    stack: Vec<Arc<Value>>,
    error_callback: Option<ErrorCallback>,
    thrown: bool,
    pub env: F::Env<'a>,
}

impl<'a, F: EnvFamily> Context<'a, F> {
    pub fn new(env: F::Env<'a>) -> Context<'a, F> {
        Context { stack: Vec::new(), error_callback: None, thrown: false, env }
    }

    pub fn reset(&mut self) {
        self.stack.clear();
        self.error_callback = None;
    }

    pub fn push(&mut self, value: Arc<Value>) {
        self.stack.push(value);
    }

    pub fn pop(&mut self) -> Arc<Value> {
        match self.stack.pop() {
            Some(value) => value,
            None => {
                self.report_error("Malformed expression");
                Arc::new(Value::undefined())
            }
        }
    }

    pub fn top(&mut self) -> Arc<Value> {
        match self.stack.last() {
            Some(value) => value.clone(),
            None => {
                self.report_error("Malformed expression");
                Arc::new(Value::undefined())
            }
        }
    }

    pub fn sp(&self) -> usize {
        self.stack.len()
    }

    pub fn set_error_callback(&mut self, callback: ErrorCallback) {
        self.error_callback = Some(callback);
    }

    pub fn has_error_callback(&self) -> bool {
        self.error_callback.is_some()
    }

    pub fn throw(&mut self) {
        self.thrown = true;
    }

    pub fn report_error(&mut self, message: &str) {
        if let Some(callback) = self.error_callback.as_mut() {
            callback(message, -1);
        }
    }
}

pub struct Uop<F: EnvFamily> {
    op: i32,
    jump_target: i32,
    func: Option<FuncCall<F>>,
    vref: Option<Box<dyn VarRef<F>>>,
    value: Option<Arc<Value>>,
}

fn format_op_name(op: i32) -> &'static str {
    match op {
        TR_OP_MUL => "MUL",
        TR_OP_DIV => "DIV",
        TR_OP_ADD => "ADD",
        TR_OP_SUB => "SUB",
        TR_OP_LESS => "LESS",
        TR_OP_GREATER => "GREATER",
        TR_OP_LESS_EQUAL => "LESS_EQUAL",
        TR_OP_GREATER_EQUAL => "GREATER_EQUAL",
        TR_OP_EQUAL => "EQUAL",
        TR_OP_NOT_EQUAL => "NEQUAL",
        TR_OP_BOOL_AND => "AND",
        TR_OP_BOOL_OR => "OR",
        TR_OP_BOOL_NOT => "NOT",
        _ => "???",
    }
}

fn result_units(a: &Value, b: &Value) -> EdaUnits {
    if a.units() == EdaUnits::Unscaled && b.units() != EdaUnits::Unscaled {
        return b.units();
    }
    if a.units() != EdaUnits::Unscaled && b.units() == EdaUnits::Unscaled {
        return a.units();
    }
    b.units()
}

fn number_result(value: f64, units: EdaUnits) -> Arc<Value> {
    let mut result = Value::undefined();
    result.set_f64(value);
    result.set_units(units);
    Arc::new(result)
}

impl<F: EnvFamily> Uop<F> {
    pub fn bare(op: i32) -> Uop<F> {
        Uop { op, jump_target: -1, func: None, vref: None, value: None }
    }

    pub fn with_value(op: i32, value: Value) -> Uop<F> {
        Uop { value: Some(Arc::new(value)), ..Uop::bare(op) }
    }

    pub fn with_ref(op: i32, vref: Option<Box<dyn VarRef<F>>>) -> Uop<F> {
        Uop { vref, ..Uop::bare(op) }
    }

    pub fn with_func(op: i32, func: Option<FuncCall<F>>, vref: Option<Box<dyn VarRef<F>>>) -> Uop<F> {
        Uop { func, vref, ..Uop::bare(op) }
    }

    pub fn set_jump_target(&mut self, target: i32) {
        self.jump_target = target;
    }

    pub fn op(&self) -> i32 {
        self.op
    }

    pub fn format(&self) -> String {
        match self.op {
            TR_UOP_PUSH_VAR => "PUSH VAR".to_string(),
            TR_UOP_PUSH_VALUE => match &self.value {
                None => "PUSH nullptr".to_string(),
                Some(v) if v.var_type() == VarType::Numeric => format!("PUSH NUM [{:.10}]", v.as_double()),
                Some(v) => format!("PUSH STR [{}]", v.as_string()),
            },
            TR_OP_METHOD_CALL => "MCALL".to_string(),
            TR_OP_FUNC_CALL => "FCALL".to_string(),
            TR_OP_JZ => format!("JZ -> {}", self.jump_target),
            TR_OP_JNZ => format!("JNZ -> {}", self.jump_target),
            op => format!("{} {}", format_op_name(op), op),
        }
    }

    pub fn exec(&self, ctx: &mut Context<'_, F>) -> i32 {
        match self.op {
            TR_OP_JZ => {
                if ctx.top().as_double() == 0.0 {
                    ctx.pop();
                    ctx.push(Arc::new(Value::from_f64(0.0)));
                    return self.jump_target;
                }
                return -1;
            }
            TR_OP_JNZ => {
                if ctx.top().as_double() != 0.0 {
                    ctx.pop();
                    ctx.push(Arc::new(Value::from_f64(1.0)));
                    return self.jump_target;
                }
                return -1;
            }
            TR_UOP_PUSH_VAR => {
                let value = match &self.vref {
                    Some(vref) => Arc::new(vref.get_value(ctx)),
                    None => Arc::new(Value::undefined()),
                };
                ctx.push(value);
                return -1;
            }
            TR_UOP_PUSH_VALUE => {
                if let Some(value) = &self.value {
                    ctx.push(value.clone());
                }
                return -1;
            }
            TR_OP_METHOD_CALL => {
                if let Some(func) = &self.func {
                    func(ctx, self.vref.as_deref());
                }
                return -1;
            }
            _ => {}
        }

        if self.op & TR_OP_BINARY_MASK != 0 {
            let arg2 = ctx.pop();
            let arg1 = ctx.pop();

            if ctx.has_error_callback() {
                if arg1.var_type() == VarType::String && arg2.var_type() == VarType::Numeric {
                    ctx.report_error(&format!("Type mismatch between '{}' and {:.6}", arg1.as_string(), arg2.as_double()));
                } else if arg1.var_type() == VarType::Numeric && arg2.var_type() == VarType::String {
                    ctx.report_error(&format!("Type mismatch between {:.6} and '{}'", arg1.as_double(), arg2.as_string()));
                }
            }

            let bool_result = |b: bool| if b { 1.0 } else { 0.0 };
            let mut units = EdaUnits::Unscaled;
            let result = match self.op {
                TR_OP_ADD => {
                    units = result_units(&arg1, &arg2);
                    arg1.as_double() + arg2.as_double()
                }
                TR_OP_SUB => {
                    units = result_units(&arg1, &arg2);
                    arg1.as_double() - arg2.as_double()
                }
                TR_OP_MUL => {
                    units = result_units(&arg1, &arg2);
                    arg1.as_double() * arg2.as_double()
                }
                TR_OP_DIV => {
                    units = result_units(&arg1, &arg2);
                    arg1.as_double() / arg2.as_double()
                }
                TR_OP_LESS_EQUAL => bool_result(arg1.as_double() <= arg2.as_double()),
                TR_OP_GREATER_EQUAL => bool_result(arg1.as_double() >= arg2.as_double()),
                TR_OP_LESS => bool_result(arg1.as_double() < arg2.as_double()),
                TR_OP_GREATER => bool_result(arg1.as_double() > arg2.as_double()),
                TR_OP_EQUAL => bool_result(if arg2.var_type() == VarType::Undefined { arg2.equal_to(&arg1) } else { arg1.equal_to(&arg2) }),
                TR_OP_NOT_EQUAL => bool_result(if arg2.var_type() == VarType::Undefined { arg2.not_equal_to(&arg1) } else { arg1.not_equal_to(&arg2) }),
                TR_OP_BOOL_AND => bool_result(arg1.as_double() != 0.0 && arg2.as_double() != 0.0),
                TR_OP_BOOL_OR => bool_result(arg1.as_double() != 0.0 || arg2.as_double() != 0.0),
                _ => 0.0,
            };

            ctx.push(number_result(result, units));
        } else if self.op & TR_OP_UNARY_MASK != 0 {
            let arg1 = ctx.pop();
            let value = arg1.as_double();
            let result = match self.op {
                TR_OP_BOOL_NOT => if value != 0.0 { 0.0 } else { 1.0 },
                _ => if value != 0.0 { 1.0 } else { 0.0 },
            };
            ctx.push(number_result(result, arg1.units()));
        }

        -1
    }
}

pub struct Ucode<F: EnvFamily> {
    ops: Vec<Uop<F>>,
    has_jumps: bool,
    resolver: Box<dyn Resolver<F>>,
}

impl<F: EnvFamily> Ucode<F> {
    pub fn new(resolver: Box<dyn Resolver<F>>) -> Ucode<F> {
        Ucode { ops: Vec::new(), has_jumps: false, resolver }
    }

    pub fn add_op(&mut self, uop: Uop<F>) {
        self.ops.push(uop);
    }

    pub fn mark_has_jumps(&mut self) {
        self.has_jumps = true;
    }

    pub fn size(&self) -> i32 {
        self.ops.len() as i32
    }

    pub fn op_mut(&mut self, index: usize) -> &mut Uop<F> {
        &mut self.ops[index]
    }

    pub fn ops(&self) -> &[Uop<F>] {
        &self.ops
    }

    pub fn resolver(&self) -> &dyn Resolver<F> {
        self.resolver.as_ref()
    }

    pub fn create_var_ref(&mut self, var: &str, field: &str) -> Option<Box<dyn VarRef<F>>> {
        self.resolver.create_var_ref(var, field)
    }

    pub fn create_func_call(&mut self, name: &str) -> Option<FuncCall<F>> {
        self.resolver.create_func_call(name)
    }

    pub fn dump(&self) -> String {
        self.ops.iter().map(|op| format!("{}\n", op.format())).collect()
    }

    pub fn run(&self, ctx: &mut Context<'_, F>) -> Arc<Value> {
        ctx.thrown = false;
        let mut ip = 0usize;
        while ip < self.ops.len() {
            let next = self.ops[ip].exec(ctx);
            if ctx.thrown {
                return Arc::new(Value::from_f64(0.0));
            }
            if self.has_jumps {
                assert!(next < 0 || next as usize > ip, "short-circuit jump must go forward");
                ip = if next < 0 { ip + 1 } else { next as usize };
            } else {
                ip += 1;
            }
        }

        if ctx.sp() == 1 {
            ctx.pop()
        } else {
            Arc::new(Value::from_f64(0.0))
        }
    }
}
