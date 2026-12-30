use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub fn run() -> ExitCode {
    let root = workspace_root();
    let groups = collect(&root);
    let mut crates: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut any_failed = false;
    for ((package, target_args), names) in &groups {
        let mut command = Command::new("cargo");
        command.args(["test", "-p", package]);
        if package != "kelvin-app" {
            command.args(["-p", "kelvin-app"]);
        }
        command.args(target_args);
        command.args(["--", "--ignored", "--exact"]);
        command.args(names);
        let outcome = command.output();
        let (mut passed, mut failed) = (0u64, 0u64);
        match &outcome {
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stdout);
                let errors = String::from_utf8_lossy(&output.stderr);
                for line in text.lines().chain(errors.lines()) {
                    if let Some((p, f)) = parse_result_line(line) {
                        passed += p;
                        failed += f;
                    }
                }
                if !output.status.success() {
                    any_failed = true;
                    eprintln!("cargo test -p {package} {target_args:?} exited with {}", output.status);
                    eprint!("{text}{errors}");
                }
            }
            Err(error) => {
                eprintln!("cargo test -p {package}: {error}");
                failed = names.len() as u64;
            }
        }
        let ran = passed + failed;
        if ran < names.len() as u64 {
            failed += names.len() as u64 - ran;
        }
        if failed > 0 {
            any_failed = true;
        }
        let entry = crates.entry(package.clone()).or_default();
        entry.0 += passed;
        entry.1 += failed;
    }
    for (package, (passed, failed)) in &crates {
        println!("{package}: {passed} passed, {failed} failed");
    }
    if crates.is_empty() {
        eprintln!("release-tests: no release tests found");
        return ExitCode::FAILURE;
    }
    if any_failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn workspace_root() -> PathBuf {
    let mut dir = std::env::current_dir().expect("the current directory is readable");
    loop {
        if dir.join("crates").is_dir() && dir.join("xtask").is_dir() {
            return dir;
        }
        if !dir.pop() {
            return std::env::current_dir().expect("the current directory is readable");
        }
    }
}

fn parse_result_line(line: &str) -> Option<(u64, u64)> {
    let rest = line.trim().strip_prefix("test result:")?;
    let passed_at = rest.find("passed")?;
    let failed_at = rest.find("failed")?;
    let passed: u64 = rest[..passed_at].split_whitespace().last()?.parse().ok()?;
    let failed: u64 = rest[..failed_at].split_whitespace().last()?.parse().ok()?;
    Some((passed, failed))
}

struct Package {
    dir: PathBuf,
    name: String,
    bin_names: Vec<(String, String)>,
}

fn read_package(dir: &Path) -> Option<Package> {
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    let mut name = None;
    let mut bin_names = Vec::new();
    let mut section = "";
    let mut pending_bin: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            section = line;
            pending_bin = None;
            continue;
        }
        if section == "[package]" && name.is_none() {
            if let Some(value) = line.strip_prefix("name =") {
                name = Some(unquote(value.trim()));
            }
        }
        if section == "[[bin]]" {
            if let Some(value) = line.strip_prefix("name =") {
                pending_bin = Some(unquote(value.trim()));
            }
            if let Some(value) = line.strip_prefix("path =") {
                if let Some(bin_name) = pending_bin.take() {
                    bin_names.push((unquote(value.trim()), bin_name));
                }
            }
        }
    }
    Some(Package { dir: dir.to_path_buf(), name: name?, bin_names })
}

fn unquote(text: &str) -> String {
    text.trim().trim_matches('"').to_string()
}

fn packages(root: &Path) -> Vec<Package> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir() && path.join("Cargo.toml").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            if let Some(package) = read_package(&dir) {
                found.push(package);
            }
        }
    }
    if let Some(package) = read_package(&root.join("xtask")) {
        found.push(package);
    }
    found
}

type Groups = BTreeMap<(String, Vec<String>), Vec<String>>;

