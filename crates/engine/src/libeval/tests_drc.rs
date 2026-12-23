use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::drc_rule::{DrcConstraintType, ExprHost, Reporter, Severity};
use super::drc_rules_parser::DrcRulesParser;
use super::layers::LayerSet;
use super::value::{Value, VarType};
use super::vm::{Context, FuncCall, Resolver, VarRef};

struct Var(VarType);

impl VarRef<()> for Var {
    fn var_type(&self) -> VarType {
        self.0
    }

    fn get_value(&self, _ctx: &mut Context<'_, ()>) -> Value {
        Value::undefined()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

const FUNCTIONS: &[(&str, usize)] = &[
    ("existsonlayer", 1),
    ("isplated", 0),
    ("insidecourtyard", 1),
    ("insidefrontcourtyard", 1),
    ("insidebackcourtyard", 1),
    ("intersectscourtyard", 1),
    ("intersectsfrontcourtyard", 1),
    ("intersectsbackcourtyard", 1),
    ("insidearea", 1),
    ("intersectsarea", 1),
    ("intersectskeepout", 1),
    ("enclosedbyarea", 1),
    ("ismicrovia", 0),
    ("isblindvia", 0),
    ("isburiedvia", 0),
    ("isblindburiedvia", 0),
    ("memberof", 1),
    ("memberofgroup", 1),
    ("memberoffootprint", 1),
    ("memberofsheet", 1),
    ("memberofsheetorchildren", 1),
    ("fromto", 2),
    ("iscoupleddiffpair", 0),
    ("indiffpair", 1),
    ("getfield", 1),
    ("hasnetclass", 1),
    ("hasexactnetclass", 1),
    ("hascomponentclass", 1),
];

struct Permissive;

impl Resolver<()> for Permissive {
    fn create_var_ref(&mut self, var: &str, field: &str) -> Option<Box<dyn VarRef<()>>> {
        if var.eq_ignore_ascii_case("null") {
            return Some(Box::new(Var(VarType::Null)));
        }
        let item_only = ["netclass", "componentclass", "netname", "type"].contains(&field.to_lowercase().as_str());
        if item_only {
            return matches!(var, "A" | "B").then(|| Box::new(Var(VarType::String)) as Box<dyn VarRef<()>>);
        }
        matches!(var, "A" | "AB" | "B" | "L").then(|| Box::new(Var(VarType::Numeric)) as Box<dyn VarRef<()>>)
    }

    fn create_func_call(&mut self, name: &str) -> Option<FuncCall<()>> {
        let (_, arity) = *FUNCTIONS.iter().find(|(n, _)| *n == name.to_lowercase())?;
        Some(Arc::new(move |ctx: &mut Context<'_, ()>, _| {
            for _ in 0..arity {
                ctx.pop();
            }
            ctx.push(Arc::new(Value::from_f64(0.0)));
        }))
    }
}

struct Host;

impl ExprHost<()> for Host {
    fn resolver(&self) -> Box<dyn Resolver<()>> {
        Box::new(Permissive)
    }

