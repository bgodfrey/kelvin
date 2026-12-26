// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_asm_frame.cpp (MB_ASM_FRAME): the commands of the
// 3D assembly. Shapes, collisions and pin positions are worked out beside the window.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kelvin_engine::atomic_file;
use kelvin_engine::multiboard::assembly::{Alignment, Assembly, Collision, Instance, Mate, Transform, line_up_pins, mated_pin_alignment, resolve_connector_mates, transform_point};
use kelvin_engine::multiboard::discovery::{discover_child_module, pcb_geometry};
use kelvin_engine::multiboard::schematic::{ConnectionType, Module, Schematic};
use kelvin_engine::multiboard::solids::{Shapes, assembly_step, collisions_of, load_shapes};
use rune::{FileDialogOptions, Tx};

use super::connect::{Choice, Connect, Connector};
use super::document::{Document, Job, Model, Stamp, stamp, waker};
use super::form::{Owner, shown};
use super::scene::{Aim, Paint, Scene, Stage};
use super::{Page, open_window};
use crate::shell::State;
use crate::shell::feedback::Kind;

const GAP_MM: f64 = 20.0;
const STANDOFF_MM: f64 = 8.0;
const UNMOVED: Transform = Transform { translation_mm: [0.0; 3], rotation_deg: [0.0; 3] };

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Chosen {
    Board(String),
    Mate(String),
}

struct Solved {
    revision: u64,
    placed: Result<Vec<Transform>, String>,
    shapes: Shapes,
    collisions: Result<Vec<Collision>, String>,
    pins: Vec<Alignment>,
    scene: Result<Option<Scene>, String>,
}

enum Side {
    Exported(Result<(PathBuf, usize), String>),
    Laid(PathBuf, Box<Assembly>),
    Edited { revision: u64, chosen: Chosen, model: Result<Box<Assembly>, String> },
}

#[derive(Default)]
pub(super) struct AssemblyPage {
    pub doc: Option<Document<Assembly>>,
    pub chosen: Option<Chosen>,
    pub collisions: Vec<Collision>,
    pub pins: Vec<Alignment>,
    pub problems: Vec<String>,
    pub stage: Stage,
    shapes: Shapes,
    stamps: BTreeMap<PathBuf, Stamp>,
    solving: Option<Job<Solved>>,
    side: Option<(&'static str, Job<Side>)>,
}

impl AssemblyPage {
    pub fn model(&self) -> Option<&Assembly> {
        self.doc.as_ref().map(|doc| &doc.model)
    }

    pub fn busy(&self) -> Option<&'static str> {
        self.side.as_ref().map(|(label, _)| *label).or_else(|| self.solving.as_ref().map(|_| if self.stage.scene.is_none() { "Building the 3D shapes\u{2026}" } else { "Checking the fit\u{2026}" }))
    }

    pub fn idle(&self) -> bool {
        self.side.is_none()
    }

    pub fn clear_selection(&mut self) -> bool {
        self.chosen.take().is_some()
    }

    pub fn placed_by(&self, board: &str) -> Option<&Mate> {
        self.model()?.mates.iter().find(|mate| mate.to_instance == board)
    }

    pub fn chosen_mate(&self) -> Option<&Mate> {
        match &self.chosen {
            Some(Chosen::Mate(id)) => self.model()?.mates.iter().find(|mate| mate.id == *id),
            _ => None,
        }
    }

    pub fn fields(&self) -> Option<(Owner, u64, Vec<String>)> {
        let doc = self.doc.as_ref()?;
        let (owner, values) = match self.chosen.as_ref()? {
            Chosen::Board(id) => {
                let Transform { translation_mm: [x, y, z], rotation_deg: [turn_x, turn_y, turn_z] } = doc.model.instance(id)?.transform;
                (Owner::Board(id.clone()), vec![x, y, z, turn_x, turn_y, turn_z])
            }
            Chosen::Mate(id) => {
                let mate = self.chosen_mate()?;
                (Owner::Mate(id.clone()), vec![mate.standoff_mm, mate.offset_mm[0], mate.offset_mm[1], mate.rotate_deg])
            }
        };
        Some((owner, doc.revision, values.into_iter().map(shown).collect()))
    }

