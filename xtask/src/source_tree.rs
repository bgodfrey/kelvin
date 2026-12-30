use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::OnceLock;

pub(crate) struct SourceTree {
    pub(crate) root: PathBuf,
    rust: OnceLock<Vec<(String, String)>>,
}

impl SourceTree {
    pub(crate) fn new() -> Self {
        Self { root: worktree_root(), rust: OnceLock::new() }
    }

    pub(crate) fn rust(&self) -> &[(String, String)] {
        self.rust.get_or_init(|| rust_sources(&self.root))
    }
}

pub(crate) fn worktree_root() -> PathBuf {
    let shown = Command::new("git").args(["rev-parse", "--show-toplevel"]).output().expect("git names the worktree of the current directory");
    PathBuf::from(String::from_utf8(shown.stdout).expect("git prints a UTF-8 path").trim_end())
}

pub(crate) fn listed_files(root: &Path, patterns: &[&str]) -> Vec<String> {
    let listed = Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "--"])
        .args(patterns)
        .output()
        .expect("git lists the source files");
    assert!(listed.status.success(), "git ls-files: {}", String::from_utf8_lossy(&listed.stderr));
    String::from_utf8(listed.stdout).expect("git prints UTF-8 paths").lines().map(str::to_owned).collect()
}

pub(crate) fn listed_sources(root: &Path, patterns: &[&str]) -> Vec<(String, String)> {
    listed_files(root, patterns)
        .into_iter()
        .filter(|name| root.join(name).exists())
        .map(|name| {
            let source = std::fs::read_to_string(root.join(&name)).unwrap_or_else(|error| panic!("{name}: {error}"));
            (name, source)
        })
        .collect()
}

pub(crate) fn rust_sources(root: &Path) -> Vec<(String, String)> {
    listed_sources(root, &["*.rs", ":!vendor/"])
}

pub(crate) fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == "tests.rs" || name.ends_with("_tests.rs") || path.contains("/tests/")
}

pub(crate) fn allowed_counts(root: &Path, file: &str, noun: &str) -> (Vec<(String, usize)>, Vec<String>) {
    let text = std::fs::read_to_string(root.join("xtask/checks").join(file)).unwrap_or_default();
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut fields = line.split('\t');
        let key = fields.next().unwrap_or_default().to_string();
        match fields.next().and_then(|field| field.parse::<usize>().ok()) {
            Some(count) => entries.push((key, count)),
            None => problems.push(format!("{key}: the entry holds no {noun}")),
        }
    }
    (entries, problems)
}

pub(crate) fn report(check: &str, problems: &[String], note: &str) -> ExitCode {
    for problem in problems {
        println!("{problem}");
    }
    println!("{check}: {} problems{note}", problems.len());
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
