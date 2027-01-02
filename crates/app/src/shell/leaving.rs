use std::rc::Rc;

use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::update::Ready;
use rune::{AppHandle, Key, KeyEvent, Tx};

use super::keymap::Action;
use super::open::Opening;
use super::{State, View, bell, confirm, modal_open, palette, plot};
use crate::project_manager::jobset;
use crate::shell::feedback::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) project: u64,
    pub(crate) jobset: u64,
}

#[derive(Default)]
pub struct Leaving {
    quit: Option<Rc<dyn Fn()>>,
    after_exports: bool,
    after_command: bool,
    restart: Option<Ready>,
    relaunch: Option<Ready>,
}

impl Leaving {
    pub(super) fn hand_to(&mut self, next: &mut Leaving) {
        next.quit = self.quit.take();
        next.restart = self.restart.take();
    }
}

pub fn connect(handle: &AppHandle<State>) {
    let quit = handle.clone();
    handle.update_if(move |s, _| {
        s.leaving.quit = Some(Rc::new(move || quit.quit()));
        false
    });
}

fn a_dialog_is_open(s: &State) -> bool {
    let a_window_of_its_own_in_kicad = s.simulator.as_ref().is_some_and(|simulator| simulator.expanded) || s.multiboard.is_some() || s.assign.is_some() || s.footprint_viewer.is_some() || s.components.is_some() || s.symbol_viewer.is_some() || s.image_converter.is_some();
    s.confirm.is_open() || (modal_open(s) && !a_window_of_its_own_in_kicad)
}

fn a_command_is_not_done(s: &State) -> bool {
    super::holds(s) || super::holds_input(s)
}

impl State {
    fn commit_footprint_text_to_leave(&mut self) -> bool {
        if self.commit_footprint_text() {
            return true;
        }
        if self.ui.view != View::Footprint && self.footprint_editor.draft.as_ref().is_some_and(|draft| draft.refused()) {
            self.show_footprint_editor();
            self.show_refused_footprint_text();
        }
        false
    }

    fn commit_symbol_text_to_leave(&mut self) -> bool {
        if self.commit_symbol_field() {
            return true;
        }
        if self.ui.view != View::Symbol {
            self.show_symbol_editor();
            self.commit_symbol_field();
        }
        false
    }
}

pub fn holds(s: &State) -> bool {
    s.tour_holds() || s.order.sending() || a_command_is_not_done(s) || !s.palette.exports.is_empty() || s.saving.is_some() || a_dialog_is_open(s) || s.footprint_editor.draft.is_some() || s.symbol_editor.edit.is_some() || s.title_draft.is_some() || s.fields_table_view_changed() || s.unsaved_work() || s.waits_for_the_backup() || super::workspace::holds(s)
}

pub fn asked(s: &mut State, _: &mut Tx) {
    s.leaving.restart = None;
    ask(s);
}

pub(super) fn close_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.confirm.is_open() || !matches!(ev.key, Key::Command(_)) || !s.keymap.actions(ev, tx, s.area()).contains(&Action::CloseProject) {
        return false;
    }
    if s.first_run.is_some() {
        return !matches!(s.opening, Opening::Empty);
    }
    if tx.key_repeat() {
        return true;
    }
    tx.instant();
    if s.ui.palette_open {
        palette::dismiss(s);
    } else if s.vcs.compare.is_some() && !modal_open(s) {
        s.compare_done();
    } else if s.calculator.as_ref().is_some_and(|calculator| !calculator.standalone) {
        s.calculator = None;
    } else {
        s.finish_edit();
        s.finish_board_rebuild();
        s.run_deferred(Action::CloseProject);
    }
    true
}

pub fn cancel(s: &mut State) {
    s.leaving.restart = None;
    super::workspace::forget_quit(s);
}

pub fn restart(s: &mut State) {
    s.leaving.restart = s.updates.ready.clone();
    ask(s);
}

pub fn after_the_exports(s: &mut State) {
    if std::mem::take(&mut s.leaving.after_exports) {
        ask(s);
    }
}

pub fn after_the_command(s: &mut State) -> bool {
    if !s.leaving.after_command || a_command_is_not_done(s) {
        return false;
    }
    s.leaving.after_command = false;
    ask(s);
    true
}

