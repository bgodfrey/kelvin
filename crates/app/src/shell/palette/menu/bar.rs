use super::super::super::model::Units;
use kelvin_render::pcb::HighContrastMode;

use super::super::super::keymap::Action;
use super::super::super::{State, View, tools};
use super::{Menu, SHEETS};

const ALT_TAP_MS: i64 = 800;

pub(in crate::shell) fn toggle_bar(s: &mut State, tx: Option<&mut rune::Tx>) {
    if s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(super::super::menubar::BUTTON)) {
        s.palette.menu = None;
        return;
    }
    let rows = super::super::menubar::bar_rows(s);
    s.palette.menu = Some(Menu { at: [0.0, 0.0], rows, open: None, open_sub: None, clear: None, anchor: Some(super::super::menubar::BUTTON) });
    if let Some(tx) = tx {
        tx.focus_when_shown(format!("{}-0", SHEETS[0]), true);
    }
}

pub(in crate::shell) fn bar_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    bar_key_on(s, ev, tx, rune::KeyPlatform::current())
}

pub(super) fn bar_key_on(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx, platform: rune::KeyPlatform) -> bool {
    let mac = platform == rune::KeyPlatform::Mac;
    let alt = |modifier: &rune::Modifier| matches!(modifier, rune::Modifier::AltLeft | rune::Modifier::AltRight);
    match &ev.key {
        rune::Key::Modifier { modifier, pressed: true } if alt(modifier) && !ev.mods.ctrl && !ev.mods.shift && !ev.mods.logo => {
            if mac {
                s.palette.alt_down = None;
                return false;
            }
            s.palette.alt_down = Some(tools::now_ms() as i64);
            true
        }
        rune::Key::Modifier { modifier, pressed: false } if alt(modifier) => {
            let alone = s.palette.alt_down.take().is_some_and(|at| tools::now_ms() as i64 - at < ALT_TAP_MS);
            if alone && !mac && !s.ui.palette_open {
                toggle_bar(s, Some(tx));
            }
            !mac
        }
        rune::Key::Modifier { .. } => {
            s.palette.alt_down = None;
            true
        }
        rune::Key::Function(10) if !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift && !s.ui.palette_open => {
            s.palette.alt_down = None;
            if mac {
                false
            } else {
                toggle_bar(s, Some(tx));
                true
            }
        }
        _ => {
            s.palette.alt_down = None;
            false
        }
    }
}

pub(in crate::shell) fn checked(s: &State, action: Action) -> Option<bool> {
    match action {
        Action::ViewOnly => Some(s.view_only()),
        Action::ToggleInspector => Some(super::super::super::dock::side_visible(s, super::super::super::dock::Side::Right)),
        Action::ToggleLeftDock => Some(super::super::super::dock::side_visible(s, super::super::super::dock::Side::Left)),
        Action::ProjectFiles => Some(super::super::super::dock::files::shown(s)),
        Action::ToggleBottomDock => Some(super::super::super::dock::side_visible(s, super::super::super::dock::Side::Bottom)),
        Action::ToggleLayers | Action::ToggleHierarchy => Some(super::super::super::dock::side_visible(s, super::super::super::dock::Side::Left) && !super::super::super::dock::files::shown(s)),
        Action::ToggleNetNavigator => Some(s.net_navigator.is_some()),
        Action::ToggleNetInspector => Some(s.net_inspector.is_some()),
        Action::ToggleSearch => Some(crate::shell::search_pane::shown(s, s.ui.view)),
        Action::TogglePartsPanel => Some(crate::shell::parts_panel::shown(s)),
        Action::ToggleDesignBlocks => Some(s.design_blocks.is_some()),
        Action::ToggleRemoteSymbols => Some(s.remote_panel.is_some()),
        Action::SymbolShowHiddenPins => Some(s.ui.symbol_editor.show_hidden_lib_pins),
        Action::SymbolShowHiddenFields => Some(s.ui.symbol_editor.show_hidden_lib_fields),
        Action::SymbolShowElectricalTypes => Some(!s.symbol_editor.hide_electrical_types),
        Action::SymbolShowPinNumbers => Some(s.symbol_editor.pin_numbers_forced),
        Action::SymbolSyncedPins => Some(s.synced_pins_on()),
        Action::LibraryTreeToggle => Some(s.ui.library_tree_open),
        Action::HighContrastToggle if s.ui.view == View::Gerber => s.gerbview_checked(action),
        Action::FootprintAutoZoom => Some(s.ui.pcbnew.footprint_viewer_autozoom),
        Action::SelectionTool if s.ui.view == View::Gerber => s.gerbview_checked(Action::GerbMeasure).map(|measuring| !measuring),
        Action::CursorSmallCrosshairs => tools::window(s).map(|window| window.cursor.cross_hair_mode == 0),
        Action::CursorFullCrosshairs => tools::window(s).map(|window| window.cursor.cross_hair_mode == 1),
        Action::Cursor45Crosshairs => tools::window(s).map(|window| window.cursor.cross_hair_mode == 2),
        Action::HighContrastToggle => Some(s.shown_appearance().high_contrast != HighContrastMode::Normal),
        Action::FlipBoard => Some(s.shown_appearance().flipped),
        Action::ToggleGrid => Some(tools::grid_shown(s)),
        Action::ToggleBoundingBoxes => Some(s.ui.bounding_boxes),
        Action::ArcKeepCenter => Some(tools::arc_edit_mode(s) == 0),
        Action::ArcKeepEndpoint => Some(tools::arc_edit_mode(s) == 1),
        Action::ArcKeepRadius => Some(tools::arc_edit_mode(s) == 2),
        Action::ToggleGridOverrides => Some(tools::grid_overridden(s)),
        Action::TogglePolarCoords => Some(match s.ui.view {
            View::Board => s.ui.pcbnew.editing_polar_coords,
            View::Footprint => s.ui.footprint_editor.editing_polar_coords,
            _ => false,
        }),
        Action::InchUnits => Some(s.doc.cursor.units == Units::Inch),
        Action::MilUnits => Some(s.doc.cursor.units == Units::Mil),
        Action::MetricUnits => Some(s.doc.cursor.units == Units::Mm),
        _ => s.checked(action),
    }
}