    fn forget_changed_boards(&mut self) {
        let stamps = std::mem::take(&mut self.stamps);
        self.shapes.retain(|path, _| stamps.get(path).is_some_and(|known| *known == stamp(path)));
        self.stamps = self.doc.iter().flat_map(|doc| doc.model.instances.iter().map(|instance| doc.model.resolve_path(&instance.pcb_path))).map(|path| (path.clone(), stamp(&path))).collect();
    }
}

fn relative_to(folder: &Path, file: &Path) -> String {
    file.strip_prefix(folder).unwrap_or(file).to_string_lossy().into_owned()
}

fn outline(assembly: &Assembly, instance: &Instance) -> Option<([f64; 2], [f64; 2])> {
    let board = pcb_geometry(&assembly.resolve_path(&instance.pcb_path))?;
    let sides = [board.min_mm, board.max_mm];
    let corners = [[0, 0], [0, 1], [1, 0], [1, 1]].map(|[x, y]: [usize; 2]| transform_point([sides[x][0], -sides[y][1], 0.0], &instance.transform));
    Some(([0, 1].map(|axis| corners.iter().map(|corner| corner[axis]).fold(f64::INFINITY, f64::min)), [0, 1].map(|axis| corners.iter().map(|corner| corner[axis]).fold(f64::NEG_INFINITY, f64::max))))
}

fn set_beside(assembly: &mut Assembly, board: &str) {
    let others = assembly.instances.iter().filter(|instance| instance.id != board).filter_map(|instance| outline(assembly, instance));
    let around = others.reduce(|a, b| ([0, 1].map(|axis| a.0[axis].min(b.0[axis])), [0, 1].map(|axis| a.1[axis].max(b.1[axis]))));
    let own = assembly.instance(board).and_then(|instance| outline(assembly, instance));
    let Some((around, own)) = around.zip(own) else { return };
    let middle = |(low, high): ([f64; 2], [f64; 2])| (low[1] + high[1]) / 2.0;
    let moved = [around.1[0] + GAP_MM - own.0[0], middle(around) - middle(own)].map(|travel| (travel * 1e3).round() / 1e3);
    for instance in assembly.instances.iter_mut().filter(|instance| instance.id == board) {
        instance.transform.translation_mm = [instance.transform.translation_mm[0] + moved[0], instance.transform.translation_mm[1] + moved[1], 0.0];
    }
}

fn laid_out(mut assembly: Assembly, system: &Schematic) -> Assembly {
    let live: Vec<Module> = system.modules.iter().map(|module| discover_child_module(&system.resolve_path(&module.pcb_path), &assembly.base_dir, &module.id)).collect();
    let mut waiting: Vec<_> = system.connections.iter().filter(|connection| connection.kind == ConnectionType::Direct).collect();
    let joins = |module: &Module| waiting.iter().filter(|connection| connection.from_module == module.id || connection.to_module == module.id).count();
    let most = live.iter().map(joins).max().unwrap_or_default();
    let anchor = live.iter().find(|module| joins(module) == most).map(|module| module.id.as_str());
    assembly.instances = live.iter().map(|module| Instance { id: module.id.clone(), module_id: module.id.clone(), pcb_path: module.pcb_path.clone(), fixed: anchor == Some(&module.id), transform: UNMOVED }).collect();
    let right_angle = |board: &str, connector: &str| live.iter().find(|module| module.id == board).and_then(|module| module.entry(connector)).is_some_and(|entry| entry.mating.is_some());
    let mut reached: Vec<&str> = anchor.into_iter().collect();
    let mut plugged: Vec<[&str; 2]> = Vec::new();
    while let Some(at) = waiting.iter().position(|connection| reached.contains(&connection.from_module.as_str()) || reached.contains(&connection.to_module.as_str())) {
        let connection = waiting.remove(at);
        let (from, to) = ((&connection.from_module, &connection.from_entry), (&connection.to_module, &connection.to_entry));
        let (from, to) = if reached.contains(&from.0.as_str()) { (from, to) } else { (to, from) };
        let ends = [[from.0.as_str(), from.1.as_str()], [to.0.as_str(), to.1.as_str()]];
        if reached.contains(&to.0.as_str()) || ends.iter().any(|end| plugged.contains(end)) {
            continue;
        }
        let sideways = right_angle(from.0, from.1) && right_angle(to.0, to.1);
        plugged.extend(ends);
        reached.push(to.0);
        assembly.mates.push(new_mate(&assembly, from, to, sideways));
    }
    let mates: Vec<String> = assembly.mates.iter().map(|mate| mate.id.clone()).collect();
    let mut turned = assembly.clone();
    if line_up_pins(system, &mut turned, &mates).is_ok() {
        assembly = turned;
    }
    let loose: Vec<Instance> = assembly.instances.iter().filter(|instance| !reached.contains(&instance.id.as_str())).cloned().collect();
    assembly.instances.retain(|instance| reached.contains(&instance.id.as_str()));
    for instance in loose {
        let id = instance.id.clone();
        assembly.instances.push(instance);
        set_beside(&mut assembly, &id);
    }
    assembly.instances.sort_by_key(|instance| system.modules.iter().position(|module| module.id == instance.id));
    assembly
}

