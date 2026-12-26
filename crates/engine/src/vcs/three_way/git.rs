use std::path::Path;

use super::super::remote::{PullOutcome, PullResult};
use super::super::{Repo, VcsError};
use super::{Clash, Take, errors_neither_had, is_design_file, merge_texts, refilled};

pub struct DesignMerge {
    pub path: String,
    pub text: String,
    pub clashes: Vec<Clash>,
    ours: String,
    theirs: String,
}

impl Repo {
    fn blob(&self, spec: &str) -> Option<String> {
        self.git().try_run(&["cat-file", "blob", spec]).filter(|text| !text.contains(char::REPLACEMENT_CHARACTER))
    }

    fn changed(&self, from: &str, to: &str) -> Vec<String> {
        let listed = self.git().try_run(&["diff", "--name-only", "--no-renames", "--diff-filter=M", "-z", from, to]).unwrap_or_default();
        listed.split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect()
    }

    fn design_merges(&self, target: &str, take: &Take) -> Result<Vec<DesignMerge>, String> {
        let Some(base) = self.git().try_run(&["merge-base", "HEAD", target]).map(|oid| oid.trim().to_owned()) else { return Ok(Vec::new()) };
        let theirs_changed = self.changed(&base, target);
        let both = self.changed(&base, "HEAD").into_iter().filter(|path| theirs_changed.contains(path) && is_design_file(Path::new(path)));
        both.filter_map(|path| {
            let read = |rev: &str| self.blob(&format!("{rev}:{path}"));
            let (base, ours, theirs) = (read(&base)?, read("HEAD")?, read(target)?);
            if ours == theirs {
                return None;
            }
            let joined = merge_texts(Path::new(&path), &base, &ours, &theirs, &take.within(&path));
            Some(joined.map(|joined| DesignMerge { path, text: joined.text, clashes: joined.clashes, ours, theirs }))
        })
        .collect()
    }

    pub fn unmerged_design(&self, file: &str, take: &Take) -> Option<Result<DesignMerge, String>> {
        let path = format!("{}{file}", self.prefix());
        let read = |stage: u8| self.blob(&format!(":{stage}:{path}"));
        let (base, ours, theirs) = (read(1)?, read(2)?, read(3)?);
        let joined = merge_texts(Path::new(&path), &base, &ours, &theirs, take);
        Some(joined.map(|joined| DesignMerge { path, text: joined.text, clashes: joined.clashes, ours, theirs }))
    }

    pub(in super::super) fn merge_with_designs(&self, target: &str, message: &str, take: &Take) -> Option<PullOutcome> {
        let merges = match self.design_merges(target, take) {
            Ok(merges) if merges.is_empty() => return None,
            Ok(merges) => merges,
            Err(error) => return Some(PullOutcome::failed(PullResult::MergeFailed, error)),
        };
        let clashes: Vec<(String, Clash)> = merges.iter().flat_map(|merge| merge.clashes.iter().map(|clash| (merge.path.clone(), clash.clone()))).collect();
        let open = clashes.iter().filter(|(_, clash)| clash.taken.is_none()).count();
        if open > 0 {
            let mut outcome = PullOutcome::failed(PullResult::Conflict, format!("You and they changed the same things in {open} places. Nothing was changed yet."));
            outcome.clashes = clashes;
            outcome.theirs = Some(target.to_owned());
            return Some(outcome);
        }
        Some(self.commit_merge(target, message, &merges).unwrap_or_else(|error| {
            self.abort_merge();
            PullOutcome::failed(PullResult::MergeFailed, format!("Merge failed: {error}"))
        }))
    }

    fn abort_merge(&self) {
        if self.git().succeeds(&["rev-parse", "--verify", "-q", "MERGE_HEAD"]) {
            let _ = self.git().run(&["reset", "--hard", "HEAD"]);
            let _ = self.git().run(&["merge", "--abort"]);
        }
    }

    fn commit_merge(&self, target: &str, message: &str, merges: &[DesignMerge]) -> Result<PullOutcome, String> {
        let text = |error: VcsError| error.to_string();
        let started = self.git().run(&["-c", "core.hooksPath=/dev/null", "-c", "merge.kelvin.driver=false", "merge", "--no-ff", "--no-commit", target]);
        if !self.git().succeeds(&["rev-parse", "--verify", "-q", "MERGE_HEAD"]) {
            return Err(started.err().map(text).unwrap_or_else(|| "git did not start the merge".to_owned()));
        }
        let unmerged = self.git().run(&["diff", "--name-only", "--diff-filter=U", "-z"]).map_err(text)?;
        if unmerged.split('\0').any(|path| !path.is_empty() && !merges.iter().any(|merge| merge.path == path)) {
            self.abort_merge();
            return Ok(PullOutcome::new(PullResult::Conflict));
        }
        let mut errors = Vec::new();
        for merge in merges {
            let path = self.workdir().join(&merge.path);
            let mut joined = merge.text.clone();
            let mut unchecked = None;
            if path.extension().is_some_and(|extension| extension == "kicad_pcb") {
                match refilled(&path, &joined) {
                    Ok(filled) => joined = filled,
                    Err(error) => unchecked = Some(format!("{}: the zones were not filled: {error}", merge.path)),
                }
            }
            crate::atomic_file::write_text(&path, &joined).map_err(|error| format!("{}: {error}", merge.path))?;
            errors.extend(unchecked);
        }
        for merge in merges {
            self.git().run(&["add", "--", &merge.path]).map_err(text)?;
        }
        for merge in merges {
            let found = errors_neither_had(&self.workdir().join(&merge.path), &self.workdir().join(&merge.path), &merge.ours, &merge.theirs);
            let found = found.unwrap_or_else(|error| vec![format!("not checked: {error}")]);
            errors.extend(found.into_iter().map(|error| format!("{}: {error}", merge.path)));
        }
        self.git().run(&["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "--no-edit", "-m", message]).map_err(text)?;
        let mut outcome = PullOutcome::new(PullResult::Success);
        outcome.new_errors = errors;
        Ok(outcome)
    }
}
