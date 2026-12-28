// Port of KiCad 10.0.8 pagelayout_editor, the drawing sheet editor: a view of the shell on one `.kicad_wks` file. The design is the engine's
// drawing sheet document; every change goes through its `ds_*` commands.

use crate::shell::feedback::Kind;

mod panel;
mod scene;
mod strip;
pub(crate) mod tools;
pub(crate) mod tree;

use std::path::{Path, PathBuf};

use kelvin_engine::core::{Author, Call, CommandError, Engine, Transaction};
use kelvin_engine::geom::V2;
use kelvin_render::sch::DsHandle;
use rune::{Cx, Drag, El, FileDialogOptions, Phase, TextEdit, Tx, el, row};
use serde_json::{Value, json};

use super::{Action, Opening, SHEET, State, frame, palette, space, titlebar, toasts};
use crate::theme::LayerPalette;
use panel::{Rows, Tab};

const DRAG_SLOP: f32 = 4.0;
const HIT_SLOP_POINTS: f64 = 4.0;
const NARROW: f64 = 1200.0;
const MIN_PAGE: f64 = 360.0;

pub struct Editor {
    pub path: PathBuf,
    pub handles: Vec<DsHandle>,
    pub page: V2,
    pub selected: Vec<usize>,
    pub tab: Tab,
    pub rows: [Rows; 3],
    pub tree: Vec<tree::TreeRow>,
    pub tree_open: bool,
    pub inspector_open: bool,
    pub open_choice: Option<(Tab, usize)>,
    pub failure: Option<(Tab, String, String)>,
    pub laid_out: bool,
    pub edit_mode: bool,
    pub append_path: TextEdit,
    pub tools: tools::Tools,
    pub save_as_requested: bool,
}

pub fn open(s: &mut State, path: &Path) -> Result<(), String> {
    let engine = Engine::open(path).map_err(|error| error.to_string())?;
    install(s, engine, path);
    Ok(())
}

pub fn open_new(s: &mut State) {
    install(s, Engine::new_drawing_sheet(), Path::new(""));
}

fn install(s: &mut State, engine: Engine, path: &Path) {
    s.agents_forget_project();
    s.doc.project = engine.design().drawing_sheet_doc().path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    s.engine = Some(engine);
    s.ds = Some(Box::new(Editor {
        path: path.to_path_buf(),
        handles: Vec::new(),
        page: V2::ZERO,
        selected: Vec::new(),
        tab: Tab::Item,
        rows: Default::default(),
        tree: Vec::new(),
        tree_open: true,
        inspector_open: true,
        open_choice: None,
        failure: None,
        laid_out: false,
        edit_mode: false,
        append_path: TextEdit::new(""),
        tools: tools::Tools::new(),
        save_as_requested: false,
    }));
    s.opening = Opening::Ready;
    let theme = s.ui.pl_editor.base.params.appearance_color_theme.clone();
    match theme.as_str() {
        "_builtin_classic" => s.ui.layer_colors = LayerPalette::KiCadClassic,
        "_builtin_default" => {}
        file => {
            s.choose_theme_file(file);
        }
    }
    rebuild(s);
    auto_layout(s);
}

fn engine(s: &State) -> &Engine {
    s.engine.as_ref().expect("the drawing sheet editor holds an engine")
}

fn editor(s: &mut State) -> &mut Editor {
    s.ds.as_mut().expect("the drawing sheet editor is open")
}

fn auto_layout(s: &mut State) {
    let width = s.canvases[SHEET].viewport()[0];
    if width <= 0.0 || editor(s).laid_out {
        return;
    }
    editor(s).laid_out = true;
    if width < NARROW {
        editor(s).tree_open = false;
    }
    fit(s, false);
}

fn rebuild(s: &mut State) {
    let built = scene::build(s);
    s.canvases[SHEET].scene = built.scene;
    let count = engine(s).design().drawing_sheet_doc().state.sheet.items.len();
    let ed = editor(s);
    ed.handles = built.handles;
    ed.page = built.page_size;
    ed.selected.retain(|&i| i < count);
    ed.tools.reset_scene(built.layers);
    refresh_panels(s);
}