fn collect(root: &Path) -> Groups {
    let mut groups: Groups = BTreeMap::new();
    for package in packages(root) {
        let src = package.dir.join("src");
        let mut roots: Vec<(PathBuf, Vec<String>)> = Vec::new();
        if src.join("lib.rs").is_file() {
            roots.push((src.join("lib.rs"), vec!["--lib".to_string()]));
        }
        if src.join("main.rs").is_file() {
            let bin_name = package.bin_names.iter().find(|(path, _)| path == "src/main.rs").map_or_else(|| package.name.clone(), |(_, name)| name.clone());
            roots.push((src.join("main.rs"), vec!["--bin".to_string(), bin_name]));
        }
        if let Ok(entries) = std::fs::read_dir(src.join("bin")) {
            let mut bins: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "rs")).collect();
            bins.sort();
            for bin in bins {
                let stem = bin.file_stem().expect("a bin file name").to_string_lossy().to_string();
                roots.push((bin, vec!["--bin".to_string(), stem]));
            }
        }
        if let Ok(entries) = std::fs::read_dir(package.dir.join("tests")) {
            let mut tests: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "rs")).collect();
            tests.sort();
            for test in tests {
                let target_args = target_for_test_file(&package.dir.join("tests"), &test);
                roots.push((test, target_args));
            }
        }
        for (file, target_args) in roots {
            let module_dir = if file.parent() == Some(package.dir.join("tests").as_path()) {
                file.parent().expect("a tests directory").to_path_buf()
            } else {
                module_dir_of(&file)
            };
            let mut names = Vec::new();
            walk(&file, &module_dir, &[], &mut names);
            if !names.is_empty() {
                groups.entry((package.name.clone(), target_args)).or_default().extend(names);
            }
        }
    }
    groups
}

fn target_for_test_file(tests_dir: &Path, file: &Path) -> Vec<String> {
    debug_assert_eq!(file.parent(), Some(tests_dir));
    let stem = file.file_stem().expect("a test file name").to_string_lossy().to_string();
    vec!["--test".to_string(), stem]
}

fn module_dir_of(file: &Path) -> PathBuf {
    let parent = file.parent().expect("a source file in a directory").to_path_buf();
    let stem = file.file_stem().expect("a source file name").to_string_lossy().to_string();
    if stem == "lib" || stem == "main" || stem == "mod" {
        parent
    } else {
        parent.join(stem)
    }
}

fn walk(file: &Path, module_dir: &Path, prefix: &[String], found: &mut Vec<String>) {
    let Ok(source) = std::fs::read_to_string(file) else { return };
    walk_source(&source, file.parent().unwrap_or(module_dir), module_dir, prefix, found);
}

fn walk_source(source: &str, source_dir: &Path, module_dir: &Path, prefix: &[String], found: &mut Vec<String>) {
    let mut inline: Vec<(String, i32)> = Vec::new();
    let mut depth: i32 = 0;
    let mut pending_release = false;
    let mut mac_only = false;
    let mut module_path = None;
    let mut in_block_comment = false;
    for raw_line in source.lines() {
        while inline.last().is_some_and(|(_, open_depth)| *open_depth > depth) {
            inline.pop();
        }
        let line = code_only(raw_line, &mut in_block_comment);
        let trimmed = raw_line.trim();
        if line.trim_start().starts_with("#[") {
            if let Some(path) = trimmed.strip_prefix("#[path").and_then(|s| s.trim_start().strip_prefix('=')).and_then(|s| s.trim().strip_suffix(']')) {
                module_path = Some(source_dir.join(unquote(path)));
            } else if trimmed == r#"#[cfg(target_os = "macos")]"# {
                mac_only = true;
            } else if trimmed.starts_with("#[ignore") {
                pending_release = release_ignore_attr(trimmed);
            }
            depth += brace_delta(&line);
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let on_host = !std::mem::take(&mut mac_only) || cfg!(target_os = "macos");
        let explicit_path = module_path.take();
        let mut current_prefix: Vec<String> = prefix.to_vec();
        current_prefix.extend(inline.iter().map(|(name, _)| name.clone()));
        if let Some(name) = mod_declaration(&line) {
            match name {
                ModKind::File(name) => {
                    let child_dir = module_dir.join(&name);
                    let mut child_prefix = current_prefix.clone();
                    child_prefix.push(name);
                    if let Some(path) = explicit_path {
                        walk(&path, path.parent().unwrap_or(source_dir), &child_prefix, found);
                    } else if let Some(path) = [child_dir.with_extension("rs"), child_dir.join("mod.rs")].into_iter().find(|path| path.is_file()) {
                        walk(&path, &child_dir, &child_prefix, found);
                    }
                }
                ModKind::Inline(name) => {
                    if brace_delta(&line) > 0 {
                        inline.push((name, depth + brace_delta(&line)));
                    }
                }
            }
            pending_release = false;
            depth += brace_delta(&line);
            continue;
        }
        if let Some(function) = function_name(&line) {
            if pending_release && on_host {
                let mut full = current_prefix.clone();
                full.push(function);
                found.push(full.join("::"));
            }
        }
        pending_release = false;
        depth += brace_delta(&line);
    }
}

