use std::process::ExitCode;

use crate::source_tree::{SourceTree, allowed_counts, is_test_file, report};
use crate::swallow::blank_literals;

pub fn run(tree: &SourceTree) -> ExitCode {
    let (entries, mut problems) = allowed_counts(&tree.root, "console-window.txt", "count");
    let listed = |path: &str| entries.iter().find(|(key, _)| key == path).map_or(0, |(_, count)| *count);
    let mut seen = Vec::new();
    for (path, source) in tree.rust() {
        if !path.starts_with("crates/") || path.ends_with("build.rs") || is_test_file(path) || path.contains("/tests_") {
            continue;
        }
        let present = unguarded(source);
        if present != listed(path) {
            problems.push(format!("{path}: {present} programs start without command_line::without_a_window, {} listed in xtask/checks/console-window.txt; on Windows each one can open a console window over the user's work", listed(path)));
        }
        seen.push(path);
    }
    problems.extend(entries.iter().filter(|(key, _)| !seen.contains(&key)).map(|(key, _)| format!("{key}: remove the stale entry")));
    report("console-window", &problems, "")
}

fn unguarded(source: &str) -> usize {
    let code = blank_literals(source);
    let mut parts = code.split("#[cfg(test)]\nmod ");
    let mut code = parts.next().unwrap_or_default().to_owned();
    code.extend(parts.filter_map(|tests| tests.split_once("\n}\n")).map(|(_, after)| after));
    let imported = code.split("process::").skip(1).any(|rest| rest.starts_with("Command") || rest.starts_with('{') && rest.split(';').next().is_some_and(|names| names.contains("Command")));
    if !imported {
        return 0;
    }
    let started = code.match_indices("Command::new(").filter(|(at, _)| !code[..*at].ends_with(|before: char| before.is_alphanumeric() || before == '_')).count();
    let guarded = ["without_a_window(", "creation_flags("].iter().map(|call| code.matches(call).count()).sum::<usize>();
    started.saturating_sub(guarded)
}
