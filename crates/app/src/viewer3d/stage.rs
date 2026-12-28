// Port of KiCad 10.0.8 3d-viewer/3d_canvas/eda_3d_canvas.cpp (OnMouseWheel, OnMagnify, OnMouseMove, the button
// handlers) and common/gal/hidpi_gl_3D_canvas.cpp (OnMouseMoveCamera, OnMouseWheelCamera): the element of the 3D view.

use rune::{Cursor, Drag, El, MagnifyEvent, Phase, PointerButton, PointerEvent, Tx, WheelEvent, col, el, row, text};

use super::{MARK, Viewer3d};
use crate::shell::chrome::{Weight, button, caps};
use crate::shell::keymap::Action;
use crate::shell::stage::notice;
use crate::shell::workspace::split;
use crate::shell::{State, View};
use crate::theme::{motion, radius, size, space, text as ty};

impl Viewer3d {
    fn native(&self, x: f32, y: f32) -> [i32; 2] {
        [(x * self.scale).round() as i32, (y * self.scale).round() as i32]
    }

    fn sized(&self) -> bool {
        self.built.is_some() && self.camera.window_size[0] > 0 && self.camera.window_size[1] > 0
    }

    pub(super) fn drag(&mut self, drag: &Drag, button: PointerButton) -> bool {
        if !self.sized() {
            return false;
        }
        let native = self.native(drag.x, drag.y);
        let mut clicked = false;
        match drag.phase {
            Phase::Down => {
                self.moving = None;
                self.navigation.stop();
                self.mouse_is_moving = false;
                self.dragging = true;
            }
            Phase::Move => {
                match button {
                    PointerButton::Primary => self.camera.drag(native),
                    _ => self.camera.pan_mouse(native),
                }
                self.mouse_is_moving = true;
            }
            Phase::Up => {
                let rotating = self.mouse_is_moving;
                if button == PointerButton::Middle && !rotating && !drag.cancelled() {
                    self.move_pivot();
                }
                if button == PointerButton::Primary && !drag.cancelled() {
                    let gizmo_clicked = self.click_navigator(native);
                    clicked = !rotating && !gizmo_clicked;
                }
                self.mouse_is_moving = false;
                self.dragging = false;
            }
        }
        self.camera.set_cur_mouse_position(native);
        clicked
    }

    pub(super) fn follow_pointer(&mut self, x: f32, y: f32) -> bool {
        if self.dragging {
            return false;
        }
        let native = self.native(x, y);
        self.camera.set_cur_mouse_position(native);
        true
    }

    fn wheel(&mut self, e: &WheelEvent) -> bool {
        if !self.sized() {
            return false;
        }
        self.camera.set_cur_mouse_position(self.native(e.x, e.y));
        let moved = if !e.precise && (e.mods.shift || e.mods.ctrl) {
            self.navigation.stop();
            let rotation = if e.dy != 0.0 { e.dy } else { e.dx };
            if rotation == 0.0 {
                return false;
            }
            let delta = self.delta_move().copysign(rotation);
            self.camera.pan(if e.mods.shift { [0.0, -delta, 0.0] } else { [delta, 0.0, 0.0] });
            true
        } else {
            self.navigation.wheel(&mut self.camera, self.scale, e)
        };
        if moved {
            self.moving = None;
        }
        moved
    }
}

fn canvas() -> El {
    let slot = rune::effect(MARK)
        .key("viewer3d")
        .h_full()
        .pointer_buttons([PointerButton::Middle])
        .on_drag(|s: &mut State, d: &mut Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                split::focus(s, View::Board3d);
            }
            if s.viewer3d.drag(d, tx.button()) {
                s.pick_3d();
            }
            tx.live_only();
        })
        .on_wheel(|s: &mut State, e: WheelEvent, tx: &mut Tx| {
            let moved = s.viewer3d.wheel(&e);
            tx.live_only();
            moved
        })
        .on_secondary_press(|s: &mut State, at, _| {
            split::focus(s, View::Board3d);
            crate::shell::palette::menu::open(s, [at.x, at.y]);
        })
        .on_pointer_move_local(|s: &mut State, e: PointerEvent, tx: &mut Tx| {
            if s.viewer3d.follow_pointer(e.x, e.y) {
                s.hover_3d();
            }
            tx.live_only();
        })
        .transition(motion::at_once());
    if !cfg!(target_os = "macos") {
        return slot;
    }
    slot.on_smart_magnify(|s: &mut State, _, _, _| {
        if !s.viewer3d.sized() {
            return false;
        }
        split::focus(s, View::Board3d);
        s.viewer3d.fit_screen(false);
        true
    }).on_magnify(|s: &mut State, e: MagnifyEvent, tx: &mut Tx| {
        let viewer = &mut s.viewer3d;
        if viewer.sized() && viewer.navigation.pinch(&mut viewer.camera, viewer.scale, e) {
            viewer.moving = None;
        }
        tx.live_only();
        true
    })
}

