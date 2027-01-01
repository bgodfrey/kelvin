use std::collections::{BTreeMap, HashSet};
use std::hash::Hasher;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use kelvin_app::canvas;
use kelvin_ax::{attach::activity, crew};
use kelvin_engine::core::{Design, DocId, Engine, Item, pcb_item, sch_item};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_render::Scene;
use rune::{Color, El, Pixels, color::srgb_decode};

use super::{Side, State, busy, works};
use crate::shell::{BOARD, SHEET, View, empty_canvas, open, stage};

#[derive(Default)]
pub(super) struct Own {
    chat: String,
    solid: rune::Latest<Result<Pixels, String>>,
    rendered: Option<Result<Pixels, String>>,
    requested: Option<(String, u64)>,
    reading: rune::Latest<Update>,
    copies: Copies,
    slots: Option<usize>,
    lit: Option<Instant>,
    shown: Option<String>,
    documents: [String; 2],
    pub edits: BTreeMap<String, Edit>,
}

impl Own {
    pub(super) fn lighting(&self, member: &str) -> bool {
        self.lit.is_some() && self.shown.as_deref() == Some(member)
    }
}

pub(super) struct Edit {
    pub document: String,
    pub at: V2,
    pub label: String,
    when: Instant,
}

type Copies = BTreeMap<PathBuf, CopyState>;

struct CopyState {
    engine: Engine,
    files: Vec<(PathBuf, Option<SystemTime>)>,
    drawn: bool,
}

struct Drawing {
    document: String,
    scene: Scene,
    extent: (V2, V2),
}

struct Update {
    copies: Copies,
    selected: String,
    drawings: Option<[Option<Drawing>; 2]>,
    edits: BTreeMap<String, Option<Edit>>,
    fallback: bool,
}

