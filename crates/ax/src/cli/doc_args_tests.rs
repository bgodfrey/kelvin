
use kelvin_engine::ax::Doc;

use crate::cli::{argparse, execute, shell_docs, tree};

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(|word| word.trim_matches('\'').to_string()).collect()
}

fn examples(docs: &[Doc]) -> Vec<String> {
    docs.iter()
        .flat_map(|doc| &doc.args)
        .flat_map(|arg| arg.about.split('`').skip(1).step_by(2))
        .filter(|text| text.starts_with("kelvin ") && !text.ends_with("--help"))
        .map(str::to_string)
        .collect()
}

#[test]
fn contract_every_example_in_the_shell_docs_is_accepted() {
    let found = examples(&shell_docs());
    assert_eq!(found.len(), 9, "{found:?}");
    for example in found {
        let mut argv = words(&example);
        if argv[1] == "sim" {
            argv[0] = "kicad-cli".to_string();
            argv[3] = "no-such-file.cir".to_string();
            let outcome = execute(&argv);
            assert_eq!(outcome.code, crate::cli::common::ERR_INVALID_INPUT_FILE, "{example}: {}", outcome.stderr);
        } else if argv[1..3] == ["sch", "sim"] {
            assert_parses(&argv, &example);
        } else {
            argv[0] = "kicad-cli".to_string();
            let commands = tree();
            let parsed = argparse::parse(&commands, &argv);
            assert!(parsed.is_ok(), "{example}: {:?}", parsed.err());
        }
    }
}

fn assert_parses(argv: &[String], line: &str) {
    let mut argv: Vec<String> = argv
        .iter()
        .map(|word| if word == "." || word.ends_with(".kicad_sch") || word.ends_with(".cir") { "no-such-file".to_string() } else { word.clone() })
        .collect();
    argv[0] = "kicad-cli".to_string();
    let outcome = execute(&argv);
    assert_ne!(outcome.code, crate::cli::common::ERR_ARGS, "{line}: {}", outcome.stderr);
}