enum ModKind {
    File(String),
    Inline(String),
}

fn mod_declaration(code_line: &str) -> Option<ModKind> {
    let words: Vec<&str> = code_line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|word| !word.is_empty()).collect();
    let at = words.iter().position(|word| *word == "mod")?;
    let name = words.get(at + 1)?;
    if code_line.contains(&format!("mod {name};")) || code_line.contains(&format!("mod {name} ;")) {
        Some(ModKind::File(name.to_string()))
    } else if code_line.contains('{') {
        Some(ModKind::Inline(name.to_string()))
    } else {
        None
    }
}

fn function_name(code_line: &str) -> Option<String> {
    let words: Vec<&str> = code_line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|word| !word.is_empty()).collect();
    let at = words.iter().position(|word| *word == "fn")?;
    words.get(at + 1).map(std::string::ToString::to_string)
}

fn release_ignore_attr(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("#[ignore") else { return false };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix('=') else { return false };
    rest.trim_start().starts_with("\"release:")
}

#[cfg(test)]
fn scan_source(source: &str, prefix: &[&str]) -> Vec<String> {
    let owned: Vec<String> = prefix.iter().map(|part| part.to_string()).collect();
    let mut found = Vec::new();
    walk_source(source, Path::new(""), Path::new(""), &owned, &mut found);
    found
}

fn brace_delta(code_line: &str) -> i32 {
    code_line.chars().map(|c| match c {
        '{' => 1,
        '}' => -1,
        _ => 0,
    }).sum()
}

fn code_only(line: &str, in_block_comment: &mut bool) -> String {
    let mut out = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if *in_block_comment {
            if c == '*' && next == Some('/') {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('/') {
            break;
        }
        if c == '/' && next == Some('*') {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        if c == 'r' && (next == Some('"') || next == Some('#')) {
            let mut hashes = 0;
            let mut j = i + 1;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if chars.get(j) == Some(&'"') {
                let end: String = std::iter::once('"').chain(std::iter::repeat('#').take(hashes)).collect();
                let rest: String = chars[j + 1..].iter().collect();
                match rest.find(&end) {
                    Some(at) => {
                        i = j + 1 + at + end.len();
                        continue;
                    }
                    None => break,
                }
            }
        }
        if c == '"' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == '\'' {
            let mut j = i + 1;
            if chars.get(j) == Some(&'\\') {
                j += 1;
            }
            if j + 1 < chars.len() && chars[j + 1] == '\'' {
                i = j + 2;
                continue;
            }
            out.push(c);
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sibling_test_file_uses_the_declared_module_name_for_exact_matching() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/engine/src/core/design.rs");
        let mut names = Vec::new();
        walk(&file, &module_dir_of(&file), &["core".into(), "design".into()], &mut names);
        assert!(names.iter().any(|name| name == "core::design::tests::a_ratsnest_worker_panic_gives_the_connectivity_of_a_healthy_worker"));
    }

    #[test]
    fn an_ignored_macos_test_counts_only_on_a_mac_and_the_next_test_always_counts() {
        let source = concat!(
            "mod inner {\n",
            "#[cfg(target_os = \"macos\")]\n#[test]\n#[ignore = \"release: disk image\"]\nfn image() {}\n",
            "#[ignore = \"release: guards the matcher\"]\n#[test]\nfn matched_case() {}\n",
            "}\n",
        );
        let found = scan_source(source, &["cli"]);
        if cfg!(target_os = "macos") {
            assert_eq!(found, ["cli::inner::image", "cli::inner::matched_case"]);
        } else {
            assert_eq!(found, ["cli::inner::matched_case"]);
        }
    }

}
