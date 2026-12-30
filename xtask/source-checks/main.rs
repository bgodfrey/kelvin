#[path = "../src/comments.rs"]
mod comments;
#[path = "../src/console_window.rs"]
mod console_window;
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

use std::process::ExitCode;

use source_tree::SourceTree;

type Check = fn(&SourceTree) -> ExitCode;

const CHECKS: [(&str, Check); 11] = [
    ("comments", |tree| comments::run(tree, &[])),
    ("console-window", console_window::run),
    ("feedback", |_| feedback::run()),
    ("kicad-cli-check", |_| kicad_cli_check::check()),
    ("rune-class-check", |_| rune_classes::run()),
    ("test-bar", test_bar::run),
    ("dead-pub", dead_pub::run),
    ("file-size", file_size::run),
    ("dup-fn", dup_fn::run),
    ("swallow", swallow::run),
    ("theme-check", |_| theme_scan::run()),
];

fn main() -> ExitCode {
    let tree = &SourceTree::new();
    if let Some(wanted) = std::env::args().nth(1) {
        return match CHECKS.iter().find(|(name, _)| *name == wanted) {
            Some((_, run)) => run(tree),
            None => {
                eprintln!("source-checks: no check named {wanted}");
                ExitCode::FAILURE
            }
        };
    }
    let failed = std::thread::scope(|scope| {
        let running: Vec<_> = CHECKS.iter().map(|(name, run)| (*name, scope.spawn(|| run(tree)))).collect();
        let mut failed = Vec::new();
        for (name, task) in running {
            if !matches!(task.join(), Ok(ExitCode::SUCCESS)) {
                failed.push(name);
            }
        }
        failed
    });
    println!("source-checks: {} of {} failed {}", failed.len(), CHECKS.len(), failed.join(" "));
    if failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
