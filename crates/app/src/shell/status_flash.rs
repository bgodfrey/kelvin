use rune::{Color, El, Tx, text};
use kelvin_render::pcb::HighContrastMode;

use super::model::length;
use super::{State, View};
use crate::theme::{Colors, motion, radius, text as ty};

pub const HOLD: f64 = 1.2;
const PAD: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Grid,
    Layer,
    Lines,
    Snap,
    Contrast,
}

const FIELDS: [Field; 5] = [Field::Grid, Field::Layer, Field::Lines, Field::Snap, Field::Contrast];

pub type Shown = [String; 5];

fn board_like(s: &State) -> bool {
    matches!(s.ui.view, View::Board | View::Footprint)
}

pub fn words(s: &State, field: Field) -> String {
    match field {
        Field::Grid => {
            let (grid, unit) = length(s.grid(), s.doc.cursor.units);
            format!("{grid} {unit}")
        }
        Field::Layer => s.shown_layer(s.active_layer()).map(|l| l.name.clone()).unwrap_or_default(),
        Field::Lines => match (s.ui.view, if s.ui.view == View::Schematic { s.ui.eeschema.drawing_line_mode } else { s.angle_snap_mode() }) {
            (View::Schematic, 1) | (View::Board | View::Footprint, 2) => "Lines: 90°".to_owned(),
            (View::Schematic, 2) | (View::Board | View::Footprint, 1) => "Lines: 45°".to_owned(),
            (View::Schematic | View::Board | View::Footprint, _) => "Lines: any angle".to_owned(),
            _ => String::new(),
        },
        Field::Snap if board_like(s) => if s.snap_all_layers() { "Snap: all layers" } else { "Snap: active layer" }.to_owned(),
        Field::Contrast if board_like(s) => match s.shown_appearance().high_contrast {
            HighContrastMode::Normal => "Other layers: normal",
            HighContrastMode::Dimmed => "Other layers: dimmed",
            HighContrastMode::Hidden => "Other layers: hidden",
        }
        .to_owned(),
        Field::Snap | Field::Contrast => String::new(),
    }
}

pub fn shown(s: &State) -> Shown {
    FIELDS.map(|field| words(s, field))
}

pub fn note(s: &mut State, before: &Shown) {
    if s.ui.view == View::Board3d {
        return;
    }
    let after = shown(s);
    if let Some(at) = (0..FIELDS.len()).find(|&at| after[at] != before[at] && !after[at].is_empty()) {
        s.ui.status_flash = Some((FIELDS[at], s.ui.now));
    }
}

pub fn tick(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    match s.ui.status_flash {
        Some((_, at)) if now - at >= HOLD => {
            s.ui.status_flash = None;
            true
        }
        Some((_, at)) => {
            tx.wake_at(at + HOLD);
            false
        }
        None => false,
    }
}

pub fn lit(s: &State, field: Field) -> bool {
    s.ui.status_flash.is_some_and(|(lit, _)| lit == field)
}

pub fn mark(field: El, on: bool, c: &Colors) -> El {
    field.mx(-PAD).px(PAD).py(2.0).radius(radius::ROW).fill(if on { c.accent_wash } else { Color::TRANSPARENT }).motion(motion::FAST)
}

pub fn transient(s: &State) -> Option<El> {
    let field = s.ui.status_flash.map(|(field, _)| field).filter(|field| matches!(field, Field::Lines | Field::Snap | Field::Contrast))?;
    let c = &s.theme.c;
    Some(mark(text(words(s, field)).key("status-note").font(ty::LABEL).color(c.ink), true, c).transition(motion::fade(motion::FAST, motion::FAST_EXIT)))
}