fn refresh_panels(s: &mut State) {
    let selected = editor(s).selected.clone();
    let engine = engine(s);
    let tree = tree::rows(engine);
    let item = match selected.as_slice() {
        [index] => Some((*index, panel::item_rows(engine, *index))),
        _ => None,
    };
    let (settings, preview) = (panel::settings_rows(engine), panel::preview_rows(engine));
    let units = s.doc.cursor.units.eda();
    let ed = editor(s);
    ed.tree = tree;
    match item {
        Some((index, rows)) => ed.rows[Tab::Item as usize].sync(Some(index), rows, units),
        None => ed.rows[Tab::Item as usize] = Rows::default(),
    }
    ed.rows[Tab::Options as usize].sync(None, settings, units);
    ed.rows[Tab::Page as usize].sync(None, preview, units);
    ed.failure = None;
    ed.open_choice = None;
    ed.tools.dirty = true;
    scene::emphasize(s);
}

fn select(s: &mut State, selected: Vec<usize>) {
    editor(s).selected = selected;
    editor(s).tab = Tab::Item;
    refresh_panels(s);
}

fn pick(s: &mut State, index: usize, additive: bool) {
    let mut selected = if additive { editor(s).selected.clone() } else { Vec::new() };
    match selected.iter().position(|&i| i == index) {
        Some(at) if additive => {
            selected.remove(at);
        }
        _ => selected.push(index),
    }
    select(s, selected);
    zoom_selection(s);
}

fn show_page(s: &mut State) {
    let ed = editor(s);
    ed.tab = Tab::Page;
    ed.inspector_open = true;
}

fn apply(s: &mut State, calls: Vec<Call>, row: Option<(Tab, &str)>) -> bool {
    apply_as(s, None, calls, row)
}

fn apply_as(s: &mut State, label: Option<&str>, calls: Vec<Call>, row: Option<(Tab, &str)>) -> bool {
    let Some(engine) = s.engine.as_mut() else { return false };
    let result = match label {
        Some(label) => engine.apply(Transaction { label: label.to_owned(), author: Author::Human, calls }),
        None => engine.apply_batch(&calls),
    };
    match result {
        Ok(applied) if applied.diff.is_empty() => {
            refresh_panels(s);
            false
        }
        Ok(applied) => {
            s.doc.dirty = true;
            s.say(Kind::HiddenEdit { undo: true }, applied.description, "The drawing sheet changed.");
            rebuild(s);
            true
        }
        Err(error) => {
            let message = match error.error {
                CommandError::PropertyOutOfRange { reason, .. } => reason,
                other => other.to_string(),
            };
            match row {
                Some((tab, name)) => editor(s).failure = Some((tab, name.to_owned(), message)),
                None => s.say(Kind::Refusal { near: None }, "Not done", message),
            }
            false
        }
    }
}

fn call(command: &str, args: Value) -> Call {
    Call { command: command.into(), args }
}

fn history(s: &mut State, redo: bool) {
    let Some(engine) = s.engine.as_mut() else { return };
    let applied = if redo { engine.redo() } else { engine.undo() };
    match applied {
        Some(applied) => {
            s.doc.dirty = true;
            s.ui.toasts.retain(|t| !t.undo);
            s.say_history(redo, Ok(applied.description));
            rebuild(s);
        }
        None => {}
    }
}

fn delete_selection(s: &mut State) {
    let selected = editor(s).selected.clone();
    if selected.is_empty() {
        return;
    }
    editor(s).selected.clear();
    apply(s, vec![call("ds_item.delete", json!({ "indexes": selected }))], None);
}

fn tree_squeezed(s: &State) -> bool {
    let Some(ed) = &s.ds else { return false };
    let sides = f64::from(tree::WIDTH + panel::WIDTH + 3.0 * space::EDGE);
    s.ui.panels && ed.tree_open && ed.inspector_open && f64::from(s.ui.window_size[0]) - sides < MIN_PAGE
}

fn tree_shown(s: &State) -> bool {
    s.ds.as_ref().is_some_and(|ed| ed.tree_open) && !tree_squeezed(s)
}

