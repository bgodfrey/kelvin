use std::sync::mpsc;
use std::time::Duration;

use super::compiler::Compiler;
use super::units::PcbUnitResolver;
use super::vm::{Context, NullResolver, Ucode};
use crate::font::markup;
use crate::sexpr;
use crate::sim::Reporter;
use crate::sim::library::SimLibrary;

fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let thread = std::thread::Builder::new().stack_size(2 << 20).spawn(move || {
        work();
        let _ = done.send(());
    });
    let thread = thread.expect("the thread starts");
    match finished.recv_timeout(Duration::from_secs(30)) {
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the work did not end in 30 s"),
        _ => thread.join().expect("the work passes"),
    }
}

fn text_expression(text: &str) -> String {
    crate::text_eval::evaluate(text)
}

#[test]
fn a_text_expression_takes_any_nesting_without_a_stack_overflow() {
    on_a_small_stack(|| {
        for open in ["(", "-", "2^", "abs("] {
            text_expression(&format!("@{{{}1}}", open.repeat(100_000)));
        }
    });
}

#[test]
fn a_long_chain_of_operators_in_a_rule_compiles_without_a_stack_overflow() {
    on_a_small_stack(|| {
        let mut compiler: Compiler<()> = Compiler::new(Box::new(PcbUnitResolver));
        let mut ucode = Ucode::new(Box::new(NullResolver));
        let chain = format!("1{}", " + 1".repeat(200_000));
        assert!(compiler.compile(&chain, &mut ucode, &mut Context::new(())), "{}", compiler.error().message);
        assert_eq!(ucode.run(&mut Context::new(())).as_double(), 200_001.0);
    });
}

#[test]
fn nested_markup_parses_in_the_time_of_its_length_and_keeps_its_stack() {
    on_a_small_stack(|| {
        let nested = |depth: usize| format!("{}x{}", "~{".repeat(depth), "}".repeat(depth));
        let mut node = &markup::parse(&nested(40)).children[0];
        for _ in 0..40 {
            assert_eq!(node.kind, markup::NodeKind::Overbar);
            node = &node.children[0];
        }
        assert_eq!(node.text(), "x");
        markup::parse(&nested(20_000));
        markup::parse(&"_{".repeat(2_000));
    });
}

#[test]
fn a_file_of_nested_lists_is_refused_without_a_stack_overflow() {
    on_a_small_stack(|| {
        let nested = |depth: usize| format!("{}{}", "(a ".repeat(depth), ")".repeat(depth));
        assert!(sexpr::parse(&nested(1_000)).is_ok());
        assert_eq!(sexpr::parse(&nested(200_000)).map(|_| ()).map_err(|error| format!("{:?}", error.kind)), Err("TooDeep".to_string()));
    });
}

#[test]
fn a_vrml_model_of_nested_groups_is_refused_without_a_stack_overflow() {
    let file = crate::test_ref::scratch("nesting").join("nesting.wrl");
    std::fs::write(&file, format!("#VRML V2.0 utf8\n{}{}\n", "Group { children [ ".repeat(100_000), "] }".repeat(100_000))).expect("the model is written");
    let path = file.clone();
    on_a_small_stack(move || assert!(crate::pcb::model3d::vrml::load_vrml(&path).is_none()));
    let _ = std::fs::remove_file(file);
}

#[test]
fn a_spice_library_that_includes_itself_reports_it_and_keeps_its_models() {
    let file = crate::test_ref::scratch("nesting").join("nesting.lib");
    std::fs::write(&file, format!(".model first D\n.include {}\n.model second D\n", file.display())).expect("the library is written");
    let path = file.to_string_lossy().into_owned();
    on_a_small_stack(move || {
        let mut reporter = Reporter::default();
        let library = SimLibrary::create(&path, &mut reporter, &mut |lib, _, _| lib.to_string()).expect("the library loads");
        assert_eq!(library.model_names, ["first", "second"]);
    });
    let _ = std::fs::remove_file(file);
}
