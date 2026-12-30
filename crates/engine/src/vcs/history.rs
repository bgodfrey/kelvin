// Port of the history and remote-tracking queries of KiCad 10.0.8 common/git/kicad_git_common.cpp and
// common/git/libgit_backend.cpp.

use std::collections::{BTreeMap, BTreeSet};

use super::{Repo, VcsError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetails {
    pub sha: String,
    pub first_line: String,
    pub message: String,
    pub author: String,
    pub date: i64,
    pub date_text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DifferentFiles {
    pub ahead: BTreeSet<String>,
    pub behind: BTreeSet<String>,
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn format_commit_date(seconds: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let in_day = seconds.rem_euclid(86_400);
    format!("{year:04}-{}-{day:02} {:02}:{:02}:{:02}", MONTHS[month as usize - 1], in_day / 3_600, in_day % 3_600 / 60, in_day % 60)
}

pub fn format_iso_combined(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let in_day = seconds.rem_euclid(86_400);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", in_day / 3_600, in_day % 3_600 / 60, in_day % 60)
}

fn first_line(message: &str) -> &str {
    message.split('\n').next().unwrap_or_default()
}

impl Repo {
    pub fn log(&self, rev: &str, limit: usize) -> Result<Vec<CommitDetails>, VcsError> {
        if rev.starts_with('-') {
            return Err(VcsError::Git { command: "log".to_string(), code: None, message: "a revision does not start with a hyphen".to_string() });
        }
        let limit = format!("--max-count={limit}");
        let output = match self.git().run(&["log", &limit, "--format=%H%x1f%an%x1f%at%x1f%B%x1e", rev, "--"]) {
            Ok(output) => output,
            Err(_) if rev == "HEAD" && self.git().head_is_unborn() => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        Ok(output
            .split('\x1e')
            .map(|record| record.trim_start_matches('\n'))
            .filter(|record| !record.is_empty())
            .map(|record| {
                let mut fields = record.splitn(4, '\x1f');
                let sha = fields.next().unwrap_or_default().to_string();
                let author = fields.next().unwrap_or_default().to_string();
                let date: i64 = fields.next().unwrap_or_default().parse().unwrap_or_default();
                let message = fields.next().unwrap_or_default();
                CommitDetails {
                    sha,
                    first_line: first_line(message).to_string(),
                    message: message.trim_end_matches('\n').to_string(),
                    author,
                    date,
                    date_text: format_commit_date(date),
                }
            })
            .collect())
    }

    pub fn branch_names(&self) -> Vec<String> {
        let Some(list) = self.git().try_run(&["for-each-ref", "--format=%(refname)%09%(committerdate:unix)%09%(HEAD)", "refs/heads"]) else {
            return Vec::new();
        };
        let mut current = None;
        let mut by_time: BTreeMap<i64, String> = BTreeMap::new();
        for line in list.lines() {
            let mut fields = line.splitn(3, '\t');
            let name = fields.next().unwrap_or_default().strip_prefix("refs/heads/").unwrap_or_default().to_string();
            let Some(time) = fields.next().and_then(|time| time.parse::<i64>().ok()) else { continue };
            if fields.next() == Some("*") {
                current = Some(name);
            } else {
                by_time.entry(time).or_insert(name);
            }
        }
        current.into_iter().chain(by_time.into_values().rev()).collect()
    }

    pub fn project_dirs(&self) -> Vec<String> {
        let Some(list) = self.git().try_run(&["ls-tree", "-r", "--name-only", "-z", "HEAD"]) else { return Vec::new() };
        let mut projects: Vec<String> = list
            .split('\0')
            .filter(|path| path.rsplit('/').next().is_some_and(|name| name.ends_with(".kicad_pro") || name.ends_with(".pro")))
            .map(str::to_string)
            .collect();
        projects.sort_by(|a, b| {
            let depth = |path: &String| path.matches('/').count();
            depth(a).cmp(&depth(b)).then_with(|| a.cmp(b))
        });
        projects
    }

    fn upstream_oid(&self) -> Option<String> {
        self.git().try_run(&["rev-parse", "--verify", "-q", "@{upstream}"]).map(|oid| oid.trim().to_string())
    }

    fn changed_paths(&self, old: &str, new: &str) -> BTreeSet<String> {
        let list = self.git().try_run(&["diff-tree", "-r", "-z", "--name-only", "--no-renames", old, new]).unwrap_or_default();
        list.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect()
    }

    pub fn different_files(&self) -> DifferentFiles {
        let Some(head) = self.git().try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string()) else {
            return DifferentFiles::default();
        };
        let Some(remote) = self.upstream_oid() else { return DifferentFiles::default() };
        let Some(base) = self.git().try_run(&["merge-base", &head, &remote]).map(|oid| oid.trim().to_string()) else {
            return DifferentFiles::default();
        };
        let actually_different = self.changed_paths(&head, &remote);
        let keep = |set: BTreeSet<String>| set.into_iter().filter(|path| actually_different.contains(path)).collect();
        DifferentFiles { ahead: keep(self.changed_paths(&base, &head)), behind: keep(self.changed_paths(&base, &remote)) }
    }

    pub fn has_local_commits(&self) -> bool {
        if self.git().head_is_unborn() {
            return false;
        }
        if self.upstream_oid().is_none() {
            return true;
        }
        self.git().try_run(&["rev-list", "-1", "HEAD", "^@{upstream}"]).is_some_and(|output| !output.trim().is_empty())
    }

    pub fn has_push_and_pull_remote(&self) -> bool {
        self.git().try_run(&["remote"]).is_some_and(|list| !list.trim().is_empty())
    }

    pub fn remote_name(&self) -> String {
        if self.git().head_is_unborn() {
            return String::new();
        }
        if self.upstream_oid().is_some()
            && let Some(branch) = self.git().try_run(&["symbolic-ref", "-q", "--short", "HEAD"])
        {
            let remote = self.git().try_run(&["config", "--get", &format!("branch.{}.remote", branch.trim())]).unwrap_or_default();
            return match remote.trim() {
                "." => String::new(),
                name => name.to_string(),
            };
        }
        let list = self.git().try_run(&["remote"]).unwrap_or_default();
        let remotes: Vec<&str> = list.lines().collect();
        match remotes.as_slice() {
            [only] => (*only).to_string(),
            _ if remotes.contains(&"origin") => "origin".to_string(),
            _ => String::new(),
        }
    }

    pub fn remote_name_or_default(&self) -> String {
        let name = self.remote_name();
        if name.is_empty() { "origin".to_string() } else { name }
    }

    pub fn upstream_shorthand(&self) -> String {
        if self.git().head_is_unborn() {
            return String::new();
        }
        let Some(branch) = self.git().try_run(&["symbolic-ref", "-q", "--short", "HEAD"]) else { return String::new() };
        match self.git().try_run(&["rev-parse", "--abbrev-ref", "@{upstream}"]) {
            Some(upstream) if !upstream.trim().is_empty() => upstream.trim().to_string(),
            _ => format!("{}/{}", self.remote_name_or_default(), branch.trim()),
        }
    }
}

impl Repo {
    pub fn diff(&self, from: Option<&str>, to: Option<&str>, staged: bool, paths: &[String]) -> Result<(Vec<(String, String)>, String), VcsError> {
        let mut revisions: Vec<&str> = Vec::new();
        if staged {
            revisions.push("--cached");
        }
        revisions.extend(from);
        revisions.extend(to);
        if revisions.iter().any(|revision| revision.starts_with('-') && *revision != "--cached") {
            return Err(VcsError::Git { command: "diff".to_string(), code: None, message: "a revision does not start with a hyphen".to_string() });
        }
        let mut names = vec!["diff", "--name-status", "-z", "--no-renames", "--no-ext-diff"];
        let mut patch = vec!["diff", "--no-renames", "--no-ext-diff", "--no-color"];
        for args in [&mut names, &mut patch] {
            args.extend(&revisions);
            args.push("--");
            args.extend(paths.iter().map(String::as_str));
        }
        let listing = self.git().run(&names)?;
        let fields: Vec<&str> = listing.split('\0').filter(|field| !field.is_empty()).collect();
        let files = fields.chunks_exact(2).map(|pair| (pair[1].to_string(), pair[0].to_string())).collect();
        Ok((files, self.git().run(&patch)?))
    }
}