fn entry(task: &Path, project: Option<&Path>) -> Option<PathBuf> {
    let root = task.join("design");
    if !task.join("base.json").is_file() || !root.symlink_metadata().is_ok_and(|meta| meta.is_dir()) { return None; }
    let expected = project.and_then(Path::file_name).map(|name| root.join(name).with_extension("kicad_pro"));
    expected.filter(|file| file.is_file()).or_else(|| open::project_file(&root).ok())
        .filter(|file| file.symlink_metadata().is_ok_and(|meta| meta.is_file()))
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

fn changed(before: &Design, after: &Design, root: &Path, affected: &mut HashSet<Kiid>) -> Option<Edit> {
    let mark = activity::read(root).ok().flatten();
    let mut marked = None;
    let mut removed = None;
    let mut last = None;
    let mut zone = None;
    for doc in after.documents().into_iter().filter(|doc| matches!(doc, DocId::Board | DocId::Screen(_))) {
        let document = after.name(doc);
        let Ok(old) = before.document(&document) else { continue };
        for (slot, id, kind) in after.entries(doc) {
            let item = after.get(doc, slot);
            if before.locate(old, id).is_some_and(|slot| before.get(old, slot) == item) { continue; }
            affected.insert(id);
            let (at, label) = match item {
                Item::Board(item) => (pcb_item::position(item.as_ref()), pcb_item::label(item.as_ref(), after.pcb())),
                Item::Sch(item) => (sch_item::position(&item), sch_item::label(&item, None)),
            };
            let Some(at) = at else { continue };
            let edit = Edit { document: document.clone(), at, label, when: Instant::now() };
            if mark.as_ref().is_some_and(|location| location.document == document && location.id == id.to_string()) {
                marked = Some(edit);
            } else if kind == "zone" {
                zone = Some(edit);
            } else {
                last = Some(edit);
            }
        }
        if last.is_none() && marked.is_none() {
            for (slot, id, kind) in before.entries(old) {
                if after.locate(doc, id).is_some() { continue; }
                let at = match before.get(old, slot) {
                    Item::Board(item) => pcb_item::position(item.as_ref()),
                    Item::Sch(item) => sch_item::position(&item),
                };
                if let Some(at) = at {
                    removed = Some(Edit { document: document.clone(), at, label: format!("Removed {kind}"), when: Instant::now() });
                    break;
                }
            }
        }
    }
    marked.or(last).or(removed).or(zone)
}

struct Request {
    selected: String,
    tasks: Vec<(String, PathBuf, bool)>,
    project: Option<PathBuf>,
    here: bool,
    look: open::Look,
    copies: Copies,
}

fn reload(request: Request) -> Update {
    let Request { selected, tasks, project, here, look, mut copies } = request;
    let mut look = Some(look);
    let mut update = Update { copies: Copies::new(), selected, drawings: None, edits: BTreeMap::new(), fallback: false };
    for (name, task, working) in tasks {
        let show = name == update.selected;
        let previous = copies.remove(&task);
        let root = task.join("design");
        let private = entry(&task, project.as_deref());
        let Some(file) = private.or_else(|| (show && !here).then(|| project.clone()).flatten()) else {
            update.fallback |= show;
            continue;
        };
        let old = previous.as_ref().filter(|copy| copy.files[0].0 == file);
        let dirty = old.is_none_or(|copy| copy.files.iter().any(|(path, stamp)| modified(path) != *stamp));
        if !dirty && (!show || old.is_some_and(|copy| copy.drawn)) {
            let mut copy = previous.unwrap();
            copy.drawn = show;
            update.copies.insert(task, copy);
            continue;
        }
        let started = SystemTime::now();
        let mut compare = |design: &Design| {
            let mut affected = HashSet::new();
            if working && dirty && file.starts_with(&root) && let Some(old) = old {
                let edit = changed(old.engine.design(), design, &root, &mut affected);
                update.edits.insert(name.clone(), edit);
            }
            affected
        };
        let engine = if show {
            let Ok(opened) = open::open(&file, look.take().unwrap(), None) else {
                if let Some(copy) = previous { update.copies.insert(task, copy); }
                continue;
            };
            let design = opened.engine.design();
            let affected = compare(design);
            let board = opened.pcb.map(|(mut pcb, mut scene)| {
                if !affected.is_empty() { pcb.emphasize(&mut scene, &affected, &[], false); }
                Drawing { document: design.name(DocId::Board), scene, extent: pcb.extent }
            });
            let sheet = opened.sheets.zip(opened.sheet_scene).map(|(mut sheets, mut scene)| {
                if !affected.is_empty() {
                    sheets.emphasize(&mut scene, &affected, &[]);
                    scene.dim_normal = false;
                }
                let doc = DocId::Screen(design.schematic().hierarchy[sheets.current].screen);
                Drawing { document: design.name(doc), scene, extent: (V2::ZERO, sheets.page_size) }
            });
            update.drawings = Some([board, sheet]);
            opened.engine
        } else {
            let Ok(engine) = Engine::open(&file) else {
                if let Some(copy) = previous { update.copies.insert(task, copy); }
                continue;
            };
            compare(engine.design());
            engine
        };
        let design = engine.design();
        let files = std::iter::once(file.as_path()).chain(design.documents().into_iter().map(|doc| design.file(doc)))
            .map(|path| (path.to_owned(), modified(path).filter(|time| *time < started))).collect();
        update.copies.insert(task, CopyState { engine, files, drawn: show });
    }
    update
}

pub(in crate::shell) fn close(s: &mut State) {
    let own = std::mem::take(&mut s.bots.preview);
    if let Some(start) = own.slots && s.canvases.len() == start + 2 {
        s.canvases.truncate(start);
    }
}

pub(super) struct Shot {
    pub pixels: Pixels,
    pub spots: BTreeMap<String, [f32; 4]>,
    pub board: Option<(usize, [f64; 2])>,
    places: BTreeMap<String, Box2I>,
    drawn: u64,
    ground: [u8; 4],
}

impl Shot {
    pub(super) fn ground(&self, plain: Color) -> Color {
        let [r, g, b, a] = self.ground.map(|part| f32::from(part) / 255.0);
        if a == 1.0 { Color { r: srgb_decode(r), g: srgb_decode(g), b: srgb_decode(b), a } } else { plain }
    }

    pub(super) fn same(&self, before: &Shot) -> bool {
        self.drawn == before.drawn
    }

    pub(super) fn changed(&self, before: &Shot) -> Vec<[f32; 4]> {
        self.places.iter().filter(|(name, place)| before.places.get(*name) != Some(place)).filter_map(|(name, _)| self.spots.get(name).copied()).collect()
    }

    pub(super) fn small(&self, image: &image::RgbaImage) -> Shot {
        let small = image::imageops::thumbnail(image, (image.width() / 2).max(1), (image.height() / 2).max(1));
        let pixels = Pixels::new();
        pixels.set(small.width(), small.height(), small.into_raw());
        Shot { pixels, spots: self.spots.clone(), board: self.board, places: self.places.clone(), drawn: self.drawn, ground: self.ground }
    }
}

fn edge(image: &image::RgbaImage) -> [u8; 4] {
    let mut seen: BTreeMap<[u8; 4], usize> = BTreeMap::new();
    for y in 0..image.height() {
        for x in [0, image.width() - 1] { *seen.entry(image.get_pixel(x, y).0).or_default() += 1; }
    }
    seen.into_iter().max_by_key(|&(_, count)| count).map_or([0; 4], |(color, _)| color)
}

pub(super) fn shot(path: &Path, models: Option<&Path>, view: &str, focus: Option<&str>, dark: bool) -> Result<(Shot, image::RgbaImage), String> {
    let drawn = kelvin_ax::ax::reply_view(path, models, view, focus, dark)?;
    let image = image::load_from_memory(&drawn.png).map_err(|error| error.to_string())?.into_rgba8();
    let pixels = Pixels::new();
    pixels.set(image.width(), image.height(), image.clone().into_raw());
    let (w, h) = (drawn.frame.width().max(1) as f32, drawn.frame.height().max(1) as f32);
    let places: BTreeMap<String, Box2I> = drawn.parts.into_iter().collect();
    let spots = places.iter().map(|(name, place)| (name.clone(), [
        (i64::from(place.x()) - i64::from(drawn.frame.x())) as f32 / w, (i64::from(place.y()) - i64::from(drawn.frame.y())) as f32 / h,
        place.width() as f32 / w, place.height() as f32 / h,
    ])).filter(|(_, [x, y, w, h])| *x < 1.0 && *y < 1.0 && x + w > 0.0 && y + h > 0.0).map(|(name, [x, y, w, h])| {
        let (left, top) = (x.max(0.0), y.max(0.0));
        (name, [left, top, (x + w).min(1.0) - left, (y + h).min(1.0) - top])
    }).collect();
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write(image.as_raw());
    Ok((Shot { pixels, spots, board: drawn.board, places, drawn: hasher.finish(), ground: edge(&image) }, image))
}

pub(super) fn render(work: &Path, run: &str, project: Option<&Path>, view: &str, focus: Option<&str>, dark: bool) -> Result<(Shot, image::RgbaImage), String> {
    shot(&crew::working_project(work, run)?, project.and_then(Path::parent), view, focus, dark)
}

pub(super) fn available(s: &State) -> bool {
    s.bots.store.home.is_some() && s.bots.member().is_some_and(|m| !m.seat.run.is_empty()
        && (m.parent.is_some() || m.seat.project.is_some() || crew::builds(m.seat.access)))
}

pub(super) fn selected(s: &State) -> Option<&str> {
    if !s.bots.shown || s.bots.side != Some(Side::Design) || s.agents.pending.is_some() { return None; }
    if !available(s) { return None; }
    let member = s.bots.member()?;
    let chat = s.bots.chat()?;
    let open = chat.project.as_ref().is_some_and(|path| crate::shell::workspace::opened_file(s).as_ref() == Some(path));
    (busy(&member.phase) || member.parent.is_some() || !open).then_some(&member.seat.name)
}

pub(super) fn poll(s: &mut State) -> bool {
    let Some(selected) = selected(s).map(str::to_owned) else {
        if s.bots.preview.chat.is_empty() { return false; }
        close(s);
        return true;
    };
    let chat = s.bots.chat().unwrap();
    if s.bots.preview.chat != chat.id {
        let id = chat.id.clone();
        close(s);
        s.bots.preview.chat = id;
        s.bots.preview.reading = s.waker.clone().map(rune::Latest::new).unwrap_or_default().debounce(Duration::from_millis(180));
    }
    if s.ui.view == View::Board3d {
        let member = s.bots.member().unwrap();
        let key = (member.seat.run.clone(), member.result);
        let project = member.seat.project.clone();
        let own = &mut s.bots.preview;
        if own.requested.as_ref() != Some(&key) {
            own.rendered = None;
            let work = s.bots.store.home.as_ref().unwrap().work.clone();
            if let Some(waker) = &s.waker { own.solid.set_waker(waker.clone()); }
            own.solid.request(key.0.clone(), move |run| render(&work, &run, project.as_deref(), "3d", None, false).map(|(shot, _)| shot.pixels));
            own.requested = Some(key);
            return true;
        }
        if let Some(result) = own.solid.take() {
            own.rendered = Some(result);
            return true;
        }
        return false;
    }
    if s.bots.preview.requested.take().is_some() {
        s.bots.preview.solid.cancel();
        s.bots.preview.rendered = None;
    }
    let mut refresh = false;
    if let Some(update) = s.bots.preview.reading.take() {
        let own = &mut s.bots.preview;
        own.copies = update.copies;
        refresh = !update.edits.is_empty();
        if update.selected == selected && update.drawings.is_some() {
            own.lit = update.edits.contains_key(&selected).then(Instant::now);
        }
        for (name, edit) in update.edits {
            if let Some(edit) = edit {
                own.edits.insert(name, edit);
            } else {
                own.edits.remove(&name);
            }
        }
        if update.selected == selected {
            if let Some(drawings) = update.drawings {
                let start = *own.slots.get_or_insert_with(|| {
                    let start = s.canvases.len();
                    s.canvases.extend([empty_canvas(), empty_canvas()]);
                    start
                });
                for (i, drawing) in drawings.into_iter().enumerate() {
                    let Some(drawing) = drawing else { own.documents[i].clear(); continue };
                    let canvas = &mut s.canvases[start + i];
                    canvas.scene = drawing.scene;
                    if own.documents[i] != drawing.document {
                        canvas.fit(drawing.extent.0, drawing.extent.1, [24.0; 4]);
                    }
                    own.documents[i] = drawing.document;
                }
                own.shown = Some(selected.clone());
                refresh = true;
            } else if update.fallback {
                refresh |= own.shown.take().is_some();
            }
        }
    }
    let own = &mut s.bots.preview;
    if own.lit.is_some_and(|start| start.elapsed() >= Duration::from_secs(2)) && let Some(index) = own.slots {
        own.lit = None;
        for canvas in &mut s.canvases[index..index + 2] { canvas.scene.clear_emphasis(); }
        refresh = true;
    }
    let edits = &mut own.edits;
    let count = edits.len();
    edits.retain(|_, edit| edit.when.elapsed() < Duration::from_secs(6));
    refresh |= count != edits.len();
    if !s.bots.preview.reading.is_pending() {
        let chat = s.bots.chat().unwrap();
        let root = s.bots.store.home.as_ref().unwrap().work.join("tasks");
        let project = s.bots.member().unwrap().seat.project.clone().or_else(|| chat.project.clone());
        let tasks = chat.crew.members().filter_map(|m| {
            if m.seat.name != selected && (!works(s, m) || m.seat.project.as_ref().or(chat.project.as_ref()) != project.as_ref()) { return None; }
            let mut parts = Path::new(&m.seat.run).components();
            let (Some(Component::Normal(run)), None) = (parts.next(), parts.next()) else { return None };
            Some((m.seat.name.clone(), root.join(run), works(s, m)))
        }).collect();
        let here = project.as_ref().is_some_and(|path| s.engine.as_ref().is_some_and(|engine| Some(engine.design().dir.as_path()) == path.parent()));
        let request = Request { selected, tasks, project, here, look: s.look(), copies: std::mem::take(&mut s.bots.preview.copies) };
        s.bots.preview.reading.request(request, reload);
    }
    refresh
}

pub(super) fn slot(s: &State) -> Option<(usize, &str)> {
    let own = &s.bots.preview;
    if own.shown.as_deref()? != selected(s)? { return None; }
    let index = match s.ui.view {
        View::Board => BOARD,
        View::Schematic => SHEET,
        _ => return None,
    };
    Some((own.slots? + index, &own.documents[index]))
}

pub(super) fn view(s: &State, frame: &crate::shell::frame::Frame) -> Option<El> {
    selected(s)?;
    let [x, y, w, h] = frame.focus_rect(s);
    let area = rune::el().absolute(x, y).size(w, h).fill(s.theme.c.ground).clip_rounded(0.0);
    let status = |words: &str| rune::text(words).font(crate::theme::text::BODY).color(s.theme.c.ink).max_w(w - 32.0).wrap_anywhere();
    if s.ui.view == View::Board3d {
        let content = match &s.bots.preview.rendered {
            Some(Ok(pixels)) => rune::el().size(w, h).pixels_fit(pixels, rune::SurfaceFit::Fit).role("img").label("3D view of the working copy"),
            Some(Err(problem)) => status(problem),
            None => status("Preparing 3D view…"),
        };
        return Some(area.center().child(content));
    }
    let Some((index, document)) = slot(s) else { return Some(area.center().child(status("Opening the working copy…"))); };
    if document.is_empty() {
        let message = if s.ui.view == View::Board { "No board" } else { "No schematic" };
        return Some(area.center().child(rune::text(message).font(crate::theme::text::BODY_MEDIUM).color(s.theme.c.ink_muted)));
    }
    Some(area.child(canvas::slot_scrolling(index, stage::canvases, |s, drag, tx| {
        if let Some((index, _)) = slot(s) { s.canvases[index].drag(drag, tx.clock()); }
    }, stage::scroll, |s, _| !s.bots.preview.edits.is_empty()).key("bots-copy").label("Design copy").focusable(true)))
}

#[test]
fn handing_a_chat_to_another_project_does_not_leave_its_preview_pointing_past_the_canvases() {
    let mut from = crate::shell::layout_tests::runtime(960., 640.);
    let mut to = crate::shell::layout_tests::runtime(960., 640.);
    let s = &mut from.state;
    s.bots.preview.slots = Some(s.canvases.len());
    s.canvases.extend([empty_canvas(), empty_canvas()]);
    crate::shell::workspace::hand_app_to(s, &mut to.state);
    for state in [s, &mut to.state] {
        assert!(state.bots.preview.slots.is_none_or(|start| start + 2 <= state.canvases.len()));
    }
}