fn close_settings_dialogs(s: &mut State) -> Option<(&'static str, String)> {
    if s.pcm.as_ref().is_some_and(|pcm| pcm.progress.as_ref().is_some_and(|progress| !progress.finished)) {
        return Some(("Kelvin quits when the install is done", "The Plugin and Content Manager is still installing.".into()));
    }
    if s.simulator.as_ref().is_some_and(|simulator| simulator.expanded && simulator.running.is_some()) {
        return Some(("Kelvin quits when the simulation is done", "The simulator is still running.".into()));
    }
    if let Some(unanswered) = ask_about_dialog_edits(s) {
        return Some(("Answer the question, then quit again", unanswered.into()));
    }
    s.setup = None;
    s.manager.prompt = None;
    if !s.leave_fields_table() { return Some(("Correct the cell, then quit again", "A cell of the bill of materials has a value that Kelvin cannot write.".into())); }
    if s.pin_table.is_some() { s.close_pin_table(); }
    if s.symbol_checker.is_some() { s.close_symbol_checker(); }
    if s.lib_properties.is_some() { s.close_lib_properties(); }
    if s.pad_table.is_some() { s.close_pad_table(); }
    if s.fp_fields.is_some() { s.close_fp_fields(); }
    if s.lib_links.is_some() { s.close_lib_links(); }
    if s.lib_fields.is_some() { s.close_lib_fields(); }
    if s.simulator.as_ref().is_some_and(|simulator| simulator.expanded) { s.close_simulator(); }
    if s.board_statistics.is_some() { s.close_board_statistics(); }
    if s.embedded_files.is_some() { s.close_embedded_files(); }
    if s.database_settings.is_some() { s.close_database_settings(); }
    if s.syntax_help.is_some() { s.close_syntax_help(); }
    if s.image_converter.is_some() { s.close_image_converter(); }
    if s.remote_symbols.is_some() { s.close_remote_symbols(); }
    if s.check_job.is_some() { s.check_job_close(); }
    if s.render_job.is_some() { s.render_job_close(); }
    if s.job_settings.is_some() { s.job_settings_close(); }
    if s.destination_dialog.is_some() { s.destination_close(); }
    if s.preferences.is_some() { s.close_preferences(); }
    if s.library_tables.is_some() { s.close_library_tables(); }
    if s.configure_paths.is_some() { s.close_configure_paths(); }
    s.edit_advanced_config = None;
    if s.bom_dialog.is_some() { s.close_bom_dialog(); }
    if s.sim_model_dialog.is_some() { s.close_sim_model_dialog(); }
    if s.footprint_viewer.is_some() { s.fpv_close(); }
    s.components = None;
    if s.symbol_viewer.is_some() { s.sv_close(); }
    if s.viewer3d.export_dialog.is_some() { s.close_export_dialog(); }
    if s.viewer3d.models_panel.is_some() { s.close_footprint_models(); }
    None
}

fn ask_about_dialog_edits(s: &mut State) -> Option<&'static str> {
    if s.rule_editor.is_some() {
        s.close_rule_editor();
        if s.rule_editor.is_some() { s.close_rule_editor(); }
        if s.rule_editor.is_some() { return Some("The rule editor has unsaved changes."); }
    }
    if s.pcm.is_some() {
        s.close_pcm();
        if s.pcm.is_some() { return Some("The Plugin and Content Manager has changes that are not applied."); }
    }
    if s.multiboard.is_some() {
        s.close_multi_board();
        if s.multiboard.is_some() { return Some("The multi-board system has unsaved changes."); }
    }
    if s.assign.is_some() {
        s.fp_close();
        if s.assign.is_some() { return Some("Footprint assignment has changes that are not saved."); }
    }
    None
}

