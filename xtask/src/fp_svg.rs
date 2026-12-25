use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::fs;

use crate::fab_export::{compare_file, compare_files, TIMEOUT};
use crate::fs_util::oracle_root;
use crate::oracle_run::{child_process_line, oracle_for};

const LIBRARIES: &[&str] = &["Resistor_SMD", "Package_TO_SOT_SMD", "MountingHole", "RF_Antenna", "Button_Switch_SMD", "TestPoint", "Connector_JST"];

struct Case {
    name: &'static str,
    args: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case { name: "default", args: &[] },
    Case { name: "sketch-pads", args: &["--sp", "--layers", "F.Cu,F.Fab,F.SilkS"] },
    Case { name: "bw-hide-dnp", args: &["--black-and-white", "--hdnp", "--layers", "F.Cu,B.Cu,F.Fab,B.Fab,F.CrtYd"] },
];

fn private_library(name: &str) -> PathBuf {
    let source = crate::kicad_cli::install()
        .join("share/kicad/footprints")
        .join(format!("{name}.pretty"));
    let copy = oracle_root().parent().expect("the oracle directory has a parent").join("fp-svg-src").join(format!("{name}.pretty"));
    if !copy.exists() {
        fs::create_dir_all(&copy).expect("create the library copy");
        for entry in fs::read_dir(&source).expect("read the installed library").flatten() {
            fs::copy(entry.path(), copy.join(entry.file_name())).expect("copy a footprint");
        }
    }
    copy
}

fn arguments(case: &Case, library: &Path, out: &Path) -> Vec<String> {
    let mut argv: Vec<String> = ["fp", "export", "svg"].iter().map(std::string::ToString::to_string).collect();
    argv.extend(case.args.iter().map(std::string::ToString::to_string));
    argv.extend(["-o".to_string(), out.to_string_lossy().into_owned(), library.to_string_lossy().into_owned()]);
    argv
}

fn run_oracle(library: &Path, name: &str, case: &Case) -> Result<PathBuf, String> {
    let out = oracle_root().join("fp-svg").join(name).join(case.name);
    let mut command = crate::kicad_cli::command();
    command.args(arguments(case, library, &out));
    oracle_for(&format!("{name} {}", case.name), &out, &mut command, TIMEOUT, false)
}

pub fn compare(args: &[&str]) -> ExitCode {
    let (mut equal, mut different, mut kicad_failed) = (0, 0, 0);
    let kelvin_root = oracle_root().parent().expect("the oracle directory has a parent").join("fp-svg-kelvin");
    for name in LIBRARIES.iter().filter(|name| args.first().is_none_or(|filter| name.contains(filter))) {
        let library = private_library(name);
        for case in CASES {
            let expected = match run_oracle(&library, name, case) {
                Ok(expected) => expected,
                Err(reason) => {
                    kicad_failed += 1;
                    println!("KICAD-FAILED {reason}");
                    continue;
                }
            };
            let actual = kelvin_root.join(name).join(case.name);
            let _ = fs::remove_dir_all(&actual);
            fs::create_dir_all(&actual).expect("create kelvin output directory");
            let mut argv = vec!["kicad-cli".to_string()];
            argv.extend(arguments(case, &library, &actual));
            if let Ok(outcome) = std::panic::catch_unwind(|| kelvin_ax::cli::execute(&argv)) {
                if outcome.code != 0 {
                    println!("DIFF {name} {}: kelvin exit {}", case.name, outcome.code);
                }
            } else {
                println!("DIFF {name} {}: kelvin panicked", case.name);
            }
            let paths = [&library, &expected, &actual];
            let (case_equal, problems) = compare_files(&expected, &actual, |file, a, b| compare_file(file, &a, &b, &paths));
            equal += case_equal;
            different += problems.len();
            for problem in &problems {
                println!("DIFF {name} {}: {problem}", case.name);
            }
            if problems.is_empty() {
                println!("ok   {name} {} ({case_equal} files)", case.name);
            }
        }
    }
    println!("\nfp-svg: equal files {equal}, different files {different}, kicad failed {kicad_failed}");
    println!("{}", child_process_line());
    if different == 0 && kicad_failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