fn new_mate(assembly: &Assembly, from: (&String, &String), to: (&String, &String), sideways: bool) -> Mate {
    let id = (assembly.mates.len() + 1..).map(|number| format!("MATE_{number}")).find(|id| assembly.mates.iter().all(|mate| mate.id != *id)).expect("the numbers do not end");
    Mate {
        id,
        from_instance: from.0.clone(),
        from_connector: from.1.clone(),
        to_instance: to.0.clone(),
        to_connector: to.1.clone(),
        standoff_mm: if sideways { 0.0 } else { STANDOFF_MM },
        offset_mm: [0.0; 2],
        flip: !sideways,
        rotate_deg: 0.0,
        sideways,
    }
}

fn hangs_on(assembly: &Assembly, board: &str, from: &str) -> bool {
    let mut at = board;
    for _ in 0..=assembly.mates.len() {
        if at == from {
            return true;
        }
        let Some(mate) = assembly.mates.iter().find(|mate| mate.to_instance == at) else { return false };
        at = &mate.from_instance;
    }
    true
}

impl State {
    pub(super) fn assembly(&mut self) -> &mut AssemblyPage {
        &mut open_window(self).assembly
    }

    pub(super) fn assembly_show(&mut self, doc: Document<Assembly>) {
        let chosen = doc.model.instances.first().map(|instance| Chosen::Board(instance.id.clone()));
        *self.assembly() = AssemblyPage { doc: Some(doc), chosen, ..AssemblyPage::default() };
        self.assembly_changed();
    }

    pub(super) fn assembly_edit<R>(&mut self, edit: impl FnOnce(&mut Assembly) -> R) -> Option<R> {
        let answer = self.assembly().doc.as_mut().map(|doc| doc.change(edit));
        self.assembly_changed();
        answer
    }

    pub(super) fn assembly_step_history(&mut self, back: bool) {
        if self.assembly().doc.as_mut().is_some_and(|doc| doc.step(back)) {
            self.assembly_changed();
        }
    }

    pub(super) fn assembly_changed(&mut self) {
        let page = self.assembly();
        let Some(doc) = &page.doc else { return };
        let known = match &page.chosen {
            Some(Chosen::Board(id)) => doc.model.instance(id).is_some(),
            Some(Chosen::Mate(id)) => doc.model.mates.iter().any(|mate| mate.id == *id),
            None => true,
        };
        if !known {
            page.chosen = None;
        }
        if let Some(scene) = &mut page.stage.scene {
            scene.place(&doc.model);
        }
        self.assembly_solve();
    }