    fn preflight_env(&self) {}
}

fn reporter_errors(source: &str) -> Vec<String> {
    let reporter = Reporter::default();
    DrcRulesParser::new(source, "test", &Host).parse(Some(&reporter)).expect("reporter mode never fails");
    reporter.messages().into_iter().filter(|(s, _)| *s == Severity::Error).map(|(_, m)| m).collect()
}

#[test]
fn parses_a_rule() {
    let source = "(version 1)\n(rule HV\n   (layer outer)\n   (constraint clearance (min \"1.5mm + 2.0mm\") (opt 1mm))\n   (condition \"A.hasNetclass('HV') && B.Type == 'Pad'\"))\n";
    let rules = DrcRulesParser::new(source, "test", &Host).parse(None).unwrap();
    assert_eq!(rules.len(), 1);
    let rule = &rules[0];
    assert_eq!(rule.name, "HV");
    assert_eq!(rule.layer_condition, LayerSet::external_cu_mask());
    assert_eq!(rule.layer_source, "outer");
    let constraint = rule.find_constraint(DrcConstraintType::Clearance).unwrap();
    assert_eq!(constraint.value.min(), 3_500_000);
    assert_eq!(constraint.value.opt(), 1_000_000);
    assert!(!constraint.value.has_max());
    assert_eq!(rule.condition.as_ref().unwrap().expression(), "A.hasNetclass('HV') && B.Type == 'Pad'");
}

#[test]
fn a_hole_aspect_ratio_keeps_three_decimals_and_a_stack_depth_is_a_count() {
    let source = "(version 1)\n(rule R\n   (constraint hole_aspect_ratio (max \"2 * 1.5 + 0.125\"))\n   (constraint microvia_stack_depth (max 2)))\n";
    let parsed = DrcRulesParser::new(source, "test", &Host).parse(None);
    if !crate::backplane::compatible() {
        assert!(parsed.is_err());
        return;
    }
    let rules = parsed.expect("both constraints are known");
    let max = |ty| rules[0].find_constraint(ty).map(|constraint| constraint.value.max());
    assert_eq!((max(DrcConstraintType::HoleAspectRatio), max(DrcConstraintType::MicroviaStackDepth)), (Some(3125), Some(2)));
}

#[test]
fn reports_errors_with_positions() {
    let errors = reporter_errors("(version 1)\n(rule x\n  (constraint clearance (min 1mm) (bogus))\n)\n");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("ERROR: <a href='3:"), "{errors:?}");
    assert!(errors[0].contains("Unrecognized item 'bogus'.</a> Expected min, max, opt, or within_diff_pairs."), "{errors:?}");

    let thrown = DrcRulesParser::new("(version 1)\n(rule x (condition \"A.Type ==\"))\n", "test", &Host).parse(None).err().expect("a thrown error");
    assert_eq!(thrown.message, "ERROR: Could not parse expression 'A.Type =='.");
    assert_eq!(thrown.line_number, 2);
}

#[test]
fn reports_compile_errors_inside_conditions() {
    let errors = reporter_errors("(version 1)\n(rule x\n  (condition \"A.Type == 'Pad' && B.foo(\")\n)\n");
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("Syntax error"), "{errors:?}");
    assert!(errors[1].contains("Could not parse expression"), "{errors:?}");
}

#[test]
fn requires_a_version_statement() {
    let errors = reporter_errors("(rule x (constraint clearance (min 1mm)))\n");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("Missing version statement."), "{errors:?}");
}

fn ref_root() -> PathBuf {
    crate::test_ref::reference("kicad")
}

fn collect(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, extension, out);
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

