use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const BANNED: [&str; 6] = ["set_class", "object_setClass", "method_setImplementation", "method_exchangeImplementations", "class_replaceMethod", "class_addMethod"];

pub fn run(args: &[&str]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: cargo xtask rune-class-check");
        return ExitCode::FAILURE;
    }
    let top = Command::new("git").args(["rev-parse", "--show-toplevel"]).output().expect("git names the worktree of the current directory");
    let root = PathBuf::from(String::from_utf8(top.stdout).expect("git prints a UTF-8 path").trim_end());
    let listed = Command::new("git")
        .current_dir(&root)
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "--", "vendor/rune/*.rs", "crates/*.rs"])
        .output()
        .expect("git lists the source files");
    let files: Vec<(String, String)> = String::from_utf8(listed.stdout)
        .expect("git prints UTF-8 paths")
        .lines()
        .filter_map(|name| std::fs::read_to_string(root.join(name)).ok().map(|source| (name.to_string(), source)))
        .collect();
    let allowed = std::fs::read_to_string(root.join("xtask/checks/rune-classes.txt")).unwrap_or_default();
    let problems = evaluate(&files, &allowed);
    for problem in &problems {
        println!("{problem}");
    }
    println!("rune-class-check: {} problems; Rune makes its own classes and never changes the class of an object it did not create, nor adds or replaces a method on a class it did not create (dependencies are not read; AccessKit's adapter is the one known exception)", problems.len());
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn count(source: &str) -> usize {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| BANNED.iter().map(|name| line.matches(name).count()).sum::<usize>())
        .sum()
}

fn evaluate(files: &[(String, String)], allowed: &str) -> Vec<String> {
    let mut listed: HashMap<&str, usize> = HashMap::new();
    let mut problems = Vec::new();
    for line in allowed.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let path = fields.next().unwrap_or_default();
        match fields.next().and_then(|field| field.parse::<usize>().ok()) {
            Some(count) => { listed.insert(path, count); }
            None => problems.push(format!("{path}: the entry holds no count")),
        }
    }
    let mut seen = Vec::new();
    for (path, source) in files {
        let present = count(source);
        match listed.get(path.as_str()) {
            None if present > 0 => problems.push(format!("{path}: {present} class changes of objects or classes Rune did not make, not listed in xtask/checks/rune-classes.txt")),
            None => {}
            Some(&allowed) => {
                seen.push(path.as_str());
                if present > allowed {
                    problems.push(format!("{path}: {present} class changes, only {allowed} listed in xtask/checks/rune-classes.txt"));
                } else if present < allowed {
                    problems.push(format!("{path}: {present} class changes now, lower the entry to {present}"));
                }
            }
        }
    }
    problems.extend(listed.keys().filter(|path| !seen.contains(path)).map(|path| format!("{path}: remove the stale entry")));
    problems.sort();
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(source: &str) -> Vec<(String, String)> { vec![("vendor/rune/src/x.rs".to_string(), source.to_string())] }

    #[test]
    fn an_isa_swap_or_a_method_added_to_a_class_fails_the_check_and_a_comment_does_not() {
        let swap = "unsafe { AnyObject::set_class(&view, class) };";
        let add = "class_addMethod(class, selector, imp, types);";
        let replace = "method_setImplementation(method, wrapper);";
        for line in [swap, add, replace] {
            assert_eq!(evaluate(&file(line), "").len(), 1, "{line}");
        }
        assert!(evaluate(&file("// Kelvin 0.2.1 used object_setClass here"), "").is_empty());
        assert!(evaluate(&file("builder.add_method(sel!(isFlipped), flipped);"), "").is_empty());
    }

    #[test]
    fn the_allow_list_may_only_shrink() {
        let listed = "vendor/rune/src/x.rs\t2\treason\n";
        assert!(evaluate(&file("set_class(a); set_class(b);"), listed).is_empty());
        assert_eq!(evaluate(&file("set_class(a);"), listed).len(), 1);
        assert_eq!(evaluate(&file("set_class(a); set_class(b); set_class(c);"), listed).len(), 1);
        assert_eq!(evaluate(&file("fn quiet() {}"), listed).len(), 1);
    }
}
