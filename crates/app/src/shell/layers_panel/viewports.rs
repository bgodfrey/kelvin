// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (rebuildViewportsWidget, onViewportChanged, doApplyViewport, SetUserViewports, GetUserViewports, m_viewportMRU): the Viewports choice of the appearance panel, and of pcbnew/pcb_base_edit_frame.cpp (PCB_BASE_EDIT_FRAME::TryBefore: the switcher of the viewports in the order of use).

use kelvin_engine::core::Call;
use kelvin_engine::project::project_file::Viewport2d;
use rune::{Cursor, El, col, el, icon, row, spacer};
use rune_kit::glyphs;
use serde_json::json;

use super::super::chrome::{Cut, icon_button};
use super::super::{BOARD, State, View};
use super::disclosure;
use super::presets::{Switcher, name_row};
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;

fn stored(s: &State) -> Vec<Viewport2d> {
    let mut viewports = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.file.viewports_2d()).unwrap_or_default();
    viewports.sort_by(|a, b| a.name.cmp(&b.name));
    viewports
}

fn write(s: &mut State, viewports: &[Viewport2d]) -> bool {
    let list: Vec<_> = viewports.iter().map(|viewport| json!({ "name": viewport.name, "x": viewport.x, "y": viewport.y, "w": viewport.w, "h": viewport.h })).collect();
    match s.engine_apply(Call { command: "viewports_2d.set".into(), args: json!({ "viewports": list }) }) {
        Ok(_) => true,
        Err(message) => {
            s.say(Kind::Refusal { near: None }, "Viewports", &message);
            false
        }
    }
}

pub fn view_rect(s: &State) -> Option<[f64; 4]> {
    let canvas = &s.canvases[BOARD];
    let size = canvas.viewport();
    if size[0] <= 0.0 || size[1] <= 0.0 {
        return None;
    }
    let (from, to) = (canvas.world_at([0.0, 0.0]), canvas.world_at(size));
    Some([from[0].min(to[0]), from[1].min(to[1]), (from[0] - to[0]).abs(), (from[1] - to[1]).abs()])
}

fn same_view(viewport: &Viewport2d, rect: [f64; 4]) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-3 * (1.0 + a.abs().max(b.abs()));
    near(viewport.x, rect[0]) && near(viewport.y, rect[1]) && near(viewport.w, rect[2]) && near(viewport.h, rect[3])
}

fn use_viewport(s: &mut State, name: &str) {
    s.appearance.viewports.mru.retain(|used| used != name);
    s.appearance.viewports.mru.insert(0, name.to_owned());
}

pub fn mru(s: &State) -> Vec<String> {
    let known = stored(s);
    s.appearance.viewports.mru.iter().filter(|name| known.iter().any(|viewport| &viewport.name == *name)).cloned().collect()
}

pub fn apply(s: &mut State, name: &str) {
    let Some(viewport) = stored(s).into_iter().find(|viewport| viewport.name == name) else { return };
    let [width, height] = s.canvases[BOARD].viewport();
    if viewport.w > 0.0 && viewport.h > 0.0 && width > 0.0 && height > 0.0 {
        let zoom = (width / viewport.w).min(height / viewport.h);
        s.canvases[BOARD].jump_to(([viewport.x + viewport.w / 2.0, viewport.y + viewport.h / 2.0], zoom));
    }
    use_viewport(s, name);
}

pub fn save_current(s: &mut State) {
    let name = s.appearance.viewports.name.text.trim().to_owned();
    let Some([x, y, w, h]) = view_rect(s) else { return };
    if name.is_empty() {
        return;
    }
    let saved = Viewport2d { name: name.clone(), x, y, w, h };
    let mut viewports = stored(s);
    match viewports.iter_mut().find(|viewport| viewport.name == name) {
        Some(existing) => *existing = saved,
        None => viewports.push(saved),
    }
    if write(s, &viewports) {
        s.appearance.viewports.name = rune::TextEdit::new("");
        use_viewport(s, &name);
    }
}

pub fn delete(s: &mut State, name: &str) {
    let mut viewports = stored(s);
    viewports.retain(|viewport| viewport.name != name);
    if write(s, &viewports) {
        s.appearance.viewports.mru.retain(|used| used != name);
    }
}

pub(super) fn current(s: &State) -> Option<String> {
    let rect = view_rect(s)?;
    stored(s).into_iter().find(|viewport| same_view(viewport, rect)).map(|viewport| viewport.name)
}

pub fn open_switcher(s: &mut State) {
    if s.ui.view != View::Board || s.engine.is_none() {
        return;
    }
    if s.appearance.switcher.as_ref().is_some_and(|switcher| switcher.viewports) {
        if let Some(switcher) = s.appearance.switcher.as_mut() {
            switcher.selected = (switcher.selected + 1) % switcher.items.len();
        }
        return;
    }
    let items: Vec<_> = stored(s).into_iter().map(|v| v.name).collect();
    if items.is_empty() {
        return;
    }
    let selected = mru(s).get(1).and_then(|last| items.iter().position(|name| name == last)).unwrap_or(0);
    s.appearance.switcher = Some(Switcher { viewports: true, items, selected });
}

fn viewport_row(s: &State, viewport: &Viewport2d, current: bool) -> El {
    let c = &s.theme.c;
    let applied = viewport.name.clone();
    let removed = viewport.name.clone();
    row().key(format!("viewport-{}", viewport.name))
        .h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .on_press(move |s: &mut State| apply(s, &applied))
        .child(el().w(16.0).children(current.then(|| icon(&glyphs::CHECK, 14.0).color(c.ink))))
        .child(Cut::Middle.text(viewport.name.clone()).font(ty::LABEL).color(c.ink))
        .child(spacer())
        .child(
            icon_button(c, format!("viewport-delete-{}", viewport.name), &glyphs::CLOSE, 24.0, false)
                .help(format!("Delete viewport {}", viewport.name))
                .on_press(move |s: &mut State| delete(s, &removed)),
        )
}

pub fn height(s: &State) -> f32 {
    if s.appearance.viewports.open { (stored(s).len() + 2) as f32 * space::ROW_H } else { space::ROW_H }
}

pub fn section(s: &State) -> El {
    let viewports = stored(s);
    let rect = view_rect(s);
    let open = s.appearance.viewports.open;
    let header = disclosure(s, "viewports", "Viewports", Some(viewports.len()), open, |s| s.appearance.viewports.open = !s.appearance.viewports.open);
    let exists = viewports.iter().any(|viewport| viewport.name == s.appearance.viewports.name.text.trim());
    col().child(header).children(open.then(|| {
        col().key("viewports-body")
            .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
            .children(viewports.iter().map(|viewport| viewport_row(s, viewport, rect.is_some_and(|rect| same_view(viewport, rect)))))
            .child(name_row(s, "viewport", "Viewport name", "Save viewport", &s.appearance.viewports.name, |s| &mut s.appearance.viewports.name, exists, save_current))
    }))
}

pub fn scene(s: &mut State, switcher: bool) {
    s.set_view(View::Board);
    s.ui.layers_open = true;
    s.appearance.viewports.open = true;
    for (name, zoom) in [("Whole board", 1.0), ("Power section", 2.5), ("Connector", 5.0)] {
        let center = s.canvases[BOARD].center;
        let scale = s.canvases[BOARD].points_per_nm * zoom;
        s.canvases[BOARD].jump_to((center, scale));
        s.appearance.viewports.name = rune::TextEdit::new(name);
        save_current(s);
    }
    s.appearance.viewports.name = rune::TextEdit::new("Back side");
    if switcher {
        open_switcher(s);
    }
}