fn insets(s: &State) -> [f64; 4] {
    let edge = f64::from(space::EDGE);
    let [_, fit_top, _, fit_bottom] = frame::fit_margins();
    let (top, bottom) = (f64::from(fit_top), f64::from(fit_bottom.max(frame::ABOVE_PALETTE)));
    let Some(ed) = &s.ds else { return [0.0, top, 0.0, bottom] };
    if !s.ui.panels {
        return [0.0, top, 0.0, bottom];
    }
    let side = |open: bool, width: f32| if open { edge + f64::from(width) } else { 0.0 };
    [side(tree_shown(s), tree::WIDTH), top, side(ed.inspector_open, panel::WIDTH), bottom]
}

fn frame(s: &mut State, lo: V2, hi: V2, animate: bool) {
    let insets = insets(s);
    let canvas = &mut s.canvases[SHEET];
    if animate && canvas.viewport()[0] > 0.0 {
        let target = canvas.framing(lo, hi, insets);
        canvas.fly_to(target, crate::theme::motion::SLOW.into());
    } else {
        canvas.fit(lo, hi, insets);
    }
}

fn fit(s: &mut State, animate: bool) {
    let page = editor(s).page;
    frame(s, V2::ZERO, page, animate);
}

fn zoom_selection(s: &mut State) {
    let ed = s.ds.as_ref().expect("the drawing sheet editor is open");
    let scene = &s.canvases[SHEET].scene;
    let bounds = ed
        .handles
        .iter()
        .filter(|h| ed.selected.contains(&h.item))
        .filter_map(|h| scene.bounds(h.handle))
        .reduce(|(a0, a1), (b0, b1)| (V2::new(a0.x.min(b0.x), a0.y.min(b0.y)), V2::new(a1.x.max(b1.x), a1.y.max(b1.y))));
    match bounds {
        Some((lo, hi)) if hi.x > lo.x || hi.y > lo.y => frame(s, lo, hi, true),
        _ => fit(s, true),
    }
}

pub fn run(s: &mut State, action: Action) -> bool {
    match action {
        Action::Undo if tools::undo_pending(s) => {}
        Action::Undo => history(s, false),
        Action::Redo => {
            tools::stop(s);
            history(s, true);
        }
        Action::Save => save(s),
        Action::SaveAs => editor(s).save_as_requested = true,
        Action::Delete => {
            tools::stop(s);
            delete_selection(s);
        }
        Action::SelectAll => {
            let count = engine(s).design().drawing_sheet_doc().state.sheet.items.len();
            select(s, (0..count).collect());
        }
        Action::ClearSelection if tools::cancel(s) => {}
        Action::ClearSelection => select(s, Vec::new()),
        Action::GridNext | Action::GridPrev => tools::step_grid(s, action == Action::GridNext),
        Action::DsMove => tools::start_move(s),
        _ if tools::Kind::of(action).is_some() => tools::start(s, tools::Kind::of(action).expect("the guard found the kind")),
        Action::ZoomFit => fit(s, true),
        Action::ZoomSelection => zoom_selection(s),
        Action::CycleLayerColors => {
            let all = s.layer_palettes();
            let at = all.iter().position(|&p| p == s.ui.layer_colors).unwrap_or(0);
            set_palette(s, all[(at + 1) % all.len()]);
        }
        Action::ToggleInspector => editor(s).inspector_open = !editor(s).inspector_open,
        Action::DsInspector if tree_squeezed(s) => {
            let ed = editor(s);
            ed.inspector_open = false;
            ed.tree_open = true;
        }
        Action::DsInspector => editor(s).tree_open = !editor(s).tree_open,
        Action::DsPreviewSettings => {
            let ed = editor(s);
            ed.inspector_open = true;
            ed.tab = Tab::Page;
        }
        Action::DsNormalMode | Action::DsEditMode => set_edit_mode(s, action == Action::DsEditMode),
        Action::DsAppend => {
            let ed = editor(s);
            ed.inspector_open = true;
            ed.tab = Tab::Options;
        }
        Action::ToggleHierarchy | Action::ToggleLayers | Action::ToggleChecks | Action::RunErc | Action::ViewBoard | Action::ViewSchematic => {}
        _ => return false,
    }
    true
}

fn set_palette(s: &mut State, palette: LayerPalette) {
    s.ui.layer_colors = palette;
    rebuild(s);
}

fn set_theme(s: &mut State, choice: &crate::shell::layers_panel::colors::ThemeChoice) {
    match &choice.file {
        Some(file) => {
            s.choose_theme_file(file);
            rebuild(s);
        }
        None => set_palette(s, choice.palette),
    }
}

