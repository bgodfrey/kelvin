use super::{State, workspace};
use kelvin_engine::assembly::{self as model, *};
use kelvin_render::model3d::assembly as render;
use rune::{FileDialogOptions, Tx};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

mod canvas;
mod connections;
mod hardware;
mod make;
mod view;
pub(super) use view::{NOT_HERE, SUGGESTED, key, offers, page};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Place,
    Connect,
    Hardware,
    Make,
}

pub struct Product {
    pub path: PathBuf,
    loaded: Loaded,
    saved: Option<Assembly>,
    undo: Vec<Loaded>,
    redo: Vec<Loaded>,
    pub generation: u64,
    selected: usize,
    report: Report,
    changes: Vec<Finding>,
    canvas: canvas::Canvas,
    again: bool,
    checking: Option<mpsc::Receiver<(Report, Vec<Finding>, std::sync::Arc<render::Scene>)>>,
    error: String,
    edit: Option<usize>,
    number: rune::TextEdit,
    expanded: Option<usize>,
    first: Option<PartRef>,
    proposal: Option<Link>,
    mode: Mode,
    marked: Vec<String>,
    recovery: bool,
    pub(super) hide_checks: bool,
    units: u32,
}

pub(crate) fn matches(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION))
}

fn backup(path: &Path) -> PathBuf {
    path.with_extension("kelvin-assembly.autosave")
}

impl Product {
    pub fn dirty(&self) -> bool {
        self.saved.as_ref() != Some(&self.loaded.assembly)
    }

    pub(super) fn has_history(&self, redo: bool) -> bool {
        !(if redo { &self.redo } else { &self.undo }).is_empty()
    }

    pub(crate) fn discard(&mut self) {
        if !self.recovery && !self.path.as_os_str().is_empty() {
            self.clear_backup();
        }
    }

    fn clear_backup(&mut self) {
        let copy = backup(&self.path);
        if copy.is_file()
            && let Err(e) = kelvin_engine::fs_retry::remove_file(&copy)
        {
            self.error = format!("Remove the old copy at {}. {e}", copy.display());
        }
    }

    fn start(&mut self, wake: Option<rune::Waker>) {
        if self.checking.is_some() && !rune::is_headless() {
            self.again = true;
            return;
        }
        let loaded = self.loaded.clone();
        let scene = self.canvas.scene.clone();
        let (send, recv) = mpsc::channel();
        self.checking = Some(recv);
        std::thread::spawn(move || {
            let mut report = wiring::check(&loaded);
            let scene = scene.unwrap_or_else(|| std::sync::Arc::new(render::scene(&loaded, &mut render::caches(&loaded)).with_layers(&loaded)));
            report.findings.extend(scene.fit(&loaded).findings);
            for missing in &loaded.missing {
                if !report.findings.contains(missing) {
                    report.findings.push(missing.clone());
                }
            }
            let mut changes = revision::changes(&loaded, &report);
            changes.retain(|change| {
                !report.findings.iter().any(|issue| {
                    change.places == issue.places && change.message.ends_with(&issue.message)
                        || change.kind == Kind::ConnectionChanged
                            && matches!(issue.kind, Kind::SwappedPair | Kind::SignalMismatch | Kind::SupplyConflict)
                            && issue.places.len() == 4
                            && change.places.iter().all(|pin| issue.places.contains(pin))
                })
            });
            if send.send((report, changes, scene)).is_ok()
                && let Some(wake) = wake
            {
                wake();
            }
        });
    }

    fn pose(&self) -> Option<Pose> {
        let a = &self.loaded.assembly;
        a.boards.iter().map(|b| b.pose).chain(a.things.iter().flat_map(|t| t.places.iter().copied())).nth(self.selected)
    }

    fn set_pose(&mut self, pose: Pose) {
        let a = &mut self.loaded.assembly;
        if self.selected < a.boards.len() {
            a.place_board(self.selected, pose);
        } else if let Some(p) = a.things.iter_mut().flat_map(|t| t.places.iter_mut()).nth(self.selected - a.boards.len()) {
            *p = pose.rounded();
        }
    }
}