fn ask(s: &mut State) {
    if s.order.sending() {
        s.say(Kind::Refusal { near: None }, "Still sending to PCBWay", "Wait for the upload to finish, then quit again.");
        return;
    }
    s.tour_give_up();
    if a_command_is_not_done(s) {
        s.leaving.after_command = true;
        return;
    }
    if s.confirm.is_open() {
        return;
    }
    if !(s.commit_footprint_text_to_leave() && s.commit_symbol_text_to_leave() && s.commit_title_text_to_leave()) {
        bell::ring();
        return;
    }
    if a_command_is_not_done(s) {
        s.leaving.after_command = true;
        return;
    }
    if let Some((title, detail)) = close_settings_dialogs(s) {
        bell::ring();
        s.say(Kind::Refusal { near: None }, title, detail);
        return;
    }
    if let Some(running) = s.palette.exports.first() {
        let (title, detail) = ("Kelvin quits when the export is done", format!("{} is still writing {}.", running.title, running.target.display()));
        s.leaving.after_exports = true;
        s.say(Kind::Refusal { near: None }, title, detail);
        return;
    }
    s.manager.shown = false;
    super::dock::properties::reveal_refused(s);
    super::workspace::ask_before_quit(s, |s| {
        s.leaving.relaunch = s.leaving.restart.take();
        if let Some(quit) = &s.leaving.quit {
            quit();
        }
    });
}

pub(crate) fn leave_without_asking(s: &mut State) {
    let resolved = Resolved { project: s.project_stamp(), jobset: s.jobset_stamp() };
    super::workspace::resolve(s, resolved);
    if let Some(quit) = s.leaving.quit.clone() {
        quit();
    }
}

pub fn left(s: &mut State, _: &mut Tx) {
    s.tour_give_up();
    super::bots::keep(s);
    let accepted = s.leaving.relaunch.take();
    let update = crate::update_notice::plan(s, accepted);
    let resolved = super::workspace::resolved_by_the_user(s);
    let parked_work_is_unresolved = super::workspace::unresolved(s);
    super::frame::save_current(s);
    s.shutdown_plugin_processes();
    if s.away.is_some() {
        s.waker = None;
        s.take_engine_back();
        s.finish_edit();
    }
    super::palette::form_export::finish(s);
    s.finish_saving();
    let keep = s.unsaved_work() && !s.answered(resolved);
    super::workspace::split_memory::save_views(s);
    s.write_view_settings();
    s.close_autosave(keep);
    crate::project_manager::release(s, keep);
    super::workspace::left(s);
    if let Some(token) = &s.agents.token {
        token.remove();
    }
    crate::update_notice::finish(update.filter(|_| !keep && !parked_work_is_unresolved));
}

fn library_unsaved(engine: &Engine) -> bool {
    engine.modified().iter().any(|&doc| match doc {
        DocId::SymbolLib(_) => !engine.design().file(doc).as_os_str().is_empty(),
        DocId::Footprint(_) => engine.design().library_footprint(doc).board_origin.is_none(),
        _ => false,
    })
}

impl State {
    fn project_stamp(&self) -> u64 {
        if let Some(p) = &self.product { return p.generation; }
        let revision = self.engine.as_ref().map_or(0, |engine| engine.revision());
        revision.wrapping_mul(2) | u64::from(self.symbol_editor.edited)
    }