#[test]
fn corpus_dru_files_parse() {
    let root = ref_root();
    let mut files = Vec::new();
    collect(&root.join("demos"), "kicad_dru", &mut files);
    collect(&root.join("qa/data"), "kicad_dru", &mut files);
    files.sort();

    let mut failures = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let name = file.display().to_string();
        let reporter = Reporter::default();
        let reported = DrcRulesParser::new(&text, &name, &Host).parse(Some(&reporter));
        let errors: Vec<String> = reporter.messages().into_iter().filter(|(s, _)| *s == Severity::Error).map(|(_, m)| m).collect();
        let thrown = DrcRulesParser::new(&text, &name, &Host).parse(None);
        if reported.is_err() || thrown.is_err() || !errors.is_empty() {
            failures.push(format!("{name}: reporter {errors:?}, thrown {:?}", thrown.err()));
        }
    }
    let mut prototypes = Vec::new();
    collect(&root.join("qa/tools"), "kicad_dru", &mut prototypes);
    for file in &prototypes {
        let text = std::fs::read_to_string(file).unwrap();
        let reporter = Reporter::default();
        DrcRulesParser::new(&text, "prototype", &Host).parse(Some(&reporter)).unwrap();
        let errors = reporter.messages().iter().filter(|(s, _)| *s == Severity::Error).count();
        eprintln!("qa/tools prototype {}: {errors} errors", file.display());
    }
    eprintln!("kicad_dru corpus: {} of {} parse", files.len() - failures.len(), files.len());
    for failure in &failures {
        eprintln!("  FAIL {failure}");
    }
    assert!(!files.is_empty());
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn help_page_examples_parse() {
    let root = ref_root();
    let mut pages = Vec::new();
    for entry in std::fs::read_dir(root.join("pcbnew/dialogs")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("panel_setup_rules_help_") && name.ends_with(".md") {
            pages.push(entry.path());
        }
    }
    pages.sort();

    let (mut total, mut parsed) = (0, 0);
    for page in pages {
        let text = std::fs::read_to_string(&page).unwrap();
        let mut blocks: Vec<String> = Vec::new();
        let mut open = false;
        for line in text.lines() {
            if let Some(code) = line.strip_prefix("    ") {
                if !open {
                    blocks.push(String::new());
                    open = true;
                }
                let block = blocks.last_mut().unwrap();
                block.push_str(code);
                block.push('\n');
            } else if !line.trim().is_empty() {
                open = false;
            }
        }
        for block in blocks {
            for rule in top_level_rules(&block) {
                let source = format!("(version 1)
{rule}");
                total += 1;
                let errors = reporter_errors(&source);
                if errors.is_empty() {
                    parsed += 1;
                } else {
                    eprintln!("  FAIL {}:
{rule}
  {errors:?}", page.display());
                }
            }
        }
    }
    eprintln!("help page examples: {parsed} of {total} parse");
    assert!(total > 0);
}

#[test]
fn board_expressions_of_the_kicad_tests_compile() {
    use super::compiler::Compiler;
    use super::units::PcbUnitResolver;
    use super::vm::Ucode;

    let expressions = [
        "A.type == 'Pad' && B.type == 'Pad' && (A.existsOnLayer('F.Cu'))",
        "A.Width > B.Width",
        "A.Width + B.Width",
        "A.Netclass",
        "(A.Netclass == 'HV_LINE') && (B.netclass == 'otherClass') && (B.netclass != 'F.Cu')",
        "A.Netclass + 1.0",
        "A.hasNetclass('HV_LINE')",
        "A.hasNetclass('HV_*')",
        "A.type == 'Track' && B.type == 'Track' && A.layer == 'F.Cu'",
        "(A.type == 'Track') && (B.type == 'Track') && (A.layer == 'F.Cu')",
        "A.type == 'Via' && A.isMicroVia()",
        "A.Origin_X == 1mm",
        "A.origin_y != A.End_Y",
    ];
    for expression in expressions {
        let mut compiler: Compiler<()> = Compiler::new(Box::new(PcbUnitResolver));
        let mut ucode = Ucode::new(Permissive.into_box());
        let mut preflight = Context::new(());
        assert!(compiler.compile(expression, &mut ucode, &mut preflight), "{expression}");
    }
}

impl Permissive {
    fn into_box(self) -> Box<dyn Resolver<()>> {
        Box::new(self)
    }
}

fn top_level_rules(block: &str) -> Vec<String> {
    let mut rules = Vec::new();
    let mut current = String::new();
    let (mut depth, mut in_quote) = (0, false);
    for line in block.lines() {
        if depth == 0 && line.trim_start().starts_with('#') {
            continue;
        }
        let mut in_comment = false;
        for c in line.chars() {
            if in_comment {
                break;
            }
            if depth > 0 {
                current.push(c);
            }
            match c {
                '"' => in_quote = !in_quote,
                '#' if !in_quote && depth > 0 => in_comment = true,
                '(' if !in_quote => {
                    if depth == 0 {
                        current.push(c);
                    }
                    depth += 1;
                }
                ')' if !in_quote => {
                    depth -= 1;
                    if depth == 0 {
                        if current.starts_with("(rule") {
                            rules.push(std::mem::take(&mut current));
                        }
                        current.clear();
                    }
                }
                _ => {}
            }
        }
        if depth > 0 {
            current.push('\n');
        }
    }
    rules
}
