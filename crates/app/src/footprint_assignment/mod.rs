// Port of KiCad 10.0.8 cvpcb/cvpcb_mainframe.cpp (the symbol, footprint and library lists, the filters, the status line,
// SaveFootprintAssociation) and cvpcb/tools/cvpcb_association_tool.cpp over the engine's footprint assignment model.

use crate::shell::feedback::Kind;

pub mod equ_paths;
pub mod scenes;
pub mod view;

use kelvin_engine::core::Call;
use kelvin_engine::core::sch_cvpcb::{auto_associate, filter_status, footprint_list_counting, footprint_list_timestamp, footprint_reader, read_components};
use kelvin_engine::library::LibraryKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use kelvin_engine::sch::cvpcb::associate::{Assignments, Association, FilterOptions};
use kelvin_engine::sch::cvpcb::footprints::FootprintList;
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use kelvin_render::library::footprint_preview_with_pin_functions;
use rune::TextEdit;
use rune_kit::Kit;
use serde_json::json;

pub use view::view;

use crate::shell::{PREVIEW, State};
use crate::theme::kit;

pub const TITLE: &str = "Assign Footprints";
const LIMIT: usize = 400;
const REPAINT: Duration = Duration::from_millis(100);
const PREVIEW_SIZE: (u32, u32) = (360, 140);
const PREVIEW_FIT: (u32, u32) = (232, 90);

pub struct EquFiles {
    pub files: Vec<String>,
    pub input: TextEdit,
    pub substitutions: Vec<(String, String)>,
}

pub struct Row {
    pub id: String,
    pub name: String,
    pub library: String,
    pub pads: u32,
    pub description: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    DeleteAll,
    Discard,
}

pub struct Assign {
    pub model: Assignments,
    pub original: Vec<String>,
    pub cursor: usize,
    pub filters: FilterOptions,
    pub library: String,
    pub libraries: Vec<(String, usize)>,
    pub search: TextEdit,
    pub candidates: Vec<Row>,
    pub total: usize,
    pub chosen: usize,
    pub status: String,
    pub message: Option<String>,
    pub drawn: bool,
    pub tab3d: bool,
    pub ask: Option<Ask>,
    pub equ: Option<EquFiles>,
    pub reveal: bool,
    pub loading: Option<Receiver<(i64, FootprintList)>>,
    pub progress: Arc<(AtomicUsize, AtomicUsize)>,
    pub kit: Kit,
}

impl Assign {
    pub fn loading_line(&self) -> String {
        let (done, total) = (self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed));
        if total == 0 { "Loading footprints\u{2026}".to_owned() } else { format!("Loading footprints\u{2026} {done} of {total} libraries") }
    }

    pub fn loading_fraction(&self) -> f32 {
        let (done, total) = (self.progress.0.load(Ordering::Relaxed), self.progress.1.load(Ordering::Relaxed));
        if total == 0 { 0.0 } else { (done as f32 / total as f32).clamp(0.0, 1.0) }
    }

    pub fn changes(&self) -> usize {
        self.model.netlist.components.iter().zip(&self.original).filter(|(component, original)| component.fpid.format() != **original).count()
    }

    pub fn unassigned(&self) -> usize {
        self.model.netlist.components.iter().filter(|component| component.fpid.is_empty()).count()
    }

    pub fn missing(&self, index: usize) -> bool {
        self.model.missing_footprints().contains(&index)
    }
}

fn tool(s: &mut State) -> &mut Assign {
    s.assign.as_mut().expect("the footprint assignment tool is open")
}