fn set_edit_mode(s: &mut State, on: bool) {
    editor(s).edit_mode = on;
    rebuild(s);
}

fn append_sheet(s: &mut State) {
    let path = editor(s).append_path.text.trim().to_owned();
    if path.is_empty() {
        return;
    }
    if apply(s, vec![call("ds_sheet.append", json!({ "file": path }))], None) {
        editor(s).append_path = TextEdit::new("");
    }
}

pub fn take_save_as(s: &mut State, tx: &mut Tx) -> bool {
    let Some(ed) = s.ds.as_mut().filter(|ed| ed.save_as_requested) else { return false };
    ed.save_as_requested = false;
    let file = engine(s).design().drawing_sheet_doc().path.clone();
    let options = FileDialogOptions {
        title: "Save Drawing Sheet File As".into(),
        directory: file.parent().filter(|dir| !dir.as_os_str().is_empty()).map(Path::to_path_buf),
        file_name: Some(file.file_name().map_or_else(|| "untitled.kicad_wks".to_owned(), |name| name.to_string_lossy().into_owned())),
        ..FileDialogOptions::default()
    }
    .filter("Drawing sheet files", &["kicad_wks"]);
    tx.save_file(options, |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            save_as(s, &path);
        }
    });
    true
}

pub fn save_as(s: &mut State, path: &Path) {
    let path = path.with_extension("kicad_wks");
    let Some(engine) = s.engine.as_mut() else { return };
    match engine.save_drawing_sheet_as(&path) {
        Ok(_) => {
            s.doc.project = path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            s.doc.dirty = false;
            editor(s).path = path.clone();
            s.say(Kind::Saved, "Saved", path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()));
        }
        Err(error) => s.say(Kind::SaveFailed, "Not saved", error.to_string()),
    }
}

fn save(s: &mut State) {
    if engine(s).design().drawing_sheet_doc().path.as_os_str().is_empty() {
        editor(s).save_as_requested = true;
        return;
    }
    let Some(engine) = s.engine.as_mut() else { return };
    match engine.save() {
        Ok(files) if files.is_empty() => s.say(Kind::Info, "Nothing to save", "The drawing sheet did not change since the last save."),
        Ok(files) => {
            let names: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
            s.say(Kind::Saved, "Saved", names.join(", "));
            s.doc.dirty = false;
        }
        Err(error) => s.say(Kind::SaveFailed, "Not saved", error.to_string()),
    }
}

pub fn scene(s: &mut State, name: &str) {
    if s.ds.is_none() {
        eprintln!("kelvin: scene set-up drawing-sheet {name}: no drawing sheet editor is open");
        return;
    }
    let first = |s: &State, kind: &str| s.ds.as_ref().and_then(|ed| ed.tree.iter().find(|r| r.kind == kind).and_then(|r| r.index));
    match name {
        "page" => {
            run(s, Action::DsPreviewSettings);
        }
        "options" => editor(s).tab = Tab::Options,
        "keywords" => {
            run(s, Action::DsEditMode);
            run(s, Action::DsPreviewSettings);
        }
        "append" => {
            run(s, Action::DsAppend);
            editor(s).append_path = TextEdit::new("xtask/fixtures/drawing-sheet/items.kicad_wks");
        }
        "all" => {
            run(s, Action::SelectAll);
        }
        "palette" => {
            run(s, Action::CycleLayerColors);
        }
        "user-theme" => {
            use kelvin_engine::settings::color4d::Color4d;
            use kelvin_engine::settings::layer_ids::{LAYER_SCHEMATIC_BACKGROUND, LAYER_SCHEMATIC_DRAWINGSHEET, LAYER_SCHEMATIC_PAGE_LIMITS};
            let color = |r: f64, g: f64, b: f64| Color4d { r, g, b, a: 1.0, m_text: None };
            s.ui.user_theme = Some(std::sync::Arc::new(std::collections::HashMap::from([
                (LAYER_SCHEMATIC_BACKGROUND, color(0.96, 0.93, 0.84)),
                (LAYER_SCHEMATIC_DRAWINGSHEET, color(0.35, 0.16, 0.12)),
                (LAYER_SCHEMATIC_PAGE_LIMITS, color(0.7, 0.5, 0.2)),
            ])));
            set_palette(s, LayerPalette::User);
            run(s, Action::DsPreviewSettings);
        }
        "empty" => {
            let count = engine(s).design().drawing_sheet_doc().state.sheet.items.len();
            if count == 0 {
                eprintln!("kelvin: scene set-up drawing-sheet {name}: the sheet holds no item to delete");
            }
            select(s, (0..count).collect());
            delete_selection(s);
        }
        "error" => {
            if let Some(index) = first(s, "Line") {
                select(s, vec![index]);
                panel::type_into(s, Tab::Item, "line_width", "11");
            } else {
                eprintln!("kelvin: scene set-up drawing-sheet {name}: no Line item in the sheet");
            }
        }
        "choice" => {
            if let Some(index) = first(s, "Text") {
                select(s, vec![index]);
                panel::open_choice(s, Tab::Item, "h_justify");
            } else {
                eprintln!("kelvin: scene set-up drawing-sheet {name}: no Text item in the sheet");
            }
        }
        kind => {
            if let Some(index) = first(s, kind) {
                select(s, vec![index]);
            } else {
                eprintln!("kelvin: scene set-up drawing-sheet {name}: no {kind} item in the sheet");
            }
        }
    }
}