pub(super) fn poll(s: &mut State) -> bool {
    let drawn = canvas::poll(s);
    let Some(p) = s.product.as_mut() else { return false };
    let Some(rx) = &p.checking else { return drawn };
    match rx.try_recv() {
        Ok((report, changes, scene)) => {
            if p.again {
                p.checking = None;
                p.again = false;
                p.start(s.waker.clone());
                return true;
            }
            p.canvas.scene = Some(scene);
            p.report = report;
            p.changes = changes;
        }
        Err(mpsc::TryRecvError::Empty) => return drawn,
        Err(_) => p.error = "Checks stopped. Run checks again.".into(),
    }
    p.checking = None;
    canvas::redraw(s);
    true
}

fn changed(s: &mut State) {
    let Some(p) = s.product.as_mut() else { return };
    p.generation += 1;
    p.edit = None;
    p.canvas.contact = None;
    p.marked.clear();
    s.doc.dirty = p.dirty();
    if !p.path.as_os_str().is_empty() && !p.recovery {
        if !s.doc.dirty {
            p.clear_backup();
        } else if let Err(e) = model::write(&backup(&p.path), &p.loaded.assembly) {
            p.error = format!("Cannot autosave {}. Save again. {e}", p.path.display());
        }
    }
    p.start(s.waker.clone());
    canvas::redraw(s);
}

fn change(s: &mut State, f: impl FnOnce(&mut Product)) {
    let Some(p) = s.product.as_mut() else { return };
    if p.recovery {
        p.error = "Choose which assembly to keep first.".into();
        return;
    }
    let before = p.loaded.clone();
    f(p);
    if p.loaded.assembly == before.assembly {
        return;
    }
    if before.assembly.boards.len() != p.loaded.assembly.boards.len()
        || before.assembly.things.len() != p.loaded.assembly.things.len()
        || before.dir != p.loaded.dir
    {
        p.canvas.scene = None;
    }
    p.undo.push(before);
    p.redo.clear();
    changed(s);
}

pub(super) fn history(s: &mut State, redo: bool) {
    let Some(p) = s.product.as_mut() else { return };
    let (from, to) = if redo { (&mut p.redo, &mut p.undo) } else { (&mut p.undo, &mut p.redo) };
    if let Some(next) = from.pop() {
        p.canvas.scene = None;
        to.push(std::mem::replace(&mut p.loaded, next));
        changed(s);
        refresh(s);
    }
}

pub(super) fn save(s: &mut State) -> bool {
    let Some(p) = s.product.as_mut() else { return false };
    if p.recovery || p.path.as_os_str().is_empty() {
        return false;
    }
    if let Some(saved) = &p.saved {
        if model::read(&p.path).as_ref().ok() != Some(saved) {
            p.error = format!("{} changed on disk. Restore the original file before saving.", p.path.display());
            return false;
        }
    } else if p.path.exists() {
        p.error = "This assembly name is already in use. Choose another name.".into();
        return false;
    }
    match model::write(&p.path, &p.loaded.assembly) {
        Ok(()) => {
            if p.saved.is_none() && !rune::is_headless() && !cfg!(test) && kelvin_engine::project::history::ManagerSettings::load().push_project(&p.path) {
                s.manager.load_recent();
            }
            p.loaded.assembly.version = 1;
            p.saved = Some(p.loaded.assembly.clone());
            s.doc.dirty = false;
            p.error.clear();
            p.clear_backup();
            true
        }
        Err(e) => {
            p.error = format!("Cannot save {}. Check folder permissions. {e}", p.path.display());
            false
        }
    }
}