impl State {
    pub fn open_footprint_assignment(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let reader = footprint_reader(engine);
        let (send, receive) = channel();
        let waker = self.waker.clone();
        if !self.start_footprint_assignment(Some(receive)) {
            return;
        }
        let progress = tool(self).progress.clone();
        let cached = self.footprint_cache.as_deref().cloned();
        std::thread::Builder::new()
            .name("kelvin-footprint-list".into())
            .spawn(move || {
                let stamp = footprint_list_timestamp(&reader);
                let read = match cached {
                    Some((known, list)) if known == stamp => list,
                    _ => {
                        progress.1.store(reader.load_count(LibraryKind::Footprint), Ordering::Relaxed);
                        footprint_list_counting(&reader, &progress.0)
                    }
                };
                let _ = send.send((stamp, read));
                if let Some(waker) = waker {
                    waker();
                }
            })
            .expect("the footprint list thread starts");
    }

    pub fn open_footprint_assignment_pending(&mut self, done: usize, total: usize) {
        let (send, receive) = channel();
        std::mem::forget(send);
        if self.start_footprint_assignment(Some(receive)) {
            let progress = &tool(self).progress;
            progress.0.store(done, Ordering::Relaxed);
            progress.1.store(total, Ordering::Relaxed);
        }
    }

    #[cfg(test)]
    pub fn open_footprint_assignment_with(&mut self, list: FootprintList) {
        if self.start_footprint_assignment(None) {
            self.fp_loaded(0, list);
        }
    }

    fn start_footprint_assignment(&mut self, loading: Option<Receiver<(i64, FootprintList)>>) -> bool {
        let Some(engine) = self.engine.as_ref() else { return false };
        let netlist = match read_components(engine) {
            Ok(netlist) => netlist,
            Err(error) => {
                self.say(Kind::Refusal { near: None }, TITLE, self.refusal_words(&error));
                return false;
            }
        };
        if netlist.components.is_empty() {
            self.say(Kind::Refusal { near: None }, TITLE, "The schematic has no symbol to assign a footprint to.");
            return false;
        }
        let original = netlist.components.iter().map(|component| component.fpid.format()).collect();
        let model = Assignments::new(netlist, FootprintList::default());
        let kit = kit(&self.theme.c);
        self.assign = Some(Box::new(Assign {
            model,
            original,
            cursor: 0,
            filters: FilterOptions { by_footprint_filters: true, by_pin_count: true, by_library: false },
            library: String::new(),
            libraries: Vec::new(),
            search: TextEdit::new(""),
            candidates: Vec::new(),
            total: 0,
            chosen: 0,
            status: String::new(),
            message: None,
            drawn: false,
            tab3d: false,
            ask: None,
            equ: None,
            reveal: true,
            loading,
            progress: Arc::new((AtomicUsize::new(0), AtomicUsize::new(0))),
            kit,
        }));
        self.fp_select(0);
        true
    }