pub fn window_title(project: &str, dirty: bool) -> String {
    let name = if project.is_empty() { "[no drawing sheet loaded]" } else { project };
    format!("{}{name} \u{2014} Drawing Sheet Editor", if dirty { "*" } else { "" })
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    s.ui.now = now;
    tx.set_title(window_title(&s.doc.project, s.doc.dirty));
    let toasts_expired = toasts::expire(&mut s.ui.toasts, now);
    auto_layout(s);
    let blurred = !crate::shell::text_menu_keeps_focus(s) && panel::commit_blurred(s);
    let tracked = tools::track(s);
    let canvas = &s.canvases[SHEET];
    let cursor = match s.ui.pointer {
        Some(p) => {
            let [wx, wy] = canvas.world_at(p.map(f64::from));
            let units = s.doc.cursor.units;
            let coordinate = |v: f64| crate::shell::model::length((v * 100.0).round() as i64, units).0;
            format!("X {}  Y {}  {}", coordinate(wx), coordinate(wy), units.short_name())
        }
        None => String::new(),
    };
    s.cursor.set(cursor);
    let one_to_one = 96.0 / 25.4e6 * 100.0;
    let zoom = format!("{:.0}%", canvas.points_per_nm / one_to_one * 100.0);
    s.zoom.set(zoom);
    blurred || tracked || toasts_expired
}

fn world(s: &State, [point_x, point_y]: [f32; 2]) -> V2 {
    let [wx, wy] = s.canvases[SHEET].world_at([f64::from(point_x), f64::from(point_y)]);
    V2::new(wx.round() as i32, wy.round() as i32)
}

fn item_at(s: &State, point: [f32; 2]) -> Option<usize> {
    let ed = s.ds.as_ref()?;
    let slop = (HIT_SLOP_POINTS / s.canvases[SHEET].points_per_nm).round() as i32;
    let hits = s.canvases[SHEET].scene.hit_test(world(s, point), slop);
    hits.iter().rev().find_map(|(hit, _)| ed.handles.iter().find(|h| h.handle == *hit && h.index == 0).map(|h| h.item))
}

fn items_in(s: &State, a: [f32; 2], b: [f32; 2], touching: bool) -> Vec<usize> {
    let Some(ed) = s.ds.as_ref() else { return Vec::new() };
    let (a, b) = (world(s, a), world(s, b));
    let (lo, hi) = (V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)));
    let mut found: Vec<usize> = Vec::new();
    for handle in ed.handles.iter().filter(|h| h.index == 0) {
        let Some((min, max)) = s.canvases[SHEET].scene.bounds(handle.handle) else { continue };
        let inside = min.x >= lo.x && min.y >= lo.y && max.x <= hi.x && max.y <= hi.y;
        let overlaps = min.x <= hi.x && max.x >= lo.x && min.y <= hi.y && max.y >= lo.y;
        if (inside || touching && overlaps) && !found.contains(&handle.item) {
            found.push(handle.item);
        }
    }
    found
}

