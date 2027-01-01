use std::io::{BufRead, Write};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kelvin_ax::access::Level;
use kelvin_ax::claim;
use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::project::lockfile::held_by_another_process_in;
use kelvin_engine::vcs::{AUTOSAVE_BASELINE, DraftState, HistoryConfig, HistoryManager, LocalHistory, RecoveryOffer, autosave_snapshot, autosave_write, format_commit_date, project_file_names};
use serde_json::{Value, json};

use crate::mcp::{self, Tool};
use crate::session::Session;

const SPACING: Duration = Duration::from_secs(10);
const RECOVERED: [&str; 3] = ["kicad_sch", "kicad_pcb", "kicad_plan"];

enum Offer {
    History(RecoveryOffer, std::collections::BTreeMap<String, Option<String>>),
    Files(Vec<(PathBuf, PathBuf)>),
}

#[derive(Default)]
pub(crate) struct Recovery {
    offer: Option<Offer>,
    said: bool,
    copied: Option<u64>,
    started: Option<Instant>,
    writing: Option<JoinHandle<bool>>,
    marked: bool,
    files_at_open: Vec<String>,
    pub(crate) held: Option<String>,
    route_candidate: bool,
}

fn why_not_saved_unasked(draft: &DraftState) -> Option<String> {
    if !draft.changed.is_empty() {
        return Some(format!("do: recover: true wrote and loaded nothing: {} changed on disk after the draft was taken, or the draft has no record of what it started from. do {{recover: 'load'}} reads the draft for inspection", draft.changed.join(", ")));
    }
    draft.route_candidate.then(|| "do: recover: true wrote and loaded nothing: the draft is an unfinished route, which is saved only when asked. do {recover: 'load'} reads it; do {save: true} then keeps it".to_owned())
}

impl Drop for Recovery {
    fn drop(&mut self) {
        self.wait();
    }
}

fn history(engine: &Engine) -> (LocalHistory, HistoryConfig) {
    let config = HistoryConfig::for_agent(&engine.design().dir);
    (LocalHistory::with_config(&engine.design().dir, config.clone()), config)
}

fn documents(engine: &Engine) -> Vec<PathBuf> {
    let design = engine.design();
    let screens = design.schematic.iter().flat_map(|schematic| (0..schematic.screens.len()).map(DocId::Screen));
    screens.chain(design.board.iter().map(|_| DocId::Board)).map(|doc| design.file(doc).to_path_buf())
        .chain(design.board.iter().filter_map(|(file, _)| kelvin_engine::vcs::distance_sidecar(file))).chain(design.plan_file()).collect()
}

fn stamp(time: SystemTime) -> String {
    format!("{} UTC", format_commit_date(time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)))
}

pub(crate) fn converse(session: &mut Session, tools: &[Tool<Session>], instructions: &str, input: impl BufRead + Send, output: impl Write) -> std::io::Result<()> {
    let ended = mcp::serve(session, tools, instructions, input, output);
    session.keep_copy(true);
    ended
}

impl Session {
    pub(crate) fn keep_copy(&mut self, closing: bool) {
        if self.claim.is_none() && self.has_unsaved() {
            self.claim = self.opened.as_deref().and_then(|path| claim::take(path).ok());
        }
        if let Some(engine) = &self.engine
            && self.claim.is_some()
            && self.access.level() >= Level::Design
        {
            self.recovery.keep(engine, closing);
        }
    }

    pub(crate) fn keep_draft(&mut self) -> bool {
        let Some(engine) = &self.engine else { return false };
        let design = engine.design();
        let recoverable = |&doc: &DocId| match doc {
            DocId::Board => design.file(doc).starts_with(&design.dir),
            DocId::Screen(_) => {
                let file = design.file(doc);
                file.starts_with(&design.dir) && design.schematic().kept_from_writing(file).is_none()
            }
            _ => false,
        };
        if engine.project_modified() || engine.drc_rules_modified() || engine.modified().is_empty() || !engine.modified().iter().all(recoverable) {
            return false;
        }
        let revision = engine.revision();
        self.keep_copy(true);
        self.recovery.copied == Some(revision)
    }

