use rune::Cursor;

use super::sheet_draw::Kind as SheetKind;
use super::symbol_draw::Kind as SymbolKind;
use super::{Active, autostart, draw, edit, point_edit};
use crate::shell::{State, View};

pub fn shape(s: &State) -> Cursor {
    if s.tools.select.panning {
        return Cursor::Grabbing;
    }
    if edit::warns(s) {
        return Cursor::NotAllowed;
    }
    if s.tools.select.busy(s.ui.now) {
        return Cursor::Progress;
    }
    match &s.tools.active {
        None if s.ui.view == View::Gerber && s.gerbview.measure.is_some() => Cursor::Crosshair,
        None => point_edit::hovered(s).map_or_else(|| autostart::cursor(s), |target| point_edit::grip_cursor(s, target)),
        Some(Active::Move(_) | Active::PlaceFootprint(_)) => Cursor::Move,
        Some(Active::PointEdit(edit)) => point_edit::grip_cursor(s, edit.target()),
        Some(Active::Plan(view)) if view.draft.is_none() => Cursor::Default,
        Some(Active::ZoomArea) => Cursor::ZoomIn,
        Some(Active::Draw(d)) if matches!(d.kind(), draw::Kind::Text | draw::Kind::TextBox) => Cursor::Text,
        Some(Active::SheetDraw(d)) if matches!(d.kind(), SheetKind::Text | SheetKind::TextBox | SheetKind::Label | SheetKind::GlobalLabel | SheetKind::HierLabel | SheetKind::ClassLabel) => Cursor::Text,
        Some(Active::SymbolDraw(d)) if matches!(d.kind(), SymbolKind::Text | SymbolKind::TextBox) => Cursor::Text,
        Some(_) => Cursor::Crosshair,
    }
}

