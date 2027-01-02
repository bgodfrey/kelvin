use kelvin_engine::pcb::board::Board;
use rune::{El, col, row};

use crate::shell::model::{LayerId, LayerRow, stackup_rank};
use crate::shell::pcb::visible_layers;
use crate::shell::tools::Active;
use crate::shell::layers_panel::{self, Appearance, appearance::Tab};
use crate::shell::{FOOTPRINT, State, View};
use crate::theme::{space, step};

impl State {
    pub fn shown_appearance(&self) -> &Appearance {
        if self.ui.view == View::Footprint { &self.footprint_editor.appearance } else { &self.appearance }
    }

    pub fn shown_appearance_mut(&mut self) -> &mut Appearance {
        if self.ui.view == View::Footprint { &mut self.footprint_editor.appearance } else { &mut self.appearance }
    }

    pub fn show_shown_appearance(&mut self) {
        if self.ui.view != View::Footprint {
            self.show_appearance();
            return;
        }
        self.withdraw_typed_place();
        let fe = &mut self.footprint_editor;
        let a = &fe.appearance;
        let (Some(pcb), Some(board)) = (fe.pcb.as_mut(), fe.board.as_ref()) else { return };
        pcb.appear(&mut self.canvases[FOOTPRINT].scene, board, &a.hidden, a.opacities(), a.high_contrast, 1.0 - self.ui.common.appearance_hicontrast_dimming_factor);
    }

    pub fn flip_shown(&mut self) {
        if self.ui.view != View::Footprint {
            self.flip_board();
            return;
        }
        self.withdraw_typed_place();
        let fe = &mut self.footprint_editor;
        let (Some(pcb), Some(board)) = (fe.pcb.as_mut(), fe.board.as_ref()) else { return };
        fe.appearance.flipped = !fe.appearance.flipped;
        let canvas = &mut self.canvases[FOOTPRINT];
        pcb.flip(&mut canvas.scene, board, fe.appearance.flipped);
        canvas.flip_view();
        if let Some(Active::Measure(m)) = &mut self.tools.active {
            m.flip_view();
        }
    }

    pub fn shown_layers(&self) -> &[LayerRow] {
        if self.ui.view == View::Footprint { &self.footprint_editor.layers } else { &self.doc.layers }
    }

    pub fn shown_layers_mut(&mut self) -> &mut Vec<LayerRow> {
        if self.ui.view == View::Footprint { &mut self.footprint_editor.layers } else { &mut self.doc.layers }
    }

    pub fn shown_stackup(&self) -> usize {
        if self.ui.view == View::Footprint { self.footprint_editor.layers.iter().filter(|layer| stackup_rank(layer.id).0 == 0).count() } else { self.doc.stackup }
    }

    pub fn shown_layer(&self, id: LayerId) -> Option<&LayerRow> {
        self.shown_layers().iter().find(|layer| layer.id == id)
    }

    pub fn active_layer(&self) -> LayerId {
        if self.ui.view == View::Footprint { self.footprint_editor.active_layer } else { self.doc.active_layer }
    }

    pub fn set_active_layer(&mut self, id: LayerId) {
        if self.ui.view == View::Footprint {
            self.footprint_editor.active_layer = id;
        } else {
            self.doc.active_layer = id;
        }
    }

    pub fn redraw_layers(&mut self) {
        if self.ui.view != View::Footprint {
            self.show_layers();
            return;
        }
        self.withdraw_typed_place();
        let palette = self.footprint_palette().board(self.theme.c.appearance);
        let theme = self.footprint_board_theme();
        let layers = visible_layers(&self.footprint_editor.layers);
        let active = i32::from(self.footprint_editor.active_layer.0);
        let fe = &mut self.footprint_editor;
        let (Some(pcb), Some(board)) = (fe.pcb.as_mut(), fe.board.as_ref()) else { return };
        pcb.show(&mut self.canvases[FOOTPRINT].scene, board, layers, active, palette, theme);
        self.read_footprint_alphas();
    }

