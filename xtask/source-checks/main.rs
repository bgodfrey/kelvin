#[path = "../src/comments.rs"]
mod comments;
#[path = "../src/dead_pub.rs"]
mod dead_pub;
#[path = "../src/dup_fn.rs"]
mod dup_fn;
#[path = "../src/feedback.rs"]
mod feedback;
#[path = "../src/file_size.rs"]
mod file_size;
#[path = "../src/kicad_cli_check.rs"]
mod kicad_cli_check;
#[path = "../src/rune_classes.rs"]
mod rune_classes;
#[path = "../src/source_tree.rs"]
mod source_tree;
#[path = "../src/swallow.rs"]
mod swallow;
#[path = "../src/test_bar.rs"]
mod test_bar;
#[path = "../src/theme_scan.rs"]
mod theme_scan;

use std::process::{Command, ExitCode};

type Check = fn() -> ExitCode;

const CHECKS: [(&str, Check); 10] = [
    ("comments", || comments::run(&[])),
    ("feedback", feedback::run),
    ("kicad-cli-check", kicad_cli_check::check),
    ("rune-class-check", rune_classes::run),
    ("test-bar", test_bar::run),
    ("dead-pub", dead_pub::run),
    ("file-size", file_size::run),
    ("dup-fn", dup_fn::run),
    ("swallow", swallow::run),
    ("theme-check", theme_scan::run),
];

fn main() -> ExitCode {
    if let Some(wanted) = std::env::args().nth(1) {
        return match CHECKS.iter().find(|(name, _)| *name == wanted) {
            Some((_, run)) => run(),
            None => {
                eprintln!("source-checks: no check named {wanted}");
                ExitCode::FAILURE
            }
        };
    }
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => {
            eprintln!("source-checks: {error}");
            return ExitCode::FAILURE;
        }
    };
    let running: Vec<_> = CHECKS
        .iter()
        .map(|(name, _)| (name, Command::new(&program).arg(name).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()))
        .collect();
    let mut failed = Vec::new();
    for (name, child) in running {
        let passed = match child.and_then(|child| child.wait_with_output()) {
            Ok(done) => {
                print!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
                done.status.success()
            }
            Err(error) => {
                eprintln!("{name}: did not run: {error}");
                false
            }
        };
        if !passed {
            failed.push(*name);
        }
    }
    println!("source-checks: {} of {} failed {}", failed.len(), CHECKS.len(), failed.join(" "));
    if failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
