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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unlisted_long_file_fails() {
        let files = vec![("big.rs".to_string(), 1001)];
        let problems = evaluate(&files, &[], 1000);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("not listed"));
    }

    #[test]
    fn a_listed_file_that_grew_fails() {
        let files = vec![("big.rs".to_string(), 1300)];
        let entries = vec![("big.rs".to_string(), 1200)];
        let problems = evaluate(&files, &entries, 1000);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("grew to 1300"));
    }

    #[test]
    fn a_listed_file_that_shrank_fails_until_its_entry_is_lowered() {
        let files = vec![("big.rs".to_string(), 1100)];
        let entries = vec![("big.rs".to_string(), 1200)];
        let problems = evaluate(&files, &entries, 1000);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("lower the entry to 1100"));
    }

    #[test]
    fn a_stale_entry_fails() {
        let files = vec![("small.rs".to_string(), 40)];
        let entries = vec![("small.rs".to_string(), 40), ("gone.rs".to_string(), 1200)];
        let problems = evaluate(&files, &entries, 1000);
        assert_eq!(problems.len(), 2);
        assert!(problems.iter().all(|problem| problem.contains("remove the stale entry")));
    }
}