    pub(super) fn assembly_solve(&mut self) {
        if self.multiboard.as_ref().is_none_or(|open| open.assembly.solving.is_some() || open.assembly.doc.is_none()) {
            return;
        }
        let (waker, cfg) = (waker(self), self.models_only_settings());
        let count = self.assembly().model().map_or(0, |model| model.instances.len());
        let paint = Paint::of(&self.theme.c, count);
        let open = open_window(self);
        let linked = open.system.model().cloned();
        let page = &mut open.assembly;
        page.forget_changed_boards();
        let Some(doc) = &page.doc else { return };
        let (revision, mut model, known, last) = (doc.revision, doc.model.clone(), page.shapes.clone(), page.stage.scene.as_ref().map(Scene::known));
        page.solving = Some(Job::start(waker, move || {
            let mut resolved = model.clone();
            let placed = resolve_connector_mates(&mut resolved).map(|()| resolved.instances.iter().map(|instance| instance.transform).collect());
            if placed.is_ok() {
                model = resolved;
            }
            let shapes = load_shapes(&model, &known);
            let collisions = collisions_of(&model, &shapes);
            let schematic = linked.or_else(|| Schematic::load(&model.resolve_path(&model.schematic_path)).ok()).or_else(|| Schematic::parse("(kicad_mbsch)").ok());
            let pins = schematic.map(|schematic| mated_pin_alignment(&schematic, &model)).unwrap_or_default();
            let scene = Scene::build(&model, &shapes, collisions.as_deref().unwrap_or_default(), cfg, &paint, last);
            Solved { revision, placed, shapes, collisions, pins, scene }
        }));
    }