fn cancel_button(s: &State) -> El {
    let c = &s.theme.c;
    row().key("viewer3d-cancel")
        .h(space::ROW_H)
        .pl(12.0)
        .pr(5.0)
        .gap(10.0)
        .items_center()
        .radius(radius::ROW)
        .fill(c.ink.alpha(0.06))
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .help("Return to the board")
        .on_press(|s: &mut State| s.run(Action::ClearSelection))
        .child(text("Cancel").font(ty::LABEL_STRONG).color(c.ink))
        .child(caps(c, &s.keymap.caps(Action::ClearSelection)))
}

pub fn stage(s: &State) -> El {
    let viewer = &s.viewer3d;
    let has_board = s.engine.as_ref().is_some_and(|engine| engine.design().board.is_some());
    let content = match (&viewer.built, &viewer.failed) {
        _ if !has_board => notice(s, "viewer3d-notice", "This project has no board".into(), "Switch to Schematic at the top.".into(), false),
        (Some(_), _) => canvas().w_full(),
        (None, Some(message)) => failed(s, message),
        (None, None) => col()
            .key("viewer3d-building")
            .gap(16.0)
            .items_center()
            .child(notice(s, "viewer3d-notice", "Building the 3D view".into(), building_detail(&viewer.stage()), true))
            .child(cancel_button(s)),
    };
    let area = el().key("viewer3d-stage").w_full().h_full().fill(ground(s));
    if viewer.built.is_some() && has_board { area.child(content).children(notes(s, true)).children(super::studio::progress(s)) } else { area.center().child(content) }
}

fn failed(s: &State, message: &str) -> El {
    let detail = if message.ends_with('.') { message.to_owned() } else { format!("{message}.") };
    let k = &s.theme.kit;
    let stopped = s.viewer3d.drawing_error.is_some();
    let report = stopped.then(|| button(k, "viewer3d-report", "Review report", Weight::Secondary).on_press(|s: &mut State| crate::crash::report_3d(s)));
    let reload = button(k, "viewer3d-reload", "Reload 3D view", Weight::Primary).on_press(|s: &mut State| s.start_3d_build(true));
    col()
        .key("viewer3d-failed")
        .gap(space::EDGE)
        .items_center()
        .child(notice(s, "viewer3d-notice", if stopped { "The 3D view stopped".into() } else { "The 3D view was not built".into() }, detail, false))
        .child(row().gap(space::BUTTON_GAP).children(report).child(reload))
}

fn ground(s: &State) -> rune::Color {
    let viewer = &s.viewer3d;
    if viewer.studio_shown() && viewer.built.is_some() { super::look_bar::backdrop(viewer.display_preset()) } else { s.theme.c.ground }
}

pub fn pane(s: &State) -> El {
    let viewer = &s.viewer3d;
    let area = el().key("viewer3d-pane").w_full().h_full().fill(ground(s));
    match (&viewer.built, &viewer.failed) {
        (Some(_), _) => area.child(canvas().w_full()).children(notes(s, false)),
        (None, Some(message)) => area.center().child(failed(s, message)),
        (None, None) => area.center().child(notice(s, "viewer3d-notice", "Building the 3D view".into(), building_detail(&viewer.stage()), true)),
    }
}

fn behind(s: &State) -> El {
    let c = &s.theme.c;
    let busy = s.viewer3d.running.is_some();
    let words = text(if busy { "Updating the 3D view" } else { "The board changed" }).font(ty::LABEL).color(c.ink);
    let reload = (!busy).then(|| crate::shell::chrome::button(&s.theme.kit, "viewer3d-pane-reload", "Reload", crate::shell::chrome::Weight::Secondary).on_press(|s: &mut State| s.start_3d_build(true)));
    let pill = crate::shell::chrome::pill(c).key("viewer3d-pane-behind").px(space::EDGE).gap(space::ROW_PAD).items_center().role("status").child(words).children(reload);
    row().key("viewer3d-pane-status").justify_center().child(pill)
}

fn notes(s: &State, focused: bool) -> Option<El> {
    let viewer = &s.viewer3d;
    let mut rows = Vec::new();
    if !focused && (viewer.stale || viewer.running.is_some()) {
        rows.push(behind(s));
    }
    rows.extend(selected_part(s));
    if focused {
        rows.extend(missing_models(s));
    }
    (!rows.is_empty()).then(|| col().key("viewer3d-notes").pin(Some(0.0), Some(split::pane_top(s)), Some(0.0), None).items_center().gap(space::BUTTON_GAP).children(rows))
}