    fn jobset_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.unsaved_jobset().map_or(0, |editor| {
            let mut hasher = std::hash::DefaultHasher::new();
            editor.jobset.to_text().hash(&mut hasher);
            hasher.finish() | 1
        })
    }

    #[cfg(test)]
    pub(crate) fn work_stamp(&self) -> Resolved {
        Resolved { project: self.project_stamp(), jobset: self.jobset_stamp() }
    }

    pub(crate) fn answered(&self, resolved: Option<Resolved>) -> bool {
        resolved.is_some_and(|answer| (!self.unsaved_project() || answer.project == self.project_stamp()) && (self.unsaved_jobset().is_none() || answer.jobset == self.jobset_stamp()))
    }

    pub(crate) fn unsaved_work(&self) -> bool {
        self.unsaved_project() || self.unsaved_jobset().is_some() || self.title_text_waits()
    }

    pub(super) fn unsaved_jobset(&self) -> Option<&jobset::Editor> {
        self.manager.editor.as_deref().filter(|editor| editor.dirty())
    }

    pub(super) fn unsaved_project(&self) -> bool {
        if let Some(p) = &self.product { return p.dirty(); }
        self.engine.as_ref().is_some_and(|engine| plot::unsaved(engine) || library_unsaved(engine) || engine.settings_modified()) || (self.symbol_editor.schematic_symbol.is_some() && self.symbol_editor.edited)
    }

    pub(crate) fn before_leaving_the_project(&mut self, then: impl FnOnce(&mut State) + 'static) {
        self.before_dropping_the_project("closing", |s| s.save_now() && !s.unsaved_project(), then);
    }

    pub(crate) fn before_dropping_the_project(&mut self, doing: &'static str, save: impl FnOnce(&mut State) -> bool + 'static, then: impl FnOnce(&mut State) + 'static) {
        self.ask_to_save(doing, save, move |s, _| {
            s.manager.editor = None;
            s.forget_work_beside_the_frame();
            super::workspace::split_memory::save_views(s);
            s.write_view_settings();
            s.close_autosave(false);
            then(s);
        });
    }

    pub(crate) fn before_quitting_the_tab(&mut self, then: impl FnOnce(&mut State, Resolved) + 'static) {
        self.ask_to_save("closing", |s| s.save_now() && !s.unsaved_project(), then);
    }

    fn ask_to_save(&mut self, doing: &'static str, save: impl FnOnce(&mut State) -> bool + 'static, leave: impl FnOnce(&mut State, Resolved) + 'static) {
        super::dock::properties::reveal_refused(self);
        if self.waits_for_the_backup() {
            self.after_the_backup("Backup running", "Kelvin goes on as soon as its backup of the project as it was is ready.", move |s| s.ask_to_save(doing, save, leave));
            return;
        }
        self.finish_saving();
        if !(self.commit_footprint_text_to_leave() && self.commit_symbol_text_to_leave() && self.commit_title_text_to_leave()) {
            return;
        }
        if super::holds(self) {
            return self.once_back(move |s| s.ask_to_save(doing, save, leave));
        }
        if self.symbol_editor.schematic_symbol.is_some() && self.symbol_editor.edited {
            return self.can_close_symbol_from_schematic(move |s| s.ask_to_save(doing, save, leave));
        }
        let leave = move |s: &mut State, project: u64| {
            let Some(editor) = s.unsaved_jobset() else { return leave(s, Resolved { project, jobset: 0 }) };
            let name = editor.path.file_name().unwrap_or_default().to_string_lossy();
            let message = format!("Save changes to \"{name}\" before {doing}?");
            let shown = s.jobset_stamp();
            confirm::handle_unsaved_changes(s, &message, jobset::save, move |s| leave(s, Resolved { project, jobset: shown }));
        };
        let shown = self.project_stamp();
        if !self.unsaved_project() {
            return leave(self, shown);
        }
        if let Some(engine) = &self.engine {
            let conflicts = engine.save_conflicts();
            if !conflicts.is_empty() {
                super::workspace::shared::external(self, &conflicts);
                let files = conflicts.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy()).collect::<Vec<_>>().join(", ");
                let message = format!("The saved version of {files} changed. Discard all unsaved project edits in this tab before {doing}? The files on disk will stay unchanged.");
                let dialog = confirm::Dialog::new("Files changed on disk", &message, move |s, answer| {
                    if answer.reply == confirm::Reply::No {
                        leave(s, shown);
                    } else {
                        super::leaving::cancel(s);
                    }
                })
                .icon(confirm::Icon::Warning)
                .buttons(&[(confirm::Reply::No, "Discard local edits"), (confirm::Reply::Cancel, "Cancel")], Some(confirm::Reply::Cancel))
                .destructive(confirm::Reply::No);
                return confirm::show(self, dialog);
            }
        }
        let name = self.engine.as_ref().and_then(|engine| engine.project.as_ref()?.path.file_name()).map_or_else(|| self.doc.project.clone(), |name| name.to_string_lossy().into_owned());
        confirm::handle_unsaved_changes(self, &format!("Save changes to \"{name}\" before {doing}?"), save, move |s| leave(s, shown));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::shell::engine_away::{Preview, Returned};
    use crate::shell::palette::form_export;
    use crate::shell::plot_board_tests::board_copy;

    fn counted(s: &mut State) -> Rc<Cell<u32>> {
        let quits = Rc::new(Cell::new(0));
        let counted = quits.clone();
        s.leaving.quit = Some(Rc::new(move || counted.set(counted.get() + 1)));
        quits
    }

    #[test]
    fn a_quit_during_an_export_waits_until_the_export_is_done() {
        let mut s = State::blank();
        let quits = counted(&mut s);
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let task = Box::new(move || {
            let _ = wait.recv();
            Ok(Default::default())
        });
        form_export::beside(&mut s, "Export VRML", "board.wrl".into(), false, Vec::new(), task, false, None);
        assert!(holds(&s), "a running export holds the quit");
        asked(&mut s, &mut Tx::default());
        form_export::poll(&mut s);
        assert_eq!(quits.get(), 0);
        assert!(s.ui.toasts.iter().any(|toast| toast.title == "Kelvin quits when the export is done" && toast.detail == "Export VRML is still writing board.wrl."));
        release.send(()).unwrap();
        let started = std::time::Instant::now();
        while !s.palette.exports.is_empty() {
            form_export::poll(&mut s);
            assert!(started.elapsed().as_secs() < 30, "the export did not end");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(quits.get(), 1, "Kelvin quits by itself after the export");
    }

    #[test]
    fn a_window_that_closes_without_asking_waits_for_the_files_of_a_running_export() {
        let mut s = State::blank();
        let file = crate::test_ref::scratch("leaving-export").join("export");
        let _ = std::fs::remove_file(&file);
        let target = file.clone();
        let task = Box::new(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            std::fs::write(&target, "whole").map_err(|error| error.to_string())?;
            Ok(Default::default())
        });
        form_export::beside(&mut s, "Export VRML", file.clone(), false, Vec::new(), task, false, None);
        left(&mut s, &mut Tx::default());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "whole");
        assert!(s.palette.exports.is_empty());
        let _ = std::fs::remove_file(file);
    }

    fn held_command(s: &mut State) -> std::sync::mpsc::Sender<()> {
        let (release, wait) = std::sync::mpsc::channel::<()>();
        s.send_away(Preview::None, None, move |_| {
            let _ = wait.recv();
            Returned::Scrubbed(None)
        });
        release
    }

    fn retitle(s: &mut State) {
        let call = kelvin_engine::core::Call { command: "schematic.set_page_settings".into(), args: serde_json::json!({ "title": "not saved" }) };
        s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    }

    #[test]
    fn a_window_close_during_a_command_waits_for_the_engine_and_then_asks_about_unsaved_edits() {
        for edited in [true, false] {
            let (directory, mut s) = board_copy(if edited { "rv-close-edited" } else { "rv-close-clean" });
            if edited {
                retitle(&mut s);
            }
            let quits = counted(&mut s);
            let release = held_command(&mut s);
            assert!(holds(&s), "a running command holds the window, edited: {edited}");
            asked(&mut s, &mut Tx::default());
            assert!(!s.confirm.is_open() && quits.get() == 0, "nothing is decided while the engine is away");
            release.send(()).unwrap();
            let started = std::time::Instant::now();
            let mut quiet = 0;
            while quiet < 5 {
                crate::shell::poll(&mut s, started.elapsed().as_secs_f64(), &mut Tx::default());
                quiet = if s.away.is_none() { quiet + 1 } else { 0 };
                assert!(started.elapsed().as_secs() < 30, "the command did not end");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!((s.confirm.is_open(), quits.get()), if edited { (true, 0) } else { (false, 1) }, "edited: {edited}");
            let _ = std::fs::remove_dir_all(directory);
        }
    }

    #[test]
    fn a_window_that_closes_without_asking_takes_the_engine_back_from_a_running_command() {
        let (directory, mut s) = board_copy("rv-close-forced");
        retitle(&mut s);
        let release = held_command(&mut s);
        let ends = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let _ = release.send(());
        });
        left(&mut s, &mut Tx::default());
        assert!(s.engine.is_some() && s.away.is_none() && s.unsaved_work(), "the edits are there for the auto-save copy");
        ends.join().unwrap();
        let _ = std::fs::remove_dir_all(directory);
    }


    #[test]
    fn quitting_with_a_dialog_open_closes_it_and_asks_about_the_work() {
        let mut s = State::blank();
        let quits = counted(&mut s);
        s.open_preferences();
        asked(&mut s, &mut Tx::default());
        assert!(s.preferences.is_none(), "the dialog closes as cancelled");
        assert_eq!(quits.get(), 1, "a clean project quits");
        let (directory, mut s) = board_copy("rv-quit-dialog");
        retitle(&mut s);
        let quits = counted(&mut s);
        s.open_preferences();
        asked(&mut s, &mut Tx::default());
        assert!(s.preferences.is_none(), "the dialog closes as cancelled");
        assert!(s.confirm.is_open(), "the unsaved-work question follows");
        assert_eq!(quits.get(), 0, "the question decides");
        let _ = std::fs::remove_dir_all(directory);
        let (directory, mut s) = board_copy("rv-quit-parked-title");
        s.set_view(View::Board);
        s.begin_title_text(crate::shell::inspector::document::TitleText::Title, &mut Tx::default());
        s.title_draft.as_mut().unwrap().text = rune::TextEdit::new("Parked");
        crate::shell::workspace::park_and_add(&mut s);
        let quits = counted(&mut s);
        asked(&mut s, &mut Tx::default());
        assert!(s.workspace.active() == 0 && s.confirm.is_open() && quits.get() == 0, "text typed in a parked project holds the quit");
        assert_eq!(s.engine.as_ref().unwrap().design().pcb().title_block.title, "Parked", "and is written before the question");
        let _ = std::fs::remove_dir_all(directory);
    }

    fn dirty_tabs(tag: &str) -> State {
        let mut s = State::blank();
        s.ui.window_size = [1440.0, 900.0];
        for (index, file) in ["ecc83/ecc83-pp.kicad_pro"; 3].into_iter().enumerate() {
            if index > 0 {
                crate::shell::workspace::park_and_add(&mut s);
            }
            let project = crate::test_ref::demo_for(&format!("{tag}-{index}"), file);
            s.install(crate::shell::open::open(std::path::Path::new(project), s.look(), None).unwrap());
            delete_first_footprint(&mut s);
        }
        s
    }

    fn delete_first_footprint(s: &mut State) {
        let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
        s.run_command("item.delete", serde_json::json!({ "ids": [id.to_string()] }));
    }

    #[test]
    fn closing_the_window_during_the_tour_ends_it_first_and_asks_about_every_dirty_tab_before_and_after_practice_edits() {
        use crate::shell::confirm::{Reply, answer};
        for (practiced, reply) in [("routing", Reply::Cancel), ("committed", Reply::Yes)] {
            let mut s = dirty_tabs(&format!("quit-tour-{practiced}"));
            let quits = counted(&mut s);
            let origin = s.doc.project.clone();
            s.begin_tour().expect("the practice board opens");
            s.set_view(crate::shell::View::Board);
            s.run_drc();
            s.wait_for_check();
            match practiced {
                "routing" => {
                    let pad = s.tour_reference_pads()[0];
                    crate::shell::tools::route_from_pad(&mut s, pad);
                    assert!(s.tools.active.is_some(), "a route is running on the practice board");
                }
                _ => {
                    s.tour_commit_repair();
                    assert!(s.unsaved_project(), "the practice board holds a committed repair");
                }
            }
            assert!(holds(&s), "the tour holds the close, practiced: {practiced}");
            asked(&mut s, &mut Tx::default());
            assert!(s.tour.is_none() && s.doc.project == origin, "the original project is back before any question, practiced: {practiced}");
            assert!(s.confirm.is_open() && quits.get() == 0, "the original project's unsaved work is asked about, practiced: {practiced}");
            let mut questions = 0;
            while s.confirm.is_open() && questions < 6 {
                questions += 1;
                answer(&mut s, reply);
                if reply == Reply::Cancel {
                    break;
                }
            }
            let quit = if reply == Reply::Cancel { 0 } else { 1 };
            assert_eq!((quits.get(), questions), (quit, if reply == Reply::Cancel { 1 } else { 3 }), "{reply:?}, practiced: {practiced}: one question for each of the three dirty tabs");
            assert!(reply != Reply::Cancel || (s.unsaved_work() && holds(&s)), "a cancelled quit keeps every tab as it was");
        }
    }

    #[test]
    fn an_open_from_the_operating_system_during_the_tour_changes_neither_the_practice_board_nor_the_original_tabs() {
        let mut s = dirty_tabs("os-open-tour");
        let other = crate::test_ref::demo_for("os-open-tour-other", "ecc83/ecc83-pp.kicad_pro");
        let other_file = std::path::PathBuf::from(other);
        let (origin, tabs) = (s.manager.project().map(std::path::Path::to_path_buf), s.workspace.count());
        s.begin_tour().expect("the practice board opens");
        let practice = (s.manager.project().map(std::path::Path::to_path_buf), s.doc.project.clone());
        crate::shell::os_open::open_from_os(&mut s, std::path::Path::new(other), &mut Tx::default());
        crate::project_manager::open(&mut s, std::path::Path::new("no-such-folder/no-such-project.kicad_pro"), false);
        assert!(s.manager.prompt.is_none(), "no question about a missing project opens over the practice");
        crate::project_manager::open_prepared(&mut s, other_file.clone(), false);
        crate::project_manager::open_in_place(&mut s, other_file.clone(), true);
        s.switch_project(Some(other_file));
        assert!(s.tour.is_some() && !s.confirm.is_open(), "the practice goes on and no question opens");
        assert_eq!((s.manager.project().map(std::path::Path::to_path_buf), s.doc.project.clone()), practice, "the practice board is still the open project");
        assert_eq!((s.manager.files.is_none(), s.workspace.count()), (true, tabs), "no file list or tab came from the refused open");
        s.leave_tour();
        assert_eq!((s.manager.project().map(std::path::Path::to_path_buf), s.workspace.count()), (origin, tabs), "the original project and its tabs are back");
        assert!(s.unsaved_work(), "the unsaved work of the original tabs is still there");
    }

    #[test]
    fn a_quit_that_does_not_ask_still_gives_the_original_project_back_for_its_recovery_copy() {
        let mut s = dirty_tabs("left-tour");
        let origin = s.doc.project.clone();
        s.begin_tour().expect("the practice board opens");
        left(&mut s, &mut Tx::default());
        assert!(s.tour.is_none() && s.doc.project == origin && s.unsaved_work());
    }

    #[test]
    fn a_window_that_is_left_twice_installs_once_and_one_that_is_forced_with_unsaved_work_installs_nothing() {
        let (directory, mut s) = board_copy("rv-left-twice");
        ready_update(&mut s);
        let quits = counted(&mut s);
        asked(&mut s, &mut Tx::default());
        assert_eq!(quits.get(), 1);
        left(&mut s, &mut Tx::default());
        left(&mut s, &mut Tx::default());
        assert_eq!(crate::update_notice::installed(), [("99.0.0".to_owned(), None)]);
        let _ = std::fs::remove_dir_all(directory);

        let (directory, mut s) = board_copy("rv-left-forced");
        retitle(&mut s);
        ready_update(&mut s);
        left(&mut s, &mut Tx::default());
        assert!(s.unsaved_work());
        assert_eq!(crate::update_notice::installed(), [("99.0.0".to_owned(), None)], "the forced shutdown installed nothing more");
        assert!(s.updates.ready.is_none(), "the update is spent");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_restart_installs_the_release_that_was_accepted_and_not_one_that_arrived_while_the_save_prompt_was_open() {
        let (directory, mut s) = board_copy("rv-accepted");
        retitle(&mut s);
        ready_update(&mut s);
        let quits = counted(&mut s);
        restart(&mut s);
        assert!(s.confirm.is_open());
        s.updates.ready = Some(crate::update_notice::ready_for_tests("99.1.0"));
        confirm::answer(&mut s, confirm::Reply::No);
        assert_eq!(quits.get(), 1);
        left(&mut s, &mut Tx::default());
        let installed = crate::update_notice::installed();
        assert_eq!(installed.iter().map(|(version, _)| version.as_str()).collect::<Vec<_>>(), ["99.0.0"], "the release that the user said yes to, and nothing else");
        assert_eq!(s.updates.ready.as_ref().map(|ready| ready.version.as_str()), Some("99.1.0"), "the newer download is not spent");
        let _ = std::fs::remove_dir_all(directory);
    }

    fn ready_update(s: &mut State) {
        s.updates.found = Some(kelvin_engine::update_check::Release { version: "99.0.0".to_owned(), page: "https://github.com/hridaya423/kelvin/releases/tag/v99.0.0".to_owned(), notes: Vec::new(), assets: Vec::new() });
        s.updates.ready = Some(crate::update_notice::ready_for_tests("99.0.0"));
    }

    #[test]
    fn restart_now_asks_about_unsaved_work_first_and_a_cancel_stops_the_restart_but_not_the_install_on_quit() {
        let (directory, mut s) = board_copy("rv-restart-cancel");
        retitle(&mut s);
        ready_update(&mut s);
        let quits = counted(&mut s);
        restart(&mut s);
        assert!(s.confirm.is_open(), "the usual save prompt comes first");
        assert_eq!((quits.get(), crate::update_notice::installed()), (0, Vec::new()), "nothing is installed while the question is open");
        confirm::answer(&mut s, confirm::Reply::Cancel);
        assert_eq!((quits.get(), crate::update_notice::installed()), (0, Vec::new()), "Cancel stops the restart");
        asked(&mut s, &mut Tx::default());
        confirm::answer(&mut s, confirm::Reply::No);
        assert_eq!(quits.get(), 1);
        left(&mut s, &mut Tx::default());
        assert_eq!(crate::update_notice::installed(), [("99.0.0".to_owned(), None)], "a later plain quit installs the update and does not start Kelvin again");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_confirmed_restart_installs_the_update_and_starts_the_new_version_with_the_open_project() {
        let (directory, mut s) = board_copy("rv-restart-confirmed");
        retitle(&mut s);
        ready_update(&mut s);
        let file = s.engine.as_ref().unwrap().project.as_ref().unwrap().path.clone();
        assert!(crate::project_manager::claim_at_launch(&mut s, &file));
        let project = vec![std::path::absolute(&file).unwrap().to_string_lossy().into_owned()];
        let quits = counted(&mut s);
        restart(&mut s);
        confirm::answer(&mut s, confirm::Reply::No);
        assert_eq!(quits.get(), 1, "leaving without saving is the user's answer");
        left(&mut s, &mut Tx::default());
        assert_eq!(crate::update_notice::installed(), [("99.0.0".to_owned(), Some(project))]);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_lingering_plugin_process_is_gone_after_the_window_is_left() {
        let (directory, mut s) = board_copy("window-plugin-left");
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.ui.common.api_enable_server = false;
        let folder = directory.join("window");
        std::fs::create_dir_all(&folder).unwrap();
        let (script_name, script) = if cfg!(windows) {
            ("runner.cmd", "@echo off\r\npowershell -NoProfile -Command \"$d='%~dp0'; [IO.File]::WriteAllText($d+'pid.txt', [string][Diagnostics.Process]::GetCurrentProcess().Id); [Console]::Error.WriteLine('KELVIN-PLUGIN-RETURNED'); Start-Sleep 3600\"\r\n")
        } else {
            ("runner.sh", "#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid.txt\"\necho KELVIN-PLUGIN-RETURNED >&2\nsleep 3600\n")
        };
        let script_path = folder.join(script_name);
        std::fs::write(&script_path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        s.ui.common.api_interpreter_path = script_path.to_string_lossy().into_owned();
        s.plugins.entries = vec![crate::shell::plugin_runner::Entry { index: 0, name: "Window plugin".to_owned(), category: String::new(), class_name: String::new(), description: String::new(), path: String::new(), show_toolbar_button: false }];
        s.run_plugin(0);
        let started = std::time::Instant::now();
        while s.plugin_runs() && started.elapsed() < std::time::Duration::from_secs(5) {
            s.take_plugin_run();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!s.plugin_runs(), "the run finishes at the marker");
        assert!(!s.plugins.lingering.is_empty(), "the process is lingering");
        let pid: u32 = std::fs::read_to_string(folder.join("pid.txt")).expect("the process wrote its pid").trim().parse().expect("the pid is a number");
        left(&mut s, &mut Tx::default());
        let alive = |pid: u32| -> bool {
            #[cfg(unix)]
            {
                std::process::Command::new("kill").args(["-0", &pid.to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|status| status.success())
            }
            #[cfg(windows)]
            {
                std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains(&pid.to_string()))
            }
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline && alive(pid) {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(!alive(pid), "the lingering process ended when the window was left");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