    pub fn fp_equ_toggle(&mut self) {
        let files = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.file.equivalence_files()).unwrap_or_default();
        let substitutions = equ_paths::substitutions(self.engine.as_ref().map_or_else(|| std::path::Path::new(""), |engine| engine.design().dir.as_path()));
        let assign = tool(self);
        assign.equ = if assign.equ.is_some() { None } else { Some(EquFiles { files, input: TextEdit::new(""), substitutions }) };
    }

    fn fp_equ_save(&mut self, files: Vec<String>) {
        let call = Call { command: "footprint.set_equivalence_files".into(), args: json!({ "files": files }) };
        match self.engine_apply(call) {
            Ok(_) => tool(self).equ.iter_mut().for_each(|equ| equ.files = files.clone()),
            Err(error) => tool(self).message = Some(error),
        }
    }

    pub fn fp_equ_add(&mut self) {
        let Some(equ) = tool(self).equ.as_mut() else { return };
        let name = equ.input.text.trim().to_owned();
        if name.is_empty() || equ.files.contains(&name) {
            return;
        }
        let mut files = equ.files.clone();
        files.push(name);
        equ.input = TextEdit::new("");
        self.fp_equ_save(files);
    }

    pub fn fp_equ_add_path(&mut self, path: &std::path::Path) {
        let Some(equ) = tool(self).equ.as_ref() else { return };
        let name = equ_paths::shorten(path, &equ.substitutions);
        if equ.files.contains(&name) {
            tool(self).message = Some(format!("File '{name}' already exists in list."));
            return;
        }
        let mut files = equ.files.clone();
        files.push(name);
        self.fp_equ_save(files);
    }

    pub fn fp_equ_edit(&mut self, at: usize) {
        let Some(equ) = tool(self).equ.as_ref() else { return };
        let Some(file) = equ.files.get(at) else { return };
        let path = std::path::PathBuf::from(equ_paths::expand(file, &equ.substitutions));
        crate::project_manager::tree_ops::edit_in_text_editor(self, &[path]);
    }

    pub fn fp_equ_add_named(&mut self, name: &str) {
        if let Some(equ) = tool(self).equ.as_mut() {
            equ.input = TextEdit::new(name);
        }
        self.fp_equ_add();
    }

    pub fn fp_equ_remove(&mut self, at: usize) {
        let Some(mut files) = tool(self).equ.as_ref().map(|equ| equ.files.clone()).filter(|files| at < files.len()) else { return };
        files.remove(at);
        self.fp_equ_save(files);
    }

    pub fn fp_equ_move(&mut self, at: usize, down: bool) {
        let Some(mut files) = tool(self).equ.as_ref().map(|equ| equ.files.clone()) else { return };
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if at >= files.len() || to >= files.len() {
            return;
        }
        files.swap(at, to);
        self.fp_equ_save(files);
    }

    pub fn fp_wait(&mut self) {
        let Some(assign) = self.assign.as_ref().and_then(|assign| assign.loading.as_ref()) else { return };
        let (stamp, list) = assign.recv().unwrap_or_default();
        self.fp_loaded(stamp, list);
    }

    pub fn take_footprints(&mut self, tx: &mut rune::Tx) -> bool {
        let Some(loading) = self.assign.as_ref().and_then(|assign| assign.loading.as_ref()) else { return false };
        let (stamp, list) = match loading.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => {
                tx.wake_after(REPAINT);
                return true;
            }
            Err(TryRecvError::Disconnected) => (0, FootprintList::default()),
        };
        self.fp_loaded(stamp, list);
        true
    }

    fn fp_loaded(&mut self, stamp: i64, list: FootprintList) {
        if stamp != 0 {
            self.footprint_cache = Some(Box::new((stamp, list.clone())));
        }
        let assign = tool(self);
        assign.loading = None;
        let mut libraries: Vec<(String, usize)> = Vec::new();
        for info in list.items() {
            match libraries.last_mut().filter(|(nickname, _)| *nickname == info.nickname) {
                Some((_, count)) => *count += 1,
                None => libraries.push((info.nickname.clone(), 1)),
            }
        }
        libraries.sort_by(|a, b| str_num_cmp_ignore_case(&a.0, &b.0));
        if !list.errors.is_empty() {
            assign.message = Some(format!("{} footprint libraries or files did not read.", list.errors.len()));
        }
        assign.model.footprints = list;
        assign.libraries = libraries;
        self.fp_refresh(true);
    }

    pub fn fp_close(&mut self) {
        let Some(assign) = self.assign.as_mut() else { return };
        if assign.changes() > 0 && assign.ask != Some(Ask::Discard) {
            assign.ask = Some(Ask::Discard);
            return;
        }
        self.assign = None;
    }

    pub fn fp_select(&mut self, index: usize) {
        let assign = tool(self);
        assign.cursor = index.min(assign.model.netlist.components.len().saturating_sub(1));
        assign.ask = None;
        self.fp_refresh(true);
    }

    pub fn fp_refresh(&mut self, follow_assignment: bool) {
        let assign = tool(self);
        let component = assign.model.netlist.components.get(assign.cursor);
        let text = assign.search.text.trim();
        let found = assign.model.candidates(component, &assign.library, &text, assign.filters);
        assign.total = found.len();
        assign.status = if assign.loading.is_some() { assign.loading_line() } else { filter_status(assign.filters, component, &assign.library, &text, found.len()) };
        assign.candidates = found
            .iter()
            .take(LIMIT)
            .map(|info| Row { id: info.lib_id(), name: info.name.clone(), library: info.nickname.clone(), pads: info.unique_pad_count(), description: info.description().to_owned() })
            .collect();
        let current = component.map(|component| component.fpid.format()).unwrap_or_default();
        let at = assign.candidates.iter().position(|row| row.id == current);
        assign.chosen = match (follow_assignment, at) {
            (true, Some(at)) => at,
            (true, None) => 0,
            (false, _) => assign.chosen.min(assign.candidates.len().saturating_sub(1)),
        };
        assign.reveal = true;
        self.fp_preview();
    }

    pub fn reveal_assignment(&mut self, tx: &mut rune::Tx) {
        let Some(assign) = self.assign.as_mut() else { return };
        if !std::mem::take(&mut assign.reveal) {
            return;
        }
        tx.scroll_into_view(view::symbol_row_key(assign, assign.cursor));
        tx.scroll_into_view(view::candidate_row_key(assign, assign.chosen));
    }

    pub fn fp_choose(&mut self, index: usize) {
        let assign = tool(self);
        assign.chosen = index.min(assign.candidates.len().saturating_sub(1));
        assign.reveal = true;
        self.fp_preview();
    }

    pub fn fp_show_3d(&mut self, on: bool) {
        tool(self).tab3d = on;
        self.fp_preview();
    }

    fn fp_preview(&mut self) {
        let id = self.assign.as_ref().and_then(|assign| assign.candidates.get(assign.chosen)).map(|row| row.id.clone());
        if let Some(id) = id.as_ref().filter(|_| self.assign.as_ref().is_some_and(|assign| assign.tab3d)) {
            self.start_footprint_3d(id);
        }
        let component = self.assign.as_ref().and_then(|assign| assign.model.netlist.components.get(assign.cursor)).cloned();
        let palette = self.ui.layer_colors.board(self.theme.c.appearance);
        let function = |pad: &str| component.as_ref().and_then(|component| component.net(pad)).map(|net| net.pin_function.clone());
        let shown = id.zip(self.engine.as_ref()).and_then(|(id, engine)| engine.libraries().footprint(&id).ok()).and_then(|footprint| footprint_preview_with_pin_functions(&footprint, palette, PREVIEW_FIT, function));
        let drawn = shown.is_some();
        if let Some(shown) = shown {
            let canvas = &mut self.canvases[PREVIEW];
            canvas.scene = shown.scene;
            canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
        }
        tool(self).drawn = drawn;
    }

    pub fn fp_toggle_filter(&mut self, which: usize) {
        let assign = tool(self);
        match which {
            0 => assign.filters.by_footprint_filters = !assign.filters.by_footprint_filters,
            1 => assign.filters.by_pin_count = !assign.filters.by_pin_count,
            _ => assign.filters.by_library = !assign.filters.by_library,
        }
        self.fp_refresh(false);
    }

    pub fn fp_pick_library(&mut self, library: &str) {
        let assign = tool(self);
        assign.library = if assign.library == library { String::new() } else { library.to_owned() };
        self.fp_refresh(false);
    }

    pub fn fp_step_library(&mut self, down: bool) {
        let assign = tool(self);
        let at = assign.libraries.iter().position(|(name, _)| *name == assign.library);
        let last = assign.libraries.len().saturating_sub(1);
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(at), true) => (at + 1).min(last),
            (Some(at), false) => at.saturating_sub(1),
        };
        let Some((name, _)) = assign.libraries.get(next) else { return };
        assign.library = name.clone();
        self.fp_refresh(false);
    }

    fn fp_associate(&mut self, index: usize, footprint: &str, first: bool) {
        let assign = tool(self);
        if let Err(error) = assign.model.associate_footprint(&Association::new(index, footprint), first, true) {
            assign.message = Some(error.into());
        }
    }

    pub fn fp_assign(&mut self) {
        let assign = tool(self);
        let Some(id) = assign.candidates.get(assign.chosen).map(|row| row.id.clone()) else { return };
        let cursor = assign.cursor;
        let reference = assign.model.netlist.components.get(cursor).map(|component| component.reference.clone()).unwrap_or_default();
        let before = assign.model.netlist.components.get(cursor).map(|component| component.fpid.format());
        self.fp_associate(cursor, &id, true);
        let changed = tool(self).model.netlist.components.get(cursor).is_some_and(|component| Some(component.fpid.format()) != before);
        if changed {
            let short = id.rsplit(':').next().unwrap_or(&id);
            let shown = if short.chars().count() > 24 { format!("{}\u{2026}", short.chars().take(23).collect::<String>()) } else { short.to_owned() };
            self.say(Kind::HiddenEdit { undo: true }, format!("{reference} \u{2192} {shown}"), "");
        }
        self.fp_step_unassigned(true);
    }

    pub fn fp_delete(&mut self) {
        let cursor = tool(self).cursor;
        self.fp_associate(cursor, "", true);
        self.fp_refresh(true);
    }

    pub fn fp_ask_delete_all(&mut self) {
        tool(self).ask = Some(Ask::DeleteAll);
    }

    pub fn fp_delete_all(&mut self) {
        let count = tool(self).model.netlist.components.len();
        for index in 0..count {
            self.fp_associate(index, "", index == 0);
        }
        tool(self).ask = None;
        self.fp_select(0);
    }

    pub fn fp_step_unassigned(&mut self, forward: bool) {
        let found = {
            let assign = tool(self);
            let count = assign.model.netlist.components.len();
            (1..count).map(|step| if forward { (assign.cursor + step) % count } else { (assign.cursor + count - step) % count }).find(|&index| assign.model.netlist.components[index].fpid.is_empty())
        };
        match found {
            Some(index) => self.fp_select(index),
            None => self.fp_refresh(true),
        }
    }

    pub fn fp_undo(&mut self, redo: bool) {
        let assign = tool(self);
        if redo {
            assign.model.redo_association();
        } else {
            assign.model.undo_association();
        }
        self.fp_refresh(true);
    }

    pub fn fp_auto(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let assign = self.assign.as_mut().expect("the footprint assignment tool is open");
        let (found, load_errors) = auto_associate(engine, &mut assign.model);
        let mut message = format!("{} footprint/symbol equivalences found.", found.equivalences_found);
        for line in load_errors.iter().chain(&found.errors) {
            message.push(' ');
            message.push_str(line);
        }
        assign.message = Some(message);
        self.fp_refresh(true);
    }

    pub fn fp_save(&mut self, and_file: bool) -> bool {
        let assign = tool(self);
        let (list, offers): (Vec<_>, Vec<_>) = assign.model.netlist.components.iter().zip(&assign.original)
            .filter(|(component, original)| component.fpid.format() != **original)
            .map(|(component, _)| {
                let footprint = component.fpid.format();
                let row = json!({ "reference": component.reference, "footprint": footprint });
                (row, (format!("{}:{}", component.library, component.name), footprint))
            })
            .unzip();
        if !list.is_empty() {
            let call = Call { command: "symbol.assign_footprints".into(), args: json!({ "assignments": list }) };
            if let Err(error) = self.engine_apply(call) {
                tool(self).message = Some(error);
                return false;
            }
            crate::shell::footprint_offer::offer_batch(self, offers);
        }
        let assign = tool(self);
        assign.original = assign.model.netlist.components.iter().map(|component| component.fpid.format()).collect();
        assign.model.modified = false;
        assign.ask = None;
        assign.message = Some("The footprint assignments are in the schematic.".to_owned());
        if and_file {
            self.request_save(kelvin_engine::core::Editor::Schematic);
        }
        true
    }

    pub fn fp_discard(&mut self) {
        self.assign = None;
    }

    pub fn fp_keep_editing(&mut self) {
        tool(self).ask = None;
    }
}
