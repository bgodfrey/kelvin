use std::process::ExitCode;

use crate::source_tree::{allowed_counts, report, rust_sources, worktree_root};

const LIMIT: usize = 1000;

pub fn run() -> ExitCode {
    let root = worktree_root();
    let files: Vec<(String, usize)> = rust_sources(&root).into_iter().map(|(name, source)| (name, source.lines().count())).collect();
    let (entries, broken) = allowed_counts(&root, "file-size.txt", "length");
    let mut problems = evaluate(&files, &entries, LIMIT);
    problems.extend(broken);
    report("file-size", &problems, "")
}

fn evaluate(files: &[(String, usize)], entries: &[(String, usize)], limit: usize) -> Vec<String> {
    let mut problems = Vec::new();
    let mut matched = vec![false; entries.len()];
    for (path, lines) in files {
        let Some((index, allowed)) = entries.iter().enumerate().find(|(_, (key, _))| key == path).map(|(index, (_, length))| (index, *length)) else {
            if *lines > limit {
                problems.push(format!("{path}: {lines} lines, over {limit}, not listed with its present length"));
            }
            continue;
        };
        matched[index] = true;
        if *lines > limit && *lines > allowed {
            problems.push(format!("{path}: grew to {lines} lines, {allowed} listed"));
        } else if *lines > limit && *lines < allowed {
            problems.push(format!("{path}: {lines} lines now, lower the entry to {lines}"));
        } else if *lines <= limit {
            problems.push(format!("{path}: remove the stale entry, the file has {lines} lines"));
        }
    }
    for (index, (key, _)) in entries.iter().enumerate() {
        if !matched[index] {
            problems.push(format!("{key}: remove the stale entry"));
        }
    }
    problems
}