    pub fn read_footprint_alphas(&mut self) {
        let fe = &mut self.footprint_editor;
        let Some(pcb) = fe.pcb.as_ref() else { return };
        for row in &mut fe.layers {
            row.opacity = (pcb.layer_color(i32::from(row.id.0)).a * 100.0).round() as u8;
        }
    }

    pub fn layer_changed(&mut self) {
        if matches!(self.tools.active, Some(Active::Draw(_)))
        {
            let active = self.active_layer();
            if let Some(row) = self.shown_layers_mut().iter_mut().find(|row| row.id == active) {
                row.visible = true;
            }
        }
        self.redraw_layers();
    }

    pub(crate) fn copper(&self) -> Vec<LayerId> {
        self.shown_layers().iter().map(|l| l.id).filter(|id| id.is_copper()).collect()
    }

    pub(crate) fn step_layer(&mut self, delta: isize) {
        let copper = self.copper();
        if copper.is_empty() {
            return;
        }
        let i = copper.iter().position(|&l| l == self.active_layer()).unwrap_or(0) as isize;
        self.set_active_layer(copper[(i + delta).rem_euclid(copper.len() as isize) as usize]);
    }
}

pub(super) fn rows(board: &Board, before: &[LayerRow], bits: Option<u128>) -> Vec<LayerRow> {
    let mut rows: Vec<LayerRow> = board
        .enabled_layers
        .ui_order()
        .into_iter()
        .map(|layer| {
            let id = LayerId(layer.0 as u8);
            let name = board.layer_name(layer);
            let visible = before.iter().find(|row| row.id == id).map_or_else(|| bits.is_none_or(|bits| bits >> id.0 & 1 == 1), |row| row.visible);
            LayerRow { id, name, visible, opacity: 100 }
        })
        .collect();
    rows.sort_by_key(|row| stackup_rank(row.id));
    rows
}

fn tab(s: &State, which: Option<Tab>, label: &str) -> El {
    let fe = &s.footprint_editor;
    let on = match which {
        Some(tab) => fe.layers_shown && fe.appearance.tab == tab,
        None => !fe.layers_shown,
    };
    layers_panel::tab_button(s, label, on, move |s| {
        let fe = &mut s.footprint_editor;
        fe.layers_shown = which.is_some();
        if let Some(tab) = which {
            fe.appearance.tab = tab;
        }
    })
}

pub fn sidebar(s: &State, room: f32) -> El {
    if s.footprint_editor.layers.is_empty() {
        return super::panel(s, room);
    }
    let header = row().h(space::CONTROL).px(4.0).items_center().gap(step::HALF)
        .child(tab(s, None, s.tr("Libraries")))
        .child(tab(s, Some(Tab::Layers), s.tr("Layers")))
        .child(tab(s, Some(Tab::Objects), s.tr("Objects")));
    let body = if s.footprint_editor.layers_shown { appearance(s, room) } else { super::panel(s, room - space::CONTROL) };
    col().h_full().min_h(0.0).child(header).child(col().grow(1.0).min_h(0.0).child(body))
}

fn appearance(s: &State, room: f32) -> El {
    let (upper, foot) = layers_panel::split(s, room);
    let objects = s.footprint_editor.appearance.tab == Tab::Objects;
    let body = if objects { layers_panel::object_rows(s) } else { layers_panel::flat_rows(s) };
    let list = col().key(if objects { "fp-objects-list" } else { "fp-layers-list" }).px(4.0).pb(4.0).preserve_focus_on_press(true).child(body);
    let list = crate::shell::chrome::scrolled(list.max_h((upper - space::CONTROL).max(space::ROW_H)));
    let list = if objects { list } else { list.on_secondary_press(|s: &mut State, at, _| layers_panel::layer_menu::open(s, [at.x, at.y])) };
    col().key("fp-layers").h_full().min_h(0.0).child(list).child(col().grow(1.0)).child(layers_panel::foot(s, foot))
}