pub(super) fn part_note(stand_in: Option<&str>, not_found: bool, shows_model: bool) -> Option<String> {
    match (stand_in, not_found, shows_model) {
        (Some(package), true, _) => Some(format!("model not found, showing a generated {package}")),
        (Some(package), false, _) => Some(format!("no 3D model, showing a generated {package}")),
        (None, true, _) => Some("model not found".to_owned()),
        (None, false, false) => Some("no 3D model".to_owned()),
        (None, false, true) => None,
    }
}

fn selected_part(s: &State) -> Option<El> {
    let built = s.viewer3d.built.as_ref()?;
    let mut picked = built.adapter.board.footprints.iter().enumerate().filter(|(_, footprint)| s.selected.contains(&footprint.uuid) && built.adapter.is_footprint_shown(footprint));
    let (index, footprint) = picked.next()?;
    if picked.next().is_some() {
        return None;
    }
    let reference = footprint.reference().to_owned();
    let stand_in = built.stand_ins.iter().find(|part| part.footprint == index).map(|part| part.package.label());
    let not_found = built.missing.iter().any(|(owner, _)| *owner == reference);
    let shows_model = footprint.models.iter().any(|model| model.show && !model.filename.is_empty());
    let note = part_note(stand_in, not_found, shows_model);
    let actionable = note.is_some();
    let c = &s.theme.c;
    let id = footprint.uuid.to_string();
    let words = match &note {
        Some(note) => format!("{reference}, {note}"),
        None => reference.clone(),
    };
    let chip = crate::shell::chrome::pill(c)
        .key("viewer3d-part")
        .px(space::EDGE)
        .gap(space::ROW_PAD)
        .items_center()
        .role("status")
        .label(words)
        .child(el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).fill(if actionable { c.warning } else { c.accent }).a11y_hidden())
        .child(text(reference).font(ty::MONO).color(c.ink))
        .children(note.map(|note| crate::shell::chrome::Cut::Tail.text(note).font(ty::LABEL).color(c.ink_muted).max_w(size::POPOVER_W / 2.0)))
        .children(actionable.then(|| button(&s.theme.kit, "viewer3d-part-model", "Choose model\u{2026}", Weight::Secondary).on_press(move |s: &mut State| s.open_footprint_models(std::slice::from_ref(&id)))));
    Some(row().key("viewer3d-part-row").justify_center().child(chip))
}

fn building_detail(stage: &str) -> String {
    match stage {
        "" => "Large boards take a while.".to_owned(),
        _ if stage.ends_with(['.', '…']) => format!("{stage} Large boards take a while."),
        _ => format!("{stage}. Large boards take a while."),
    }
}

const MISSING_LISTED: usize = 12;

fn missing_models(s: &State) -> Option<El> {
    let built = s.viewer3d.built.as_ref()?;
    let board = &built.adapter.board;
    let shown: Vec<_> = built.stand_ins.iter().filter(|part| built.adapter.is_footprint_shown(&board.footprints[part.footprint])).collect();
    let (title, mut lines) = super::stand_ins::summary(&shown, &built.missing)?;
    if lines.len() > MISSING_LISTED {
        let more = lines.len() - MISSING_LISTED;
        lines.truncate(MISSING_LISTED);
        lines.push(format!("and {more} more"));
    }
    let c = &s.theme.c;
    let marked = s.viewer3d.mark_synthesized;
    let mut pill = crate::shell::chrome::pill(c)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .role("status")
        .label(title.clone())
        .child(el().size(8.0, 8.0).radius(crate::theme::radius::FULL).fill(c.warning))
        .child(text(title).font(ty::LABEL).color(c.ink));
    if !shown.is_empty() {
        let action = if marked { "Press to stop highlighting the synthesized parts." } else { "Press to highlight the synthesized parts." };
        lines.push(action.to_owned());
        pill = pill
            .role("button")
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .focusable(true)
            .on_press(|s: &mut State| s.toggle_synthesized_marks());
        if marked {
            pill = pill.fill(c.active);
        }
    }
    Some(
        row()
            .key("viewer3d-missing")
            .justify_center()
            .gap(space::BUTTON_GAP)
            .child(pill.help(lines.join("\n")))
            .children(super::stock_models::control(s)),
    )
}

pub fn status(s: &State) -> Option<El> {
    let viewer = &s.viewer3d;
    if viewer.building() && viewer.built.is_some() {
        return Some(text("Updating the 3D view").font(ty::LABEL).color(s.theme.c.ink_muted));
    }
    (s.ui.view == View::Board3d).then_some(()).and(viewer.built.as_ref()).map(|_| text("Pad 00  Net 0000000000  Net class 0000000000").live_text(&viewer.hover).font(ty::LABEL).color(s.theme.c.ink))
}
