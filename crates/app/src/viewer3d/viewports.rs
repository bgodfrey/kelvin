// Port of KiCad 10.0.8 3d-viewer/dialogs/appearance_controls_3D.cpp (rebuildViewportsWidget, onViewportChanged,
// onUpdateViewportsCb, doApplyViewport, SetUserViewports, GetUserViewports): the Viewports choice of the appearance manager.

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::project::viewports_3d::{Viewport3d, viewports_3d};
use rune::{Cursor, El, col, row, spacer, text};
use rune_kit::{RadioItem, glyphs};
use serde_json::json;

use crate::shell::State;
use crate::shell::chrome::icon_button;
use crate::shell::layers_panel::disclosure;
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;
use super::named_save::{NamedSave, save_row};

static VIEWPORT: NamedSave = NamedSave {
    key: "viewport3d",
    noun: "viewport",
    label: "Viewport name",
    save: State::save_viewport_3d,
    edit: |s| &mut s.viewer3d.viewport_name,
    caption: |caption, _| caption,
};

fn stored(engine: Option<&Engine>) -> Vec<Viewport3d> {
    engine.and_then(|engine| engine.project.as_ref()).map(|project| viewports_3d(&project.file)).unwrap_or_default()
}

impl State {
    fn write_viewports_3d(&mut self, viewports: &[Viewport3d]) -> bool {
        let call = Call { command: "viewports_3d.set".into(), args: json!({ "viewports": viewports.iter().map(Viewport3d::to_json).collect::<Vec<_>>() }) };
        match self.engine_apply(call) {
            Ok(_) => true,
            Err(message) => {
                self.say(Kind::Refusal { near: None }, "3D viewports", &message);
                false
            }
        }
    }

    pub fn save_viewport_3d(&mut self) {
        let name = self.viewer3d.viewport_name.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let mut viewports = stored(self.engine.as_ref());
        let matrix = self.viewer3d.camera.view_matrix;
        match viewports.iter_mut().find(|viewport| viewport.name == name) {
            Some(viewport) => viewport.matrix = matrix,
            None => viewports.push(Viewport3d { name: name.clone(), matrix }),
        }
        if self.write_viewports_3d(&viewports) {
            self.viewer3d.viewport_name = rune::TextEdit::new("");
            self.viewer3d.use_viewport(&name);
        }
    }

    pub fn apply_viewport_3d(&mut self, name: &str) {
        let Some(viewport) = stored(self.engine.as_ref()).into_iter().find(|viewport| viewport.name == name) else { return };
        self.viewer3d.apply_matrix(viewport.matrix);
        self.viewer3d.use_viewport(name);
    }

    pub fn delete_viewport_3d(&mut self, name: &str) {
        let mut viewports = stored(self.engine.as_ref());
        viewports.retain(|viewport| viewport.name != name);
        if self.write_viewports_3d(&viewports) {
            self.viewer3d.viewport_mru.retain(|used| used != name);
        }
    }
}

impl super::Viewer3d {
    pub fn apply_matrix(&mut self, matrix: [[f32; 4]; 4]) {
        self.moving = None;
        self.camera.set_view_matrix(matrix);
    }

    fn use_viewport(&mut self, name: &str) {
        self.viewport_mru.retain(|used| used != name);
        self.viewport_mru.insert(0, name.to_owned());
    }
}

fn same_view(stored: &[[f32; 4]; 4], camera: &[[f32; 4]; 4]) -> bool {
    stored.iter().flatten().zip(camera.iter().flatten()).all(|(a, b)| (a - b).abs() <= 1e-4 * (1.0 + a.abs()))
}

fn viewport_row(s: &State, viewport: &Viewport3d, current: bool) -> El {
    let c = &s.theme.c;
    let name = viewport.name.clone();
    let applied = name.clone();
    let chosen = name.clone();
    let removed = name.clone();
    row().key(format!("viewport3d-{name}"))
        .h(space::ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .on_press(move |s: &mut State| s.apply_viewport_3d(&applied))
        .child(RadioItem::new(name.clone(), current).on_select(move |s: &mut State| s.apply_viewport_3d(&chosen)).build(&s.theme.kit).key(format!("viewport3d-{name}-box")))
        .child(spacer())
        .child(
            icon_button(c, format!("viewport3d-delete-{name}"), &glyphs::CLOSE, 24.0, false)
                .help(format!("Delete viewport {name}"))
                .on_press(move |s: &mut State| s.delete_viewport_3d(&removed)),
        )
}

pub fn section(s: &State) -> El {
    let viewports = stored(s.engine.as_ref());
    let matrix = s.viewer3d.camera.view_matrix;
    let current = viewports.iter().find(|viewport| same_view(&viewport.matrix, &matrix)).map(|viewport| viewport.name.as_str());
    let open = s.viewer3d.viewports_open;
    let header = disclosure(s, "viewports3d", "Viewports", None, open, |s| s.viewer3d.viewports_open = !s.viewer3d.viewports_open);
    let value = row().px(8.0).pb(2.0).child(text(current.unwrap_or("Custom").to_owned()).font(ty::LABEL).color(s.theme.c.ink_muted));
    col().child(header)
        .children((!open).then_some(value))
        .children(open.then(|| {
            col().key("viewports3d-body")
                .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
                .children(viewports.iter().map(|viewport| viewport_row(s, viewport, current == Some(viewport.name.as_str()))))
                .child(save_row(&s.theme.c, &s.viewer3d.viewport_name, |name| viewports.iter().any(|viewport| viewport.name == name), &VIEWPORT))
        }))
}
