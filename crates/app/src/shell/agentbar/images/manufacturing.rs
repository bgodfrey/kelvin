use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TryRecvError};

use kelvin_ax::crew::MAX_BRIEF;
use super::{Draft, run};

pub(in crate::shell) const FILES: &[&str] = &["zip", "csv", "tsv", "pos", "cpl", "bom", "gbr", "ger", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "drl", "xln"];

pub(in crate::shell) fn accepts(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| FILES.iter().any(|v| ext.eq_ignore_ascii_case(v)))
}

pub(super) fn load(bar: &mut Draft, problem: &mut Option<String>, paths: &[PathBuf], wake: Option<run::Waker>) -> bool {
    let selected: Vec<_> = paths.iter().filter(|p| accepts(p)).take(9).cloned().collect();
    if selected.is_empty() { return false; }
    if bar.documents.is_some() || selected.len() > 8 {
        *problem = Some("Wait for the current files to finish, then add up to eight files at once.".into());
        return true;
    }
    let (tx, rx) = mpsc::channel();
    bar.documents = Some(rx);
    *problem = None;
    kelvin_engine::threads::run_on_thread_or_here("kelvin-chat-files", move || {
        let result = selected.iter().map(|path| kelvin_ax::attachments::manufacturing_data(path).map_err(|e| format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy())))
            .collect::<Result<Vec<_>, _>>().map(|rows| rows.join("\n\n"));
        if tx.send(result).is_ok() && let Some(wake) = wake { wake(); }
    });
    true
}

pub(in crate::shell) fn poll(bar: &mut Draft, edit: &mut rune::TextEdit, problem: &mut Option<String>) -> bool {
    let Some(rx) = &bar.documents else { return false };
    let result = match rx.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("Could not prepare the files. Try again.".into()),
        Ok(data) => data,
    };
    bar.documents = None;
    match result {
        Ok(data) => {
            let sep = if edit.text.is_empty() { "" } else { "\n\n" };
            if edit.text.chars().count() + sep.len() + data.chars().count() > MAX_BRIEF {
                *problem = Some("The files and message exceed 40,000 characters. Send fewer files together.".into());
            } else {
                edit.set_caret(edit.text.len());
                edit.insert(&format!("{sep}{data}"));
            }
        }
        Err(error) => *problem = Some(error),
    }
    true
}
