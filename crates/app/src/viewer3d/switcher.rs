// Port of KiCad 10.0.8 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp (TryBefore: the Ctrl+Tab switcher of the layer presets and the Alt+Tab switcher of the viewports, both in the order of use), common/dialogs/eda_view_switcher.cpp (the popup, advanced by Tab) and 3d-viewer/dialogs/appearance_controls_3D.cpp (m_presetMRU, m_viewportMRU).

use kelvin_engine::project::viewports_3d::viewports_3d;
use rune::{Cursor, El, Key, KeyEvent, Tx, el, row, spacer, text};

use crate::shell::{List, State, View};
use crate::shell::chrome::{glide, hovered, surface};
use crate::theme::{motion, radius, space, text as ty};
use kelvin_engine::pcb::model3d::viewer::board_adapter::{FOLLOW_PCB, FOLLOW_PLOT_SETTINGS};

const WIDTH: f32 = 240.0;

pub struct Switcher {
    pub viewports: bool,
    pub names: Vec<String>,
    pub selected: usize,
}

pub(super) fn preset_label(name: &str) -> &str {
    match name {
        FOLLOW_PCB => "Follow PCB editor",
        FOLLOW_PLOT_SETTINGS => "Follow plot settings",
        other => other,
    }
}

fn in_use_order(used: &[String], known: &[String]) -> Vec<String> {
    let mut order: Vec<String> = used.iter().filter(|name| known.contains(name)).cloned().collect();
    for name in known {
        if !order.contains(name) {
            order.push(name.clone());
        }
    }
    order
}

impl State {
    fn preset_order_3d(&self) -> Vec<String> {
        let mut known = vec![FOLLOW_PCB.to_owned(), FOLLOW_PLOT_SETTINGS.to_owned()];
        known.extend(self.viewer3d.cfg.layer_presets.0.iter().map(|preset| preset.name.clone()));
        in_use_order(&self.viewer3d.preset_mru, &known)
    }

    fn viewport_order_3d(&self) -> Vec<String> {
        let known: Vec<String> = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| viewports_3d(&project.file)).unwrap_or_default().into_iter().map(|viewport| viewport.name).collect();
        in_use_order(&self.viewer3d.viewport_mru, &known)
    }

    pub fn use_preset_3d(&mut self, name: &str) {
        let mut order = self.preset_order_3d();
        order.retain(|known| known != name);
        order.insert(0, name.to_owned());
        self.viewer3d.preset_mru = order;
    }

    pub fn open_switcher_3d(&mut self, viewports: bool) {
        if self.ui.view != View::Board3d {
            return;
        }
        if let Some(switcher) = self.viewer3d.switcher.as_mut().filter(|switcher| switcher.viewports == viewports) {
            switcher.selected = (switcher.selected + 1) % switcher.names.len();
            return;
        }
        let names = if viewports { self.viewport_order_3d() } else { self.preset_order_3d() };
        if names.is_empty() {
            return;
        }
        let selected = 1 % names.len();
        self.viewer3d.switcher = Some(Switcher { viewports, names, selected });
    }

    fn accept_switcher_3d(&mut self) {
        let Some(switcher) = self.viewer3d.switcher.take() else { return };
        let Some(name) = switcher.names.get(switcher.selected).cloned() else { return };
        if switcher.viewports {
            self.apply_viewport_3d(&name);
        } else {
            self.apply_layer_preset_3d(&name);
        }
    }
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(switcher) = s.viewer3d.switcher.as_mut() else { return false };
    tx.instant();
    let count = switcher.names.len();
    match ev.key {
        Key::Escape => s.viewer3d.switcher = None,
        Key::Enter => s.accept_switcher_3d(),
        Key::Tab if !ev.mods.shift => switcher.selected = (switcher.selected + 1) % count,
        Key::Down => switcher.selected = (switcher.selected + 1) % count,
        Key::Tab | Key::Up => switcher.selected = (switcher.selected + count - 1) % count,
        _ => return false,
    }
    true
}

pub fn view(s: &State) -> Option<El> {
    let switcher = s.viewer3d.switcher.as_ref().filter(|_| s.ui.view == View::Board3d)?;
    let c = &s.theme.c;
    let rows = switcher.names.iter().enumerate().map(|(index, name)| {
        let lit = index == switcher.selected;
        let label = if switcher.viewports { name.as_str() } else { preset_label(name) };
        row().key(format!("switcher3d-{index}"))
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .gap(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .fill(if lit { c.active } else { rune::Color::TRANSPARENT })
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("menuitem")
            .label(label.to_owned())
            .on_press(move |s: &mut State| {
                if let Some(switcher) = s.viewer3d.switcher.as_mut() {
                    switcher.selected = index;
                }
                s.accept_switcher_3d();
            })
            .child(text(label.to_owned()).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).color(if lit { c.ink } else { c.ink_muted }).shrink().truncate().help_when_truncated(label.to_owned()))
            .child(spacer())
    });
    let title = if switcher.viewports { "Viewports" } else { "Layer preset" };
    let panel = surface(c)
        .key("switcher3d")
        .w(WIDTH)
        .padding(space::ROW_PAD)
        .role("menu")
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .child(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(title).font(ty::LABEL_STRONG).color(c.ink)).child(spacer()))
        .child(el().h(1.0).mx(space::ROW_PAD).my(4.0).fill(c.rule))
        .child(glide(List::Layers, hovered(s, List::Layers), space::ROW_H, switcher.names.len(), rows, c));
    let frame = crate::shell::frame::Frame::of(s, s.ui.window_size);
    Some(frame.pin_in_focus(s, row().key("switcher3d-row").justify_center().child(panel), Some(crate::shell::workspace::split::pane_top(s)), Some(0.0), None, Some(0.0)))
}
