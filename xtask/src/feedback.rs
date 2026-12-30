use std::collections::BTreeMap;
use std::process::ExitCode;

use crate::source_tree::{listed_sources, worktree_root};

const NEEDLES: [&str; 3] = [".toast(", ".toast_with_action(", "push_toast("];
const HOME: &str = "crates/app/src/shell/feedback.rs";

pub fn run() -> ExitCode {
    let mut actual: BTreeMap<String, usize> = BTreeMap::new();
    for (name, source) in listed_sources(&worktree_root(), &["crates/app/src/*.rs"]) {
        if name == HOME || name.ends_with("_tests.rs") {
            continue;
        }
        let count = counted(&source);
        if count > 0 {
            actual.insert(name, count);
        }
    }
    for (name, now) in &actual {
        println!("{name}: {now} direct toast calls: route them through shell/feedback.rs say()");
    }
    let total: usize = actual.values().sum();
    println!("feedback: {total} direct toast calls in {0} files, {0} out of line", actual.len());
    if actual.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn counted(source: &str) -> usize {
    if !NEEDLES.iter().any(|needle| source.contains(needle)) {
        return 0;
    }
    let mut total = 0;
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]" {
            let mut ahead = lines.clone();
            let mut is_test_mod = false;
            for _ in 0..3 {
                let Some(next) = ahead.next() else { break };
                let name = next.trim();
                if name.starts_with("mod ") && (name.contains("tests") || name.contains("test")) {
                    is_test_mod = true;
                    break;
                }
                if !name.is_empty() && !name.starts_with("#[") {
                    break;
                }
            }
            if is_test_mod {
                break;
            }
        }
        if line.trim_start().starts_with("//") {
            continue;
        }
        for needle in NEEDLES {
            total += line.matches(needle).count();
        }
    }
    total
}
