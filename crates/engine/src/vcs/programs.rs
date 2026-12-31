use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const TRUSTED: &str = "kelvin.trustedrepository";

const WITHOUT_FILE_CONTENT: [&str; 21] = [
    "branch", "cat-file", "clone", "commit-tree", "config", "for-each-ref", "hash-object", "init", "log", "ls-files", "ls-tree", "merge-base", "mktree", "remote", "rev-list", "rev-parse", "show", "show-ref",
    "symbolic-ref", "update-index", "update-ref",
];

const WITH_HELPERS: [&str; 8] = ["commit", "fetch", "ls-remote", "merge", "pull", "push", "rebase", "tag"];

#[derive(Debug, Default)]
pub(super) struct Programs {
    trusted: bool,
    filters: Vec<String>,
    helpers: Vec<String>,
    ssh: bool,
    converters: bool,
    own_hooks_path: bool,
    root: PathBuf,
    submodules: OnceLock<Vec<(PathBuf, Programs)>>,
}

fn split(key: &str) -> (String, &str, String) {
    let (section, rest) = key.split_once('.').unwrap_or((key, ""));
    let (subsection, name) = rest.rsplit_once('.').unwrap_or(("", rest));
    (section.to_ascii_lowercase(), subsection, name.to_ascii_lowercase())
}

fn root_of(dir: &Path) -> PathBuf {
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    dir.ancestors().find(|folder| folder.join(".git").exists()).unwrap_or(&dir).to_path_buf()
}

fn starts_this_kelvin(driver: &str) -> bool {
    let Some((program, arguments)) = driver.strip_prefix('\'').and_then(|rest| rest.split_once('\'')) else { return false };
    let folder = |program: &Path| std::fs::canonicalize(program).ok().and_then(|program| program.parent().map(Path::to_path_buf));
    let Ok(running) = std::env::current_exe() else { return false };
    let stable = crate::update::stable_cli(&running);
    let named = folder(Path::new(program));
    arguments == " merge %O %A %B -o %A --path %P" && named.is_some() && (named == folder(&running) || named == folder(&stable))
}

fn has_pre_push_hook(dir: &Path) -> bool {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(["rev-parse", "--git-path", "hooks/pre-push"]).stdin(Stdio::null());
    let found = crate::command_line::without_a_window(&mut command).output();
    found.is_ok_and(|output| dir.join(String::from_utf8_lossy(&output.stdout).trim_end()).is_file())
}

fn submodules_of(root: &Path, known: &mut Vec<(PathBuf, Programs)>) {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "ls-files", "--stage", "-z"]).stdin(Stdio::null());
    let Ok(listed) = crate::command_line::without_a_window(&mut command).output() else { return };
    for entry in String::from_utf8_lossy(&listed.stdout).split('\0').filter(|entry| entry.starts_with("160000 ")) {
        let Some((_, path)) = entry.split_once('\t') else { continue };
        let Ok(folder) = std::fs::canonicalize(root.join(path)) else { continue };
        if folder.join(".git").exists() && folder != root && known.iter().all(|(seen, _)| *seen != folder) {
            known.push((folder.clone(), Programs::read(&folder, None)));
            submodules_of(&folder, known);
        }
    }
}

impl Programs {
    pub(super) fn read(dir: &Path, git_dir: Option<&Path>) -> Programs {
        let mut command = Command::new("git");
        command.arg("-C").arg(dir);
        if let Some(git_dir) = git_dir {
            command.arg("--git-dir").arg(git_dir);
        }
        command.args(["config", "--list", "--show-scope", "--includes", "-z"]).stdin(Stdio::null());
        let listed = crate::command_line::without_a_window(&mut command).output();
        let mut found = Programs { root: root_of(dir), ..Programs::default() };
        match listed {
            Ok(output) if output.status.success() => found.collect(&String::from_utf8_lossy(&output.stdout)),
            _ => found.filters.push("a configuration that Git cannot list".to_owned()),
        }
        found
    }

