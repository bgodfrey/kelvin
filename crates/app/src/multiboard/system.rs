// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_sch_frame.cpp and
// kicad/multiboard/dialog_mb_connection_manager.cpp: the commands of the system schematic.

use std::path::Path;
use std::sync::Arc;

use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::typed_items::{REPLACE_TYPED, Typed};
use kelvin_engine::core::{Author, Call, Transaction};
use kelvin_engine::multiboard::discovery::{auto_map_entry_pins, discover_child_module};
use kelvin_engine::multiboard::eco::{EcoAction, apply_import, import_eco, pad_nets, push_eco};
use kelvin_engine::multiboard::erc::{Violation, accept_net_names, reverse_connection_pinout, swap_connection_pins, violations};
use kelvin_engine::multiboard::schematic::{Connection, Module, Schematic};
use kelvin_engine::same_file::same_file_on_disk;
use rune::{FileDialogOptions, Tx};

use super::changes::Preview;
use super::diagram::{self, Look};
use super::document::{Document, Job, waker};
use super::open_window;
use crate::shell::State;
use crate::shell::feedback::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Picked {
    Module(String),
    Connection(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Drawer {
    #[default]
    Pins,
    Checks,
}

pub(super) struct Dragging {
    pub module: Option<(String, [f64; 2])>,
    pub look: Look,
    pub before: Schematic,
}

pub(super) enum Work {
    Found(Module),
    Changes { push: bool, actions: Vec<EcoAction> },
    Imported { revision: u64, model: Result<Box<Schematic>, String> },
}

struct Check {
    revision: u64,
    model: Schematic,
    violations: Vec<Violation>,
}

#[derive(Default)]
pub(super) struct System {
    pub doc: Option<Document<Schematic>>,
    pub violations: Vec<Violation>,
    pub checked: u64,
    checking: Option<Job<Check>>,
    pub work: Option<(&'static str, Job<Work>)>,
    pub picked: Option<Picked>,
    pub rows: Vec<(String, usize)>,
    pub look: Option<Look>,
    pub dragging: Option<Dragging>,
    pub drawer: Drawer,
    pub only_problems: bool,
    pub preview: Option<Preview>,
}

impl System {
    pub fn asks(&self) -> bool {
        self.preview.is_some()
    }

    pub fn dismiss(&mut self) -> bool {
        self.preview.take().is_some()
    }

    pub fn clear_selection(&mut self) -> bool {
        !std::mem::take(&mut self.rows).is_empty() | self.picked.take().is_some()
    }

    pub fn model(&self) -> Option<&Schematic> {
        self.doc.as_ref().map(|doc| &doc.model)
    }

    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn count(&self, severity: &str) -> usize {
        self.violations.iter().filter(|violation| violation.severity == severity).count()
    }

    pub fn picked_connection(&self) -> Option<&Connection> {
        match &self.picked {
            Some(Picked::Connection(id)) => self.model()?.connections.iter().find(|connection| connection.id == *id),
            _ => None,
        }
    }

    pub fn is_stale(&self, module: &str) -> bool {
        self.violations.iter().any(|violation| violation.code == "STALE_CHILD_BOARD" && violation.from[0] == module)
    }
}

fn free_id(schematic: &Schematic) -> String {
    let first = schematic.connections.len() + 1;
    (first..).map(|number| format!("CONN_{number}")).find(|id| schematic.connections.iter().all(|connection| connection.id != *id)).expect("the numbers do not end")
}

impl State {
    pub(super) fn system(&mut self) -> &mut System {
        &mut open_window(self).system
    }

    pub(super) fn system_show(&mut self, mut doc: Document<Schematic>) {
        if diagram::is_piled_up(&doc.model) {
            diagram::arrange(&mut doc.model);
        }
        let picked = doc.model.modules.first().map(|module| Picked::Module(module.id.clone()));
        *self.system() = System { doc: Some(doc), picked, ..System::default() };
        self.system_changed();
    }

    pub(super) fn system_edit<R>(&mut self, edit: impl FnOnce(&mut Schematic) -> R) -> Option<R> {
        let answer = self.system().doc.as_mut().map(|doc| doc.change(edit));
        self.system_changed();
        answer
    }

    pub(super) fn system_step(&mut self, back: bool) {
        if self.system().doc.as_mut().is_some_and(|doc| doc.step(back)) {
            self.system_changed();
        }
    }

    pub(super) fn system_changed(&mut self) {
        let system = self.system();
        let Some(doc) = &system.doc else { return };
        let model = &doc.model;
        let known = match &system.picked {
            Some(Picked::Module(id)) => model.module(id).is_some(),
            Some(Picked::Connection(id)) => model.connections.iter().any(|connection| connection.id == *id),
            None => true,
        };
        if !known {
            system.picked = None;
        }
        system.rows.retain(|(id, row)| model.connections.iter().any(|connection| connection.id == *id && *row < connection.pin_mappings.len()));
        self.system_check();
    }

    fn system_check(&mut self) {
        let waker = waker(self);
        let system = self.system();
        let Some(doc) = system.doc.as_ref().filter(|_| system.checking.is_none()) else { return };
        let (revision, mut model) = (doc.revision, doc.model.clone());
        system.checking = Some(Job::start(waker, move || {
            let violations = violations(&mut model);
            Check { revision, model, violations }
        }));
    }

    pub(super) fn system_poll(&mut self) -> bool {
        let system = self.system();
        let checked = system.checking.as_ref().and_then(Job::take);
        let worked = system.work.as_ref().and_then(|(_, job)| job.take());
        let (some_checked, some_worked) = (checked.is_some(), worked.is_some());
        if let Some(checked) = checked {
            system.checking = None;
            match checked {
                Ok(check) => self.system_take_check(check),
                Err(error) => open_window(self).say(error, true),
            }
        }
        if let Some(worked) = worked {
            self.system().work = None;
            match worked {
                Ok(work) => self.system_take_work(work),
                Err(error) => open_window(self).say(error, true),
            }
        }
        some_checked || some_worked
    }

    fn system_take_check(&mut self, check: Check) {
        let system = self.system();
        let Some(doc) = system.doc.as_mut() else { return };
        if doc.revision != check.revision || system.dragging.is_some() {
            return self.system_check();
        }
        doc.model = check.model;
        system.violations = check.violations;
        system.checked = check.revision;
    }

    fn system_take_work(&mut self, work: Work) {
        match work {
            Work::Found(module) => self.system_place(module),
            Work::Changes { push, actions } if actions.is_empty() => {
                let words = if push { "The child boards already carry the system's net names." } else { "The system already matches its child boards." };
                open_window(self).say(words, false);
            }
            Work::Changes { push, actions } => {
                let open_board = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(path, _)| path.clone());
                let system = self.system();
                let Some(doc) = &system.doc else { return };
                system.preview = Some(Preview::new(push, actions, &doc.model, open_board.as_deref()));
            }
            Work::Imported { revision, model } => {
                let current = self.system().doc.as_ref().is_some_and(|doc| doc.revision == revision);
                match model {
                    Ok(model) if current => {
                        self.system_edit(|schematic| *schematic = *model);
                        open_window(self).say("Took over the changes of the child boards.", false);
                    }
                    Ok(_) => open_window(self).say("The system was edited meanwhile. Import the changes again.", true),
                    Err(error) => open_window(self).say(error, true),
                }
            }
        }
    }

    fn system_start(&mut self, label: &'static str, work: impl FnOnce() -> Work + Send + 'static) {
        let job = Job::start(waker(self), work);
        self.system().work = Some((label, job));
    }

    pub(super) fn system_choose_board(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Add Child Board".into(), directory: self.multi_board_folder(), ..FileDialogOptions::default() }.filter("KiCad boards and projects", &["kicad_pcb", "kicad_pro"]);
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.system_add_board(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub(super) fn system_add_board(&mut self, path: &Path) {
        let Some(base) = self.system().model().map(|model| model.base_dir.clone()) else { return };
        if !path.with_extension("kicad_pcb").is_file() {
            return open_window(self).say(format!("{} has no board file.", path.file_name().unwrap_or_default().to_string_lossy()), true);
        }
        let path = path.to_path_buf();
        self.system_start("Reading the board\u{2026}", move || Work::Found(discover_child_module(&path, &base, "")));
    }

    fn system_place(&mut self, mut module: Module) {
        let Some(model) = self.system().model() else { return };
        if model.module(&module.id).is_some() {
            return open_window(self).say(format!("A board with the identifier {} is already in the schematic.", module.id), true);
        }
        module.sch_at_mm = [20.0 + model.modules.len() as f64 * 115.0, 25.0];
        let id = module.id.clone();
        self.system_edit(|schematic| schematic.modules.push(module));
        let system = self.system();
        system.look = None;
        system.picked = Some(Picked::Module(id));
    }

    pub(super) fn system_pick(&mut self, picked: Option<Picked>) {
        let system = self.system();
        if system.picked != picked {
            system.rows.clear();
        }
        system.picked = picked;
    }

    pub(super) fn system_delete_selected(&mut self) {
        match self.system().picked.clone() {
            Some(Picked::Module(id)) => self.system_edit(|schematic| {
                schematic.modules.retain(|module| module.id != id);
                schematic.connections.retain(|connection| connection.from_module != id && connection.to_module != id);
            }),
            Some(Picked::Connection(id)) => self.system_edit(|schematic| schematic.connections.retain(|connection| connection.id != id)),
            None => None,
        };
    }

    pub(super) fn system_connect(&mut self, mut connection: Connection) -> Result<(), String> {
        let system = self.system();
        let Some(model) = system.model() else { return Ok(()) };
        if [&connection.from_module, &connection.from_entry] == [&connection.to_module, &connection.to_entry] {
            return Err("Cannot connect a connector to itself.".to_owned());
        }
        let (from, to) = (model.endpoint(&connection.from_module, &connection.from_entry)?, model.endpoint(&connection.to_module, &connection.to_entry)?);
        connection.pin_mappings = auto_map_entry_pins(from, to);
        connection.id = free_id(model);
        if connection.label.trim().is_empty() {
            connection.label = format!("{}_TO_{}", connection.from_entry, connection.to_entry);
        }
        let id = connection.id.clone();
        self.system_edit(|schematic| schematic.connections.push(connection));
        self.system_pick(Some(Picked::Connection(id)));
        Ok(())
    }

    fn system_edit_connection(&mut self, id: &str, edit: impl FnOnce(&mut Connection) -> bool, refused: &str) {
        let done = self.system_edit(|schematic| schematic.connection_mut(id).is_some_and(edit));
        if done != Some(true) {
            open_window(self).say(refused, true);
        }
    }

    pub(super) fn system_swap_pins(&mut self) {
        let rows = self.system().rows.clone();
        let [(first, a), (second, b)] = rows.as_slice() else { return };
        if first != second {
            return open_window(self).say("Select two pins of the same connection to swap them.", true);
        }
        self.system_edit_connection(first, |connection| swap_connection_pins(connection, *a, *b), "These pins cannot be swapped.");
    }

    pub(super) fn system_reverse(&mut self, id: &str) {
        self.system_edit_connection(id, reverse_connection_pinout, "A connection needs two pins before it can be reversed.");
    }

    pub(super) fn system_match_in_order(&mut self, id: &str) {
        self.system_edit(|schematic| {
            let Some(ends) = schematic.connections.iter().find(|connection| connection.id == id).cloned() else { return };
            let maps = schematic.endpoint(&ends.from_module, &ends.from_entry).and_then(|from| Ok(auto_map_entry_pins(from, schematic.endpoint(&ends.to_module, &ends.to_entry)?)));
            if let (Ok(maps), Some(connection)) = (maps, schematic.connection_mut(id)) {
                connection.pin_mappings = maps;
            }
        });
    }

    pub(super) fn system_accept_names(&mut self) {
        let rows = self.system().rows.clone();
        self.system_edit(|schematic| {
            for (id, row) in &rows {
                if let Some(connection) = schematic.connection_mut(id) {
                    let pin = connection.pin_mappings[*row].from_pin.clone();
                    accept_net_names(connection, &[pin.as_str()]);
                }
            }
        });
    }

    pub(super) fn system_set_pin(&mut self, id: &str, row: usize, to_pin: &str, system_net: &str) -> Result<(), String> {
        let Some(model) = self.system().model() else { return Ok(()) };
        let Some(connection) = model.connections.iter().find(|connection| connection.id == id) else { return Ok(()) };
        let entry = model.endpoint(&connection.to_module, &connection.to_entry)?;
        let pin = entry.pin(to_pin.trim()).ok_or("Enter a pin number on the destination connector.")?;
        let (number, net) = (pin.number.clone(), pin.net_name.clone());
        self.system_edit(|schematic| {
            let map = schematic.connection_mut(id).and_then(|connection| connection.pin_mappings.get_mut(row));
            if let Some(map) = map {
                if map.to_pin != number {
                    (map.to_pin, map.to_net, map.swapped) = (number, net, true);
                }
                system_net.trim().clone_into(&mut map.system_net);
            }
        });
        Ok(())
    }

    pub(super) fn system_compare(&mut self, push: bool) {
        let Some(model) = self.system().model().cloned() else { return };
        let label = if push { "Comparing the net names\u{2026}" } else { "Reading the child boards\u{2026}" };
        self.system_start(label, move || Work::Changes { push, actions: if push { push_eco(&model) } else { import_eco(&model) } });
    }

    pub(super) fn system_apply_preview(&mut self) {
        let Some(preview) = self.system().preview.take() else { return };
        let actions = preview.chosen();
        if preview.push {
            return self.system_push(&actions);
        }
        let Some((revision, mut model)) = self.system().doc.as_ref().map(|doc| (doc.revision, doc.model.clone())) else { return };
        self.system_start("Taking over the changes\u{2026}", move || {
            let model = apply_import(&mut model, &actions).map(|()| Box::new(model));
            Work::Imported { revision, model }
        });
    }

    fn system_push(&mut self, actions: &[EcoAction]) {
        self.finish_edit();
        if let Some(why) = self.board_lock() {
            return open_window(self).say(why, true);
        }
        let pushed = self.system_push_to_board(actions);
        let count = actions.len();
        match pushed {
            Ok(()) => open_window(self).say(format!("Changed the net of {count} {} in the open board. Save the board to keep it.", if count == 1 { "pad" } else { "pads" }), false),
            Err(error) => open_window(self).say(error, true),
        }
    }

    fn system_push_to_board(&mut self, actions: &[EcoAction]) -> Result<(), String> {
        let model = self.multiboard.as_ref().and_then(|open| open.system.model()).ok_or("No system is open.")?;
        let engine = self.engine.as_mut().ok_or("No board is open.")?;
        let (path, board) = engine.design().board.as_ref().ok_or("No board is open.")?;
        let changed = pad_nets(model, actions, path, board)?;
        let mut items: Vec<BoardItem> = Vec::new();
        for footprint in &board.footprints {
            let pads: Vec<_> = changed.pads.iter().filter(|(id, _, _)| *id == footprint.uuid).collect();
            if pads.is_empty() {
                continue;
            }
            let mut footprint = kelvin_engine::pcb::footprint::Footprint::clone(footprint);
            for (_, pin, net) in pads {
                footprint.pads.iter_mut().filter(|pad| pad.number == *pin).for_each(|pad| pad.net = *net);
            }
            items.push(BoardItem::Footprint(footprint));
        }
        let calls = (0..items.len()).map(|index| Call { command: REPLACE_TYPED.to_owned(), args: serde_json::json!({ "index": index }) }).collect();
        let transaction = Transaction { label: "Multi-board connector ECO".to_owned(), author: Author::Human, calls };
        let applied = engine.apply_typed(transaction, Typed { nets: Some(changed.nets), items, ..Typed::default() }).map_err(|error| error.to_string())?;
        self.refresh_after(&applied.diff);
        Ok(())
    }

    pub(super) fn is_open_board(&self, module: &Module, model: &Schematic) -> bool {
        let board = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref());
        board.is_some_and(|(path, _)| same_file_on_disk(path, &model.resolve_path(&module.pcb_path)))
    }

    pub(super) fn system_open_board(&mut self, id: &str) {
        let Some(model) = self.system().model() else { return };
        let Some(path) = model.module(id).map(|module| model.resolve_path(&module.pcb_path)) else { return };
        let project = path.with_extension("kicad_pro");
        let path = Arc::new(if project.is_file() { project } else { path });
        self.multi_board_before_losing("opening the board", move |s| {
            s.multiboard = None;
            crate::project_manager::open(s, &path, false);
        });
    }
}