pub(crate) fn open(s: &mut State, path: PathBuf) {
    if let Some(i) = workspace::tab_of(s, &path) {
        s.manager.shown = false;
        workspace::show(s, i);
        return;
    }
    match Loaded::open(&path) {
        Ok(loaded) => install(s, path, loaded, true),
        Err(e) => {
            let message = format!("Cannot open {}. Choose another assembly. {e}", path.display());
            if s.engine.is_some() || s.product.is_some() {
                s.say(super::feedback::Kind::LoadFailed, "Cannot open assembly", &message);
            } else {
                s.opening = super::Opening::Failed { path, message };
            }
        }
    }
}

pub(super) fn edited(s: &State, path: &Path) -> bool {
    std::iter::once(s).chain(s.workspace.parked()).filter_map(|tab| tab.product.as_ref()).any(|p| p.path == path && p.dirty())
}

pub(super) fn reload(s: &mut State, path: &Path) {
    fn tab(s: &mut State, path: &Path) {
        let waker = s.waker.clone();
        let Some(p) = s.product.as_mut().filter(|p| p.path == path && !p.dirty()) else { return };
        match Loaded::open(path) {
            Ok(loaded) => {
                p.saved = Some(loaded.assembly.clone());
                p.loaded = loaded;
                p.undo.clear();
                p.redo.clear();
                p.selected = 0;
                p.edit = None;
                p.first = None;
                p.proposal = None;
                p.marked.clear();
                p.canvas.scene = None;
                p.canvas.contact = None;
                p.generation += 1;
                p.error.clear();
                p.start(waker);
            }
            Err(e) => p.error = format!("Cannot read the merged assembly. Close it and open it again. {e}"),
        }
    }
    s.workspace.parked_mut().for_each(|parked| tab(parked, path));
    tab(s, path);
}

fn install(s: &mut State, path: PathBuf, loaded: Loaded, saved: bool) {
    if s.engine.is_some() || s.product.is_some() || matches!(s.opening, super::Opening::Loading { .. }) {
        workspace::park_and_add(s);
    }
    s.manager.shown = false;
    s.opening = super::Opening::Ready;
    s.doc.project = loaded.assembly.name.clone();
    s.doc.dirty = !saved;
    let recovery = !path.as_os_str().is_empty() && backup(&path).is_file();
    let mut p = Product {
        saved: saved.then(|| loaded.assembly.clone()),
        path,
        loaded,
        undo: vec![],
        redo: vec![],
        generation: 0,
        selected: 0,
        report: Report::default(),
        changes: vec![],
        canvas: Default::default(),
        again: false,
        checking: None,
        error: String::new(),
        edit: None,
        number: rune::TextEdit::new(""),
        expanded: None,
        first: None,
        proposal: None,
        mode: Mode::Place,
        marked: vec![],
        recovery,
        hide_checks: false,
        units: 1,
    };
    p.start(s.waker.clone());
    if !rune::is_headless() && !cfg!(test) && saved && kelvin_engine::project::history::ManagerSettings::load().push_project(&p.path) {
        s.manager.load_recent();
    }
    s.product = Some(Box::new(p));
    refresh(s);
}