    pub(crate) fn recover(&mut self, save: bool) -> Result<DraftState, String> {
        self.access.save(self.engine.as_ref()).map_err(|why| why.to_string())?;
        if self.claim.is_none() {
            self.claim = self.opened.as_deref().map(claim::take).transpose()?;
        }
        let engine = self.engine.as_ref().ok_or("do: no design is open; pass path")?;
        let path = self.opened.clone().ok_or("do: no project path")?;
        let (state, draft) = self.recovery.draft(engine)?;
        if save && let Some(why) = why_not_saved_unasked(&state) {
            return Err(why);
        }
        let loaded = Engine::open_draft(&path, &draft)?;
        if !engine.disk_changes().is_empty() || !loaded.disk_changes().is_empty() {
            return Err("Files changed. Reopen the project to refresh the offer.".into());
        }
        let revision = loaded.revision();
        self.adopt(loaded, Some(path));
        self.recovery.offer = None;
        self.recovery.said = true;
        self.recovery.route_candidate = state.route_candidate;
        self.recovery.held = (!state.changed.is_empty()).then(|| format!("do: nothing was written. This draft is for inspection only: {} changed on disk after it was taken, or it has no record of what it started from, and a save would replace that. open {{path, discard: true}} drops the draft and reads the files again", state.changed.join(", ")));
        self.recovery.copied = self.recovery.held.is_none().then_some(revision);
        Ok(state)
    }
}

impl Recovery {
    pub(crate) fn of(engine: &Engine) -> Recovery {
        let (history, config) = history(engine);
        let offer = if held_by_another_process_in(&engine.design().dir) {
            None
        } else if config.enabled {
            history.checked_recovery_offer().map(|(offer, disk)| Offer::History(offer, disk))
        } else {
            let open = documents(engine);
            let mut stale = HistoryManager::new(history).find_stale_autosave_files(&RECOVERED);
            stale.retain(|(_, file)| open.contains(file));
            (!stale.is_empty()).then_some(Offer::Files(stale))
        };
        let mut recovery = Recovery::default();
        recovery.offer = offer;
        recovery.files_at_open = project_file_names(&engine.design().dir);
        recovery
    }

    pub(crate) fn note(&mut self, engine: &Engine) -> Option<String> {
        if self.said {
            return None;
        }
        let (autosaved, draft) = match self.offer.as_ref()? {
            Offer::History(offer, _) => (Some(offer.autosaved), history(engine).0.draft_state(offer)),
            Offer::Files(stale) => (
                stale.iter().filter_map(|(copy, _)| std::fs::metadata(copy).and_then(|meta| meta.modified()).ok()).max(),
                history(engine).0.autosave_file_draft(stale).map_or_else(|_| DraftState::default(), |(state, _)| state),
            ),
        };
        self.said = true;
        let mut recovery = json!({ "autosaved": autosaved.map_or(Value::Null, |time| json!(stamp(time))), "files": draft.files });
        let next = if !draft.changed.is_empty() {
            recovery["changed_since"] = json!(draft.changed);
            "an earlier session left unsaved work, but the files changed after it or it has no record of them; do {recover: 'load'} reads it for inspection and writes nothing, open with discard: true drops it"
        } else if draft.route_candidate {
            recovery["route_candidate"] = json!(true);
            "an earlier session left an unfinished route; do {recover: 'load'} reads it and writes nothing, do {save: true} then keeps it, open with discard: true drops it"
        } else {
            "an earlier session left unsaved work; do {recover: 'load'} reads it and writes nothing, do {recover: true} also checks and saves it, open with discard: true drops it"
        };
        Some(kelvin_engine::ax::toon::to_string(&json!({ "recovery": recovery, "next": next })))
    }

    fn draft(&self, engine: &Engine) -> Result<(DraftState, BTreeMap<PathBuf, Vec<u8>>), String> {
        match self.offer.as_ref().ok_or("do: there is nothing to recover")? {
            Offer::History(offer, disk) => history(engine).0.draft_files(offer, disk),
            Offer::Files(stale) => history(engine).0.autosave_file_draft(stale),
        }
    }

    pub(crate) fn keep(&mut self, engine: &Engine, closing: bool) {
        if engine.poisoned().is_some() || self.held.is_some() {
            return;
        }
        if !engine.modified().iter().any(|doc| matches!(doc, DocId::Screen(_) | DocId::Board)) {
            self.route_candidate = false;
            return;
        }
        let job = engine.run_job();
        if job.stopped_because().is_some() && !job.discarded() && job.draft_note().is_some() {
            self.route_candidate = true;
        }
        let busy = self.writing.as_ref().is_some_and(|writing| !writing.is_finished());
        let soon = self.started.is_some_and(|started| started.elapsed() < SPACING);
        if self.copied != Some(engine.revision()) && (closing || !(busy || soon)) {
            self.wait();
            let mut snapshot = autosave_snapshot(engine);
            snapshot.route_candidate = self.route_candidate;
            if !snapshot.files.is_empty() {
                let (config, files_at_open) = (HistoryConfig::for_agent(&engine.design().dir), self.files_at_open.clone());
                let baseline = (!std::mem::replace(&mut self.marked, true)).then(Vec::new);
                self.copied = Some(engine.revision());
                self.started = Some(Instant::now());
                self.writing = Some(std::thread::spawn(move || autosave_write(snapshot, &config, baseline, &files_at_open)));
            }
        }
        if closing {
            self.wait();
        }
    }