fn primary(s: &mut State, d: &Drag, tx: &mut Tx) {
    if tools::primary(s, d, tx) {
        return;
    }
    match d.phase {
        Phase::Down => {
            s.ui.marquee = None;
            tx.live_only();
        }
        Phase::Move if s.ui.marquee.is_some() || d.dx.hypot(d.dy) > DRAG_SLOP => s.ui.marquee = Some([d.start_x, d.start_y, d.x, d.y]),
        Phase::Move => tx.live_only(),
        Phase::Up => {
            let marquee = s.ui.marquee.take();
            if d.cancelled() {
                return;
            }
            let additive = tx.mods().shift;
            let found = match marquee {
                Some(rect) => items_in(s, [rect[0], rect[1]], [rect[2], rect[3]], rect[2] < rect[0]),
                None => item_at(s, [d.x, d.y]).into_iter().collect(),
            };
            let mut selected = if additive { editor(s).selected.clone() } else { Vec::new() };
            for item in found {
                match selected.iter().position(|&i| i == item) {
                    Some(at) if additive => {
                        selected.remove(at);
                    }
                    Some(_) => {}
                    None => selected.push(item),
                }
            }
            select(s, selected);
        }
    }
}

fn marquee(s: &State, rect: [f32; 4]) -> El {
    let c = &s.theme.c;
    let touching = rect[2] < rect[0];
    el().key("marquee")
        .pin(Some(rect[0].min(rect[2])), Some(rect[1].min(rect[3])), None, None)
        .size((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs())
        .radius(crate::theme::radius::INSET / 2.0)
        .fill(c.accent.alpha(if touching { 0.04 } else { 0.08 }))
        .border(1.0, c.accent.alpha(if touching { 0.5 } else { 0.9 }))
}


pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    crate::theme::motion::set_reduced(cx.is_reduced_motion());
    cx.help_look(crate::theme::help_look(&s.theme));
    let [window_w, window_h] = cx.layout_size("shell").unwrap_or([1280.0, 900.0]);
    let e = space::EDGE;
    let bottom = space::STATUS_H + e;
    let area = el()
        .key("canvas")
        .pin(Some(0.0), Some(frame::BAR_H), Some(0.0), Some(space::STATUS_H))
        .fill(s.theme.c.ground)
        .clip_rounded(0.0)
        .child(scene::stage(primary, tools::cursor(s)))
        .children(tools::grid_overlay(s))
        .children(tools::cursor_overlay(s))
        .children(s.ui.marquee.map(|m| marquee(s, m)));
    let mut root = el().key("shell").w_full().h_full().fill(s.theme.c.ground).accepts_files(crate::shell::os_open::accepts_drop).on_drop_files(|s: &mut State, files, _| s.dropped_files(files)).child(area);
    root = root.child(titlebar::plain(s, cx, panel::title(s), s.doc.dirty));
    if s.ui.panels {
        let room = window_h - frame::CANVAS_TOP - bottom;
        let [page_left, _, page_right, _] = insets(s);
        root = root
            .child(
                row().key("ds-tools-row")
                    .pin(Some(page_left as f32), None, Some(page_right as f32), Some(space::STATUS_H + frame::PALETTE_BOTTOM))
                    .justify_center()
                    .child(strip::view(s)),
            )
            .children(tree::view(s, room).map(|t| t.pin(Some(e), Some(frame::CANVAS_TOP), None, None)))
            .children(panel::view(s, room - toasts::RESERVE).map(|p| p.pin(None, Some(frame::CANVAS_TOP), Some(e), None)));
    }
    root.child(toasts::view(s).pin(None, None, Some(e), Some(bottom + 12.0 - e)))
        .child(panel::status(s).pin(Some(0.0), None, Some(0.0), Some(0.0)))
        .children(s.calculator.as_ref().map(|calculator| crate::calculator::view(s, calculator, cx.layout_size("shell").unwrap_or([1280.0, window_h]))))
        .children(s.whats_new_card({
            let left = if s.ui.panels { e + tree::WIDTH } else { 0.0 };
            [left, frame::BAR_H, (window_w - left).max(0.0), window_h - frame::BAR_H - space::STATUS_H]
        }))
        .children(s.ui.palette_open.then(|| palette::view(s, window_h)))
        .children(palette::menu::view(s, [window_w, window_h], s.palette.menu.as_ref().and_then(|menu| menu.anchor).and_then(|key| cx.layout(key))))
}