    fn collect(&mut self, listed: &str) {
        let mut fields = listed.split('\0');
        while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            if !matches!(scope, "local" | "worktree") {
                self.trusted |= key.eq_ignore_ascii_case(TRUSTED) && (value == "*" || std::fs::canonicalize(value).is_ok_and(|path| path == self.root));
                self.own_hooks_path |= key.eq_ignore_ascii_case("core.hookspath");
                continue;
            }
            let (section, _, name) = split(key);
            let list = match (section.as_str(), name.as_str()) {
                ("core", "hookspath") => {
                    self.own_hooks_path = false;
                    continue;
                }
                ("core", "sshcommand") => {
                    self.ssh = true;
                    continue;
                }
                ("diff", "textconv") => {
                    self.converters = true;
                    continue;
                }
                ("filter", "clean" | "smudge" | "process") => &mut self.filters,
                ("merge", "driver") if key == "merge.kelvin.driver" && starts_this_kelvin(value) => continue,
                ("merge", "driver")
                | ("credential", "helper")
                | ("core", "gitproxy" | "askpass" | "alternaterefscommand")
                | ("gpg", "program" | "defaultkeycommand")
                | ("protocol", "allow")
                | ("remote", "uploadpack" | "receivepack" | "vcs") => &mut self.helpers,
                _ => continue,
            };
            if !list.iter().any(|known| known == key) {
                list.push(key.to_owned());
            }
        }
    }

    fn named(&self, verb: &str) -> Vec<String> {
        let filters = self.filters.iter().filter(|_| !WITHOUT_FILE_CONTENT.contains(&verb));
        filters.chain(self.helpers.iter().filter(|_| WITH_HELPERS.contains(&verb))).cloned().collect()
    }

    pub(super) fn diff_options(&self, for_history: bool) -> &'static [&'static str] {
        if for_history {
            &["--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty"]
        } else if self.converters && !self.trusted {
            &["--no-ext-diff", "--no-textconv"]
        } else {
            &["--no-ext-diff"]
        }
    }

    pub(super) fn refusal(&self, verb: &str, dir: &Path) -> Option<String> {
        if self.trusted {
            return None;
        }
        let mut named = self.named(verb);
        if !WITHOUT_FILE_CONTENT.contains(&verb) {
            let submodules = self.submodules.get_or_init(|| {
                let mut known = Vec::new();
                submodules_of(&self.root, &mut known);
                known
            });
            for (folder, programs) in submodules {
                let folder = folder.strip_prefix(&self.root).unwrap_or(folder).display();
                named.extend(programs.named(verb).iter().map(|name| format!("{name} in the submodule {folder}")));
            }
        }
        if verb == "push" && !self.own_hooks_path && has_pre_push_hook(dir) {
            named.push("the pre-push hook".to_owned());
        }
        (!named.is_empty()).then(|| {
            format!(
                "This repository's own settings start programs: {}. Kelvin did not run them. If you trust this repository, run: git config --global --add kelvin.trustedRepository \"{}\"",
                named.join(", "),
                self.root.display()
            )
        })
    }

    pub(super) fn quiet(&self, command: &mut Command, for_history: bool) {
        let mut settings = vec![("log.showSignature".to_owned(), "false"), ("core.fsmonitor".to_owned(), "false"), ("diff.submodule".to_owned(), "short")];
        if self.trusted && !for_history {
            return;
        }
        if for_history || !self.own_hooks_path {
            settings.push(("core.hooksPath".to_owned(), "/dev/null"));
        }
        if self.ssh || !self.helpers.is_empty() {
            command.env("GIT_NO_LAZY_FETCH", "1");
        }
        if for_history {
            for key in &self.filters {
                if let Some((driver, _)) = key.rsplit_once('.') {
                    settings.extend(["clean", "smudge", "process"].map(|name| (format!("{driver}.{name}"), "")));
                    settings.push((format!("{driver}.required"), "false"));
                }
            }
        }
        let present: usize = std::env::var("GIT_CONFIG_COUNT").ok().and_then(|count| count.parse().ok()).unwrap_or(0);
        for (at, (key, value)) in settings.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{}", present + at), key).env(format!("GIT_CONFIG_VALUE_{}", present + at), value);
        }
        command.env("GIT_CONFIG_COUNT", (present + settings.len()).to_string());
    }
}