pub(crate) fn new(_s: &mut State, tx: &mut Tx, boards: Vec<PathBuf>) {
    let first = boards.first();
    let options = FileDialogOptions {
        title: "New assembly".into(),
        directory: first.and_then(|board| board.parent()).map(Path::to_path_buf),
        file_name: Some(match first.and_then(|board| board.file_stem()) {
            Some(stem) => format!("{} assembly.{EXTENSION}", stem.to_string_lossy()),
            None => format!("Assembly.{EXTENSION}"),
        }),
        ..Default::default()
    }
    .filter("Kelvin assembly", &[EXTENSION]);
    tx.save_file(options, move |s: &mut State, result, _| {
        let Ok(Some(mut path)) = result else { return };
        if !matches(&path) {
            path.set_extension(EXTENSION);
        }
        if path.exists() || backup(&path).exists() {
            s.say(super::feedback::Kind::SaveFailed, "Name already in use", "Choose another assembly name.");
            return;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let loaded = Loaded::of(path.parent().unwrap_or(Path::new("")).into(), Assembly { version: 1, name, ..Default::default() });
        install(s, path, loaded, false);
        for board in &boards {
            add_board(s, board);
        }
        refresh(s);
        let issue = s.product.as_mut().map(|p| std::mem::take(&mut p.error)).unwrap_or_default();
        if save(s)
            && let Some(p) = s.product.as_mut()
        {
            p.error = issue;
        }
    });
}

fn relative(dir: &Path, file: &Path) -> Option<String> {
    let mut base = dir;
    let mut path = PathBuf::new();
    while !file.starts_with(base) {
        base = base.parent()?;
        path.push("..");
    }
    path.push(file.strip_prefix(base).ok()?);
    Some(path.to_str()?.replace('\\', "/"))
}

fn unique(a: &Assembly, stem: &str) -> String {
    let mut id = stem.to_owned();
    let mut n = 1;
    while a.boards.iter().any(|b| b.id == id) || a.things.iter().any(|t| t.id == id) || a.links.iter().any(|l| l.id == id) {
        n += 1;
        id = format!("{stem}-{n}");
    }
    id
}

const GAP: f64 = 20.;

fn add_board(s: &mut State, file: &Path) {
    use kelvin_engine::pcb::footprint_bbox::{BoardVisibility, compute_bounding_box};
    change(s, |p| {
        let Some(project) = relative(&p.loaded.dir, file) else {
            p.error = "Choose a project on the assembly drive.".into();
            return;
        };
        let id = unique(&p.loaded.assembly, &file.file_stem().unwrap_or_default().to_string_lossy());
        let mut link = BoardLink { id: id.clone(), project, origin: [0.; 2], pose: Pose { at: [0.; 3], turn: [0.; 3] } };
        let mut source = Loaded::of(p.loaded.dir.clone(), Assembly { boards: vec![link.clone()], ..Default::default() });
        let Some(board) = source.boards.remove(&id) else {
            p.error = format!("Cannot read {}. Choose a project with a board.", file.display());
            return;
        };
        let center = compute_bounding_box(&board.board, &BoardVisibility::default(), true, true).center();
        link.origin = [center.x as f64 / 1e6, center.y as f64 / 1e6];
        p.loaded.boards.insert(id, board);
        let right = p.loaded.assembly.boards.iter().filter_map(|other| canvas::bounds(&p.loaded, other)).map(|area| area[1][0]).reduce(f64::max);
        if let (Some(right), Some(area)) = (right, canvas::bounds(&p.loaded, &link)) {
            link.pose.at[0] = (right + GAP - area[0][0]).ceil();
        }
        p.selected = p.loaded.assembly.boards.len();
        p.loaded.assembly.boards.push(link);
    });
}

pub(crate) fn new_button(s: &State) -> rune::El {
    view::button(s, "New assembly", |s, tx| new(s, tx, vec![]))
}

pub(crate) fn choose_board(s: &mut State, tx: &mut Tx) {
    let first = workspace::opened_file(s).map(|file| file.with_extension("kicad_pro"));
    let file = s.product.as_ref().map(|p| p.path.clone()).or_else(|| first.clone());
    let directory = file.as_deref().and_then(Path::parent).map(|dir| dir.parent().unwrap_or(dir).to_path_buf());
    let options = FileDialogOptions { title: "Add another board".into(), directory, ..Default::default() }.filter("KiCad project", &["kicad_pro"]);
    tx.open_file(options, move |s: &mut State, result, tx| {
        let Ok(Some(path)) = result else { return };
        if s.product.is_some() {
            add_board(s, &path);
        } else {
            new(s, tx, first.iter().cloned().chain([path]).collect());
        }
    });
}

pub(super) const SCENES: &[(&str, fn(&mut State))] = &[
    ("asm-hardware", |s| scene(s, "hardware")),
    ("asm-hardware-dark", |s| dark(s, |s| scene(s, "hardware"))),
    ("asm-make", |s| scene(s, "make")),
    ("asm-make-dark", |s| dark(s, |s| scene(s, "make"))),
    ("asm-empty", |s| scene(s, "empty")),
    ("asm-empty-dark", |s| dark(s, |s| scene(s, "empty"))),
    ("asm-place", |s| scene(s, "place")),
    ("asm-place-dark", |s| dark(s, |s| scene(s, "place"))),
    ("asm-connect", |s| scene(s, "connect")),
    ("asm-connect-dark", |s| dark(s, |s| scene(s, "connect"))),
    ("asm-findings", |s| scene(s, "findings")),
    ("asm-findings-dark", |s| dark(s, |s| scene(s, "findings"))),
    ("asm-changed", |s| scene(s, "changed")),
    ("asm-changed-dark", |s| dark(s, |s| scene(s, "changed"))),
    ("asm-missing-board", |s| scene(s, "missing-board")),
    ("asm-missing-board-dark", |s| dark(s, |s| scene(s, "missing-board"))),
];

fn dark(s: &mut State, show: fn(&mut State)) {
    show(s);
    s.show_appearance_of_app(crate::theme::Appearance::Cold);
}

fn mm(value: f64) -> String {
    super::model::compact_length((value * 1e6).round() as i64, super::model::Units::Mm)
}

fn scene(s: &mut State, name: &str) {
    if name == "empty" {
        s.product = None;
    }
    if s.product.is_none() {
        let loaded = Loaded::of(PathBuf::new(), Assembly { version: 1, name: "New assembly".into(), ..Default::default() });
        install(s, PathBuf::new(), loaded, true);
    }
    if let Some(p) = s.product.as_mut() {
        p.mode = match name {
            "connect" => Mode::Connect,
            "hardware" => Mode::Hardware,
            "make" => Mode::Make,
            _ => Mode::Place,
        };
        if matches!(name, "findings" | "changed") {
            if name == "changed" {
                let mut base = wiring::check(&p.loaded);
                base.findings.extend(render::fit(&p.loaded, &mut render::caches(&p.loaded)).findings);
                p.loaded.assembly.accepted = Some(revision::accept(&p.loaded, &base, "2026-12-30".into()));
            }
            if let Some(link) = p.loaded.assembly.links.first_mut()
                && link.pins.len() >= 2
            {
                let (first, rest) = link.pins.split_at_mut(1);
                std::mem::swap(&mut first[0][1], &mut rest[0][1]);
            }
            if let Some(board) = p.loaded.assembly.boards.get(1) {
                let mut pose = board.pose;
                pose.at[0] = 0.;
                p.loaded.assembly.place_board(1, pose);
            }
            p.start(None);
        }
        if name == "missing-board" {
            p.loaded.assembly.boards.push(BoardLink {
                id: "Missing".into(),
                project: "missing.kicad_pro".into(),
                origin: [0.; 2],
                pose: Pose { at: [0.; 3], turn: [0.; 3] },
            });
            p.loaded = Loaded::of(p.loaded.dir.clone(), p.loaded.assembly.clone());
            p.start(None);
        }
        if let Some(rx) = p.checking.take()
            && let Ok((report, changes, scene)) = rx.recv_timeout(std::time::Duration::from_secs(90))
        {
            canvas::draw(p, scene);
            p.report = report;
            p.changes = changes;
        }
    }
}

pub(super) fn refresh(s: &mut State) {
    let Some(p) = s.product.as_mut() else { return };
    let mut updated = false;
    for other in s.workspace.parked() {
        let Some((file, board)) = other.engine.as_ref().and_then(|e| e.design().board.as_ref()) else { continue };
        for linked in p.loaded.boards.values_mut() {
            if !std::sync::Arc::ptr_eq(&linked.board, board)
                && (linked.file == *file || linked.file.canonicalize().is_ok_and(|a| file.canonicalize().is_ok_and(|b| a == b)))
            {
                linked.board = board.clone();
                updated = true;
            }
        }
    }
    if updated {
        p.canvas.scene = None;
        p.start(s.waker.clone());
    }
}