    pub(super) fn assembly_poll(&mut self) -> bool {
        let page = self.assembly();
        let solved = page.solving.as_ref().and_then(Job::take);
        let side = page.side.as_ref().and_then(|(_, job)| job.take());
        let some = solved.is_some() || side.is_some();
        if let Some(solved) = solved {
            page.solving = None;
            match solved {
                Ok(solved) => self.assembly_take(solved),
                Err(error) => open_window(self).say(error, true),
            }
        }
        if let Some(side) = side {
            self.assembly().side = None;
            match side {
                Ok(Side::Exported(Ok((file, missing)))) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let words = if missing == 0 { format!("Exported {name}") } else { format!("Exported {name}, without {missing} missing 3D models") };
                    open_window(self).say(words, false);
                }
                Ok(Side::Exported(Err(error))) | Err(error) => open_window(self).say(error, true),
                Ok(Side::Laid(path, assembly)) => self.assembly_take_layout(&path, *assembly),
                Ok(Side::Edited { revision, chosen, model }) => {
                    let current = self.assembly().doc.as_ref().is_some_and(|doc| doc.revision == revision);
                    match model {
                        Ok(model) if current => {
                            self.assembly_edit(|assembly| *assembly = *model);
                            self.assembly().chosen = Some(chosen);
                        }
                        Ok(_) => open_window(self).say("The assembly was edited meanwhile. Try again.", true),
                        Err(error) => open_window(self).say(error, true),
                    }
                }
            }
        }
        some
    }

    fn assembly_take(&mut self, solved: Solved) {
        let page = self.assembly();
        let Some(doc) = page.doc.as_mut() else { return };
        page.shapes = solved.shapes;
        if doc.revision != solved.revision {
            return self.assembly_solve();
        }
        page.problems.clear();
        match solved.placed {
            Ok(transforms) => doc.model.instances.iter_mut().zip(transforms).for_each(|(instance, transform)| instance.transform = transform),
            Err(error) => page.problems.push(error),
        }
        page.pins = solved.pins;
        page.collisions = solved.collisions.unwrap_or_else(|error| {
            page.problems.push(error);
            Vec::new()
        });
        match solved.scene {
            Ok(Some(scene)) => {
                let first = page.stage.scene.is_none();
                page.stage.scene = Some(scene);
                if first {
                    page.stage.look(Aim::Isometric);
                }
            }
            Ok(None) => {
                if let Some(scene) = &mut page.stage.scene {
                    scene.place(&doc.model);
                }
            }
            Err(error) => page.problems.push(error),
        }
    }

    pub(super) fn assembly_create_from_system(&mut self, tx: &mut Tx) {
        let Some(system) = &open_window(self).system.doc else { return };
        let (folder, name) = (system.file.parent().map(Path::to_path_buf), system.file.with_extension(Assembly::EXTENSION).file_name().unwrap_or_default().to_string_lossy().into_owned());
        let options = FileDialogOptions { title: format!("New {}", Assembly::KIND), directory: folder, file_name: Some(name), ..FileDialogOptions::default() }.filter(Assembly::KIND, &[Assembly::EXTENSION]);
        tx.save_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.assembly_lay_out(&path.with_extension(Assembly::EXTENSION)),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub(super) fn assembly_lay_out(&mut self, path: &Path) {
        let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let Some((file, system)) = self.system().doc.as_ref().map(|doc| (doc.file.clone(), doc.model.clone())) else { return };
        if path.exists() {
            return open_window(self).say(format!("{} already exists. Open it, or choose another name.", path.file_name().unwrap_or_default().to_string_lossy()), true);
        }
        let blank = Assembly::blank(&folder).map(|blank| Assembly { name: if system.title.is_empty() { file.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { system.title.clone() }, schematic_path: relative_to(&folder, &file), ..blank });
        let blank = match blank {
            Ok(blank) => blank,
            Err(error) => return open_window(self).say(error, true),
        };
        let path = path.to_path_buf();
        let job = Job::start(waker(self), move || Side::Laid(path, Box::new(laid_out(blank, &system))));
        self.assembly().side = Some(("Placing the boards\u{2026}", job));
    }

    fn assembly_take_layout(&mut self, path: &Path, assembly: Assembly) {
        let mut doc = match Document::<Assembly>::create(path.to_path_buf()) {
            Ok(doc) => doc,
            Err(error) => return open_window(self).say(error, true),
        };
        doc.model = assembly;
        self.assembly_show(doc);
        open_window(self).page = Page::Assembly;
        let unlinked = self.system().doc.as_ref().filter(|doc| doc.model.assembly_path.is_empty()).map(|doc| relative_to(&doc.model.base_dir, path));
        if let Some(linked) = unlinked {
            self.system_edit(|schematic| schematic.assembly_path = linked);
        }
    }

    pub(super) fn assembly_choose_board(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Add Board to Assembly".into(), directory: self.multi_board_folder(), ..FileDialogOptions::default() }.filter("KiCad boards", &["kicad_pcb"]);
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.assembly_add_board(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub(super) fn assembly_add_board(&mut self, path: &Path) {
        let page = self.assembly();
        let Some(model) = page.model() else { return };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let id = std::iter::once(stem.clone()).chain((2..).map(|number| format!("{stem}_{number}"))).find(|id| model.instance(id).is_none()).expect("the numbers do not end");
        let instance = Instance { id: id.clone(), module_id: String::new(), pcb_path: relative_to(&model.base_dir, path), fixed: model.instances.is_empty(), transform: UNMOVED };
        let mut model = model.clone();
        model.instances.push(instance);
        self.assembly_start_edit("Placing the board\u{2026}", Chosen::Board(id.clone()), move || {
            set_beside(&mut model, &id);
            Ok(model)
        });
    }

    fn assembly_start_edit(&mut self, label: &'static str, chosen: Chosen, edit: impl FnOnce() -> Result<Assembly, String> + Send + 'static) {
        let Some(revision) = self.assembly().doc.as_ref().map(|doc| doc.revision) else { return };
        let job = Job::start(waker(self), move || Side::Edited { revision, chosen, model: edit().map(Box::new) });
        self.assembly().side = Some((label, job));
    }

    pub(super) fn assembly_ask_mate(&mut self) {
        let open = open_window(self);
        let page = &open.assembly;
        let Some(model) = page.model() else { return };
        let used = |board: &str, reference: &str| model.mates.iter().any(|mate| [&mate.from_instance, &mate.from_connector] == [board, reference] || [&mate.to_instance, &mate.to_connector] == [board, reference]);
        let choices = model.instances.iter().map(|instance| {
            let shape = page.shapes.get(&model.resolve_path(&instance.pcb_path)).and_then(|shape| shape.as_ref().ok());
            let connectors = shape.iter().flat_map(|shape| &shape.geometry.components).filter(|part| part.is_connector);
            Choice { board: instance.id.clone(), connectors: connectors.map(|part| Connector { reference: part.reference.clone(), about: part.value.clone(), used: used(&instance.id, &part.reference) }).collect() }
        });
        let first = match &page.chosen {
            Some(Chosen::Board(id)) => Some(id.as_str()),
            _ => None,
        };
        open.connect = Connect::new(choices.collect(), first, true);
    }

    pub(super) fn assembly_mate(&mut self, from: (String, String), to: (String, String), sideways: bool) -> Result<(), String> {
        let Some(model) = self.assembly().model() else { return Ok(()) };
        if from.0 == to.0 {
            return Err("A board cannot be mated to itself.".to_owned());
        }
        if let Some(mate) = model.mates.iter().find(|mate| mate.to_instance == to.0) {
            return Err(format!("{} already places {}. Remove that mate first, or swap the two boards.", mate.id, to.0));
        }
        if hangs_on(model, &from.0, &to.0) {
            return Err(format!("{} is placed by {}. Swap the two boards.", from.0, to.0));
        }
        let mate = new_mate(model, (&from.0, &from.1), (&to.0, &to.1), sideways);
        let (id, mut model) = (mate.id.clone(), model.clone());
        model.mates.push(mate);
        self.assembly_line_up(id, model);
        Ok(())
    }

    fn assembly_line_up(&mut self, mate: String, mut model: Assembly) {
        let linked = open_window(self).system.model().cloned();
        self.assembly_start_edit("Lining up the pins\u{2026}", Chosen::Mate(mate.clone()), move || {
            let system = linked.or_else(|| Schematic::load(&model.resolve_path(&model.schematic_path)).ok()).map_or_else(|| Schematic::parse("(kicad_mbsch)"), Ok)?;
            line_up_pins(&system, &mut model, &[mate]).map(|()| model)
        });
    }

    pub(super) fn assembly_line_up_chosen(&mut self) {
        let page = self.assembly();
        if let Some((mate, model)) = page.chosen_mate().map(|mate| mate.id.clone()).zip(page.model().cloned()) {
            self.assembly_line_up(mate, model);
        }
    }

    pub(super) fn assembly_delete_selected(&mut self) {
        match self.assembly().chosen.clone() {
            Some(Chosen::Board(id)) => self.assembly_edit(|assembly| {
                assembly.instances.retain(|instance| instance.id != id);
                assembly.mates.retain(|mate| mate.from_instance != id && mate.to_instance != id);
            }),
            Some(Chosen::Mate(id)) => self.assembly_edit(|assembly| assembly.mates.retain(|mate| mate.id != id)),
            None => None,
        };
    }

    pub(super) fn assembly_change_mate(&mut self, id: &str, edit: impl FnOnce(&mut Mate)) {
        self.assembly_edit(|assembly| assembly.mates.iter_mut().find(|mate| mate.id == id).map(edit));
    }

    pub(super) fn assembly_choose_export(&mut self, tx: &mut Tx) {
        let Some(doc) = &self.assembly().doc else { return };
        let (folder, name) = (doc.file.parent().map(Path::to_path_buf), doc.file.with_extension("step").file_name().unwrap_or_default().to_string_lossy().into_owned());
        let options = FileDialogOptions { title: "Export Assembly STEP".into(), directory: folder, file_name: Some(name), ..FileDialogOptions::default() }.filter("STEP files", &["step", "stp"]);
        tx.save_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.assembly_export(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub(super) fn assembly_export(&mut self, path: &Path) {
        let Some(model) = self.assembly().model().cloned() else { return };
        let path = if path.extension().is_some() { path.to_path_buf() } else { path.with_extension("step") };
        let job = Job::start(waker(self), move || {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let written = assembly_step(&model, &name).and_then(|(bytes, missing)| atomic_file::write(&path, &bytes).map(|()| missing.len()).map_err(|error| format!("{}: {error}", path.display())));
            Side::Exported(written.map(|missing| (path, missing)))
        });
        self.assembly().side = Some(("Writing the STEP file\u{2026}", job));
    }
}