    pub(crate) fn leave(&mut self, engine: &Engine) {
        if self.copied.is_some() {
            self.settle(engine);
        }
    }

    pub(crate) fn keep_current(&mut self, engine: &Engine) -> bool {
        let had_offer = self.offer.take().is_some();
        if had_offer {
            self.settle(engine);
        }
        had_offer
    }

    fn settle(&mut self, engine: &Engine) {
        self.wait();
        let (history, config) = history(engine);
        HistoryManager::new(history.clone()).remove_autosave_files_of(&documents(engine));
        if config.enabled && !history.mark_the_files_on_disk_as_saved(AUTOSAVE_BASELINE) {
            eprintln!("kelvin: the local history did not record the saved files");
        }
        self.copied = None;
    }

    pub(crate) fn before_write(&mut self) -> Result<(), String> {
        if self.offer.is_some() {
            return Err("An earlier session left a draft. Inspect it with do {recover: 'load'} before editing, or use preview: true to inspect the saved files without writing.".into());
        }
        self.wait();
        Ok(())
    }

    fn wait(&mut self) {
        if let Some(writing) = self.writing.take()
            && !writing.join().unwrap_or(false)
        {
            eprintln!("kelvin: the recovery copy was not written");
            self.copied = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use kelvin_engine::vcs::sha256::hash256_hex_string;
    use kelvin_engine::vcs::{HistoryConfig, local_history_dir};
    use serde_json::{Value, json};

    use super::converse;
    use crate::session::Session;

    fn project(name: &str) -> PathBuf {
        let dir = crate::replay::scratch(name);
        crate::replay::empty_board(&dir);
        dir
    }

    fn call(session: &mut Session, name: &str, arguments: Value) -> String {
        let tools = crate::surface::tools();
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        (tool.call)(session, name, arguments).map_or_else(|error| error, |reply| reply.text)
    }

    fn title(session: &mut Session, path: &Path, title: &str, save: bool) -> String {
        let code = format!("kelvin.apply('board.set_page_settings', {{title: '{title}'}}); return 1;");
        call(session, "do", json!({ "path": path.join("t.kicad_pro"), "code": code, "verify": "none", "save": save }))
    }

    fn input_closes(mut session: Session) {
        converse(&mut session, &crate::surface::tools(), "", std::io::empty(), std::io::sink()).unwrap();
    }

    fn board(path: &Path) -> String {
        std::fs::read_to_string(path.join("t.kicad_pcb")).unwrap()
    }

    #[test]
    fn switching_projects_in_each_surface_requires_explicit_discard_of_an_edit() {
        for (name, tools) in [("legacy", crate::surface::legacy_tools()), ("full", crate::session::tools()), ("default", crate::surface::tools())] {
            let dir = project(&format!("switch-{name}"));
            let target = dir.join("other.kicad_pro");
            std::fs::write(&target, "{}").unwrap();
            std::fs::copy(dir.join("t.kicad_pcb"), dir.join("other.kicad_pcb")).unwrap();
            let initial = board(&dir);
            let mut session = Session::new(None);
            title(&mut session, &dir, "pending", false);
            let open = tools.iter().find(|tool| tool.name == "open").unwrap();
            for args in [json!({"path":target}), json!({"path":target,"discard":false}), json!({"path":target,"discard":"true"})] {
                assert!((open.call)(&mut session, "open", args).is_err(), "{name} dropped the edit");
                let held = call(&mut session, "do", json!({"code":"return kelvin.query('setup',{page:'title_block'}).title"}));
                assert!(held.lines().any(|line| line == "result: pending" || line == "result: \"pending\""), "{name}: {held}");
            }
            (open.call)(&mut session, "open", json!({"path":target,"discard":true})).unwrap();
            assert_eq!(session.opened.as_ref(), Some(&target));
            assert_eq!(board(&dir), initial);
            drop(session);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    fn reopened(path: &Path) -> (Session, String) {
        let mut session = Session::new(None);
        let reply = call(&mut session, "open", json!({ "path": path.join("t.kicad_pro") }));
        (session, reply)
    }

    #[test]
    fn a_session_that_ends_with_unsaved_work_leaves_a_recovery_copy_and_the_next_open_offers_it() {
        let dir = project("recovery-unsaved");
        let before = board(&dir);
        let mut session = Session::new(None);
        title(&mut session, &dir, "first", false);
        title(&mut session, &dir, "second", false);
        input_closes(session);
        let (mut next, reply) = reopened(&dir);
        assert!(reply.contains("recovery:") && reply.contains("files[1]: t.kicad_pcb") && reply.contains("do {recover: true}"), "{reply}");
        assert_eq!(board(&dir), before, "an offer writes nothing");
        let restored = call(&mut next, "do", json!({ "recover": true }));
        assert!(restored.contains("recovered") && restored.contains("t.kicad_pcb"), "{restored}");
        assert!(board(&dir).contains("(title \"second\")"), "{}", board(&dir));
        drop(next);
        let (_, after) = reopened(&dir);
        assert!(!after.contains("recovery"), "{after}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_edit_before_recovery_cannot_replace_the_waiting_draft() {
        let dir = project("recovery-interleaved");
        let before = board(&dir);
        let mut first = Session::new(None);
        title(&mut first, &dir, "unsaved", false);
        input_closes(first);
        let (mut next, _) = reopened(&dir);
        let refused = title(&mut next, &dir, "other", true);
        assert!(refused.contains("recover: 'load'") && !next.has_unsaved(), "{refused}");
        assert_eq!(board(&dir), before);
        input_closes(next);
        let (mut third, _) = reopened(&dir);
        let restored = call(&mut third, "do", json!({ "recover": true }));
        assert!(board(&dir).contains("(title \"unsaved\")"), "{restored}");
        drop(third);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_session_that_saved_offers_nothing() {
        let dir = project("recovery-saved");
        let mut session = Session::new(None);
        title(&mut session, &dir, "first", false);
        let saved = title(&mut session, &dir, "second", true);
        assert!(session.recovery.writing.is_none(), "the previous draft must finish before save returns");
        assert!(board(&dir).contains("(title \"second\")"), "{saved}");
        input_closes(session);
        let (_, reply) = reopened(&dir);
        assert!(!reply.contains("recovery"), "{reply}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_discarding_open_drops_the_offer() {
        let dir = project("recovery-discard");
        let mut session = Session::new(None);
        title(&mut session, &dir, "first", false);
        input_closes(session);
        let mut next = Session::new(None);
        let dropped = call(&mut next, "open", json!({ "path": dir.join("t.kicad_pro"), "discard": true }));
        assert!(!dropped.contains("recovery"), "{dropped}");
        drop(next);
        let (_, reply) = reopened(&dir);
        assert!(!reply.contains("recovery") && !board(&dir).contains("first"), "{reply}");

        let (left, other) = (project("recovery-left"), project("recovery-other"));
        let mut moved = Session::new(None);
        moved.access = kelvin_ax::access::Access::new(kelvin_ax::access::Level::All);
        title(&mut moved, &left, "first", false);
        call(&mut moved, "open", json!({ "path": other.join("t.kicad_pro"), "discard": true }));
        input_closes(moved);
        let (_, reply) = reopened(&left);
        assert!(!reply.contains("recovery"), "changes dropped by opening another design are not offered: {reply}");
        for dir in [dir, left, other] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn recover_load_reads_the_draft_and_writes_nothing_until_asked() {
        let dir = project("recovery-load");
        let before = board(&dir);
        let mut session = Session::new(None);
        title(&mut session, &dir, "draft", false);
        input_closes(session);
        let (mut next, _) = reopened(&dir);
        let loaded = call(&mut next, "do", json!({ "recover": "load" }));
        assert!(loaded.contains("written: false") && next.has_unsaved(), "{loaded}");
        assert_eq!(board(&dir), before, "a load writes nothing");
        input_closes(next);
        let (mut last, reply) = reopened(&dir);
        assert!(reply.contains("recovery:"), "a draft that was only read is offered again: {reply}");
        call(&mut last, "do", json!({ "recover": "load" }));
        let saved = call(&mut last, "do", json!({ "save": true, "verify": "none" }));
        assert!(board(&dir).contains("(title \"draft\")"), "{saved}");
        drop(last);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn refused_and_untouched(dir: &Path, files: &[&str], why: &str) {
        let read = || files.iter().map(|file| std::fs::read(dir.join(file)).unwrap()).collect::<Vec<_>>();
        let disk = read();
        let (mut session, _) = reopened(dir);
        let refused = call(&mut session, "do", json!({ "recover": true }));
        assert!(refused.contains(why) && !session.has_unsaved(), "{refused}");
        assert_eq!(read(), disk, "{refused}");
    }

    #[test]
    fn a_draft_of_a_file_written_since_is_never_saved_over_it_and_stays_that_way() {
        let dir = crate::replay::scratch("recovery-stale");
        let mut session = Session::new(None);
        call(&mut session, "do", json!({ "path": dir.join("t.kicad_pro"), "create": true }));
        let code = "kelvin.apply('board.set_page_settings', {title: 'draft'}); kelvin.apply('schematic.set_page_settings', {title: 'draft'}); return 1;";
        call(&mut session, "do", json!({ "code": code, "verify": "none" }));
        input_closes(session);
        let theirs = format!("{}\n", board(&dir));
        std::fs::write(dir.join("t.kicad_pcb"), &theirs).unwrap();
        let files = ["t.kicad_pcb", "t.kicad_sch"];
        refused_and_untouched(&dir, &files, "changed on disk");

        let schematic = std::fs::read(dir.join("t.kicad_sch")).unwrap();
        let (mut next, offered) = reopened(&dir);
        assert!(offered.contains("changed_since"), "{offered}");
        let loaded = call(&mut next, "do", json!({ "recover": "load" }));
        assert!(loaded.contains("changed_since") && next.has_unsaved(), "{loaded}");
        let held = call(&mut next, "do", json!({ "save": true, "verify": "none" }));
        assert!(held.contains("inspection only"), "{held}");
        input_closes(next);
        assert_eq!((board(&dir), std::fs::read(dir.join("t.kicad_sch")).unwrap()), (theirs, schematic));
        refused_and_untouched(&dir, &files, "changed on disk");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_the_draft_did_not_change_keeps_what_was_written_to_it_since() {
        let dir = crate::replay::scratch("recovery-other-file");
        let mut session = Session::new(None);
        call(&mut session, "do", json!({ "path": dir.join("t.kicad_pro"), "create": true }));
        title(&mut session, &dir, "draft", false);
        input_closes(session);
        let schematic = dir.join("t.kicad_sch");
        let theirs = format!("{}\n", std::fs::read_to_string(&schematic).unwrap());
        std::fs::write(&schematic, &theirs).unwrap();
        let (mut next, _) = reopened(&dir);
        let saved = call(&mut next, "do", json!({ "recover": true }));
        assert!(board(&dir).contains("(title \"draft\")"), "{saved}");
        assert_eq!(std::fs::read_to_string(&schematic).unwrap(), theirs, "{saved}");
        drop(next);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_written_by_another_program_during_the_session_is_not_taken_as_the_start_of_its_draft() {
        let dir = project("recovery-during");
        let mut session = Session::new(None);
        title(&mut session, &dir, "first", false);
        std::fs::write(dir.join("t.kicad_pcb"), format!("{}\n", board(&dir))).unwrap();
        title(&mut session, &dir, "second", false);
        input_closes(session);
        refused_and_untouched(&dir, &["t.kicad_pcb"], "changed on disk");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unfinished_route_is_saved_only_when_asked_also_after_an_edit_of_it() {
        let dir = project("recovery-route");
        let mut session = Session::new(None);
        title(&mut session, &dir, "routed", false);
        input_closes(session);
        let history = local_history_dir(&HistoryConfig::load(), &dir);
        let manifest = json!({ "board": "t.kicad_pcb", "sha256": hash256_hex_string(&std::fs::read(history.join("t.kicad_pcb")).unwrap()) });
        std::fs::write(history.join("route-draft.json"), manifest.to_string()).unwrap();
        refused_and_untouched(&dir, &["t.kicad_pcb"], "unfinished route");

        let (mut next, offered) = reopened(&dir);
        assert!(offered.contains("route_candidate: true"), "{offered}");
        call(&mut next, "do", json!({ "recover": "load" }));
        title(&mut next, &dir, "edited", false);
        input_closes(next);
        refused_and_untouched(&dir, &["t.kicad_pcb"], "unfinished route");

        let (mut last, _) = reopened(&dir);
        call(&mut last, "do", json!({ "recover": "load" }));
        let saved = call(&mut last, "do", json!({ "save": true, "verify": "none" }));
        assert!(board(&dir).contains("(title \"edited\")"), "{saved}");
        drop(last);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
