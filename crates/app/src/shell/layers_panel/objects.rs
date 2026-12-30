// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (s_objectSettings, rebuildObjects).

use kelvin_engine::settings::layer_ids::*;
use rune::{Color, Cursor, Drag, El, Phase, el, row, spacer};
use rune_kit::glyphs;

use super::super::chrome::{swap, weighted};
use super::super::{State, View};
use super::appearance::{slider_opacity, slider_percent};
use super::colors::swatch_key;
use crate::theme::{motion, radius, space, text as ty};

pub struct ObjectSetting {
    pub label: &'static str,
    pub id: i32,
    pub tooltip: &'static str,
    pub opacity: bool,
    pub visibility: bool,
}

const fn rr(label: &'static str, id: i32, tooltip: &'static str, opacity: bool, visibility: bool) -> Option<ObjectSetting> {
    Some(ObjectSetting { label, id, tooltip, opacity, visibility })
}

pub const OBJECT_SETTINGS: [Option<ObjectSetting>; 25] = [
    rr("Tracks", LAYER_TRACKS, "Show tracks", true, true),
    rr("Vias", LAYER_VIAS, "Show all vias", true, true),
    rr("Pads", LAYER_PADS, "Show all pads", true, true),
    rr("Zones", LAYER_ZONES, "Show copper zones", true, true),
    rr("Filled Shapes", LAYER_FILLED_SHAPES, "Opacity of filled shapes", true, false),
    rr("Images", LAYER_DRAW_BITMAPS, "Show user images", true, true),
    None,
    rr("Footprints Front", LAYER_FOOTPRINTS_FR, "Show footprints that are on board's front", false, true),
    rr("Footprints Back", LAYER_FOOTPRINTS_BK, "Show footprints that are on board's back", false, true),
    rr("Values", LAYER_FP_VALUES, "Show footprint values", false, true),
    rr("References", LAYER_FP_REFERENCES, "Show footprint references", false, true),
    rr("Footprint Text", LAYER_FP_TEXT, "Show all footprint text", false, true),
    None,
    None,
    rr("Ratsnest", LAYER_RATSNEST, "Show unconnected nets as a ratsnest", false, true),
    rr("DRC Warnings", LAYER_DRC_WARNING, "DRC violations with a Warning severity", false, true),
    rr("DRC Errors", LAYER_DRC_ERROR, "DRC violations with an Error severity", false, true),
    rr("DRC Exclusions", LAYER_DRC_EXCLUSION, "DRC violations which have been individually excluded", false, true),
    rr("Anchors", LAYER_ANCHOR, "Show footprint and text origins as a cross", false, true),
    rr("Points", LAYER_POINTS, "Show explicit snap points as crosses", false, true),
    rr("Locked Item Shadow", LAYER_LOCKED_ITEM_SHADOW, "Show a shadow on locked items", false, true),
    rr("Colliding Courtyards", LAYER_CONFLICTS_SHADOW, "Show colliding footprint courtyards", false, true),
    rr("Board Area Shadow", LAYER_BOARD_OUTLINE_AREA, "Show board area shadow", false, true),
    rr("Drawing Sheet", LAYER_DRAWINGSHEET, "Show drawing sheet borders and title block", false, true),
    rr("Grid", LAYER_GRID, "Show the (x,y) grid dots", false, true),
];

pub const FOOTPRINT_EDITOR: [i32; 11] = [LAYER_TRACKS, LAYER_VIAS, LAYER_PADS, LAYER_ZONES, LAYER_FILLED_SHAPES, LAYER_DRAW_BITMAPS, LAYER_FP_VALUES, LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_POINTS, LAYER_GRID];

pub fn shown_settings(s: &State) -> impl Iterator<Item = &'static Option<ObjectSetting>> {
    let footprint = s.ui.view == View::Footprint;
    OBJECT_SETTINGS.iter().enumerate().filter(move |(index, setting)| {
        !footprint || setting.as_ref().map_or(*index == 6, |o| FOOTPRINT_EDITOR.contains(&o.id))
    }).map(|(_, setting)| setting)
}

pub const SPACER_H: f32 = 6.0;
const SLIDER_W: f32 = 56.0;
const SECTION_W: f32 = 22.0;

fn object_color(s: &State, id: i32) -> Option<Color> {
    let pcb = if s.ui.view == View::Footprint { s.footprint_editor.pcb.as_ref() } else { s.pcb.as_deref() };
    let c = pcb?.layer_color(id);
    (c.r != 0.0 || c.g != 0.0 || c.b != 0.0 || c.a != 0.0).then(|| crate::shell::look::shown_color(&c))
}

fn slider(s: &State, id: i32, label: &str, opacity: f64) -> El {
    let c = &s.theme.c;
    let percent = slider_percent(opacity);
    let fill = SLIDER_W * f32::from(percent) / 100.0;
    el().key(format!("opacity{id}"))
        .size(SLIDER_W, space::ROW_H)
        .cursor(Cursor::Grab)
        .help(format!("Set opacity of {} \u{b7} {percent}%", label.to_lowercase()))
        .on_drag(move |s: &mut State, d: &mut Drag, _| {
            if d.phase == Phase::Up && d.cancelled() {
                return;
            }
            let percent = ((d.x / d.w).clamp(0.0, 1.0) * 100.0).round() as u8;
            if let Some(value) = s.shown_appearance_mut().opacity_mut(id) {
                *value = slider_opacity(percent);
            }
            s.show_shown_appearance();
        })
        .child(el().pin(Some(0.0), Some(space::ROW_H / 2.0 - 2.0), Some(0.0), None).h(4.0).radius(radius::FULL).fill(c.ink.alpha(0.1)))
        .child(el().pin(Some(0.0), Some(space::ROW_H / 2.0 - 2.0), None, None).w(fill).h(4.0).radius(radius::FULL).fill(c.ink_muted).motion(motion::FAST))
        .child(el().pin(Some(fill - 5.0), Some(space::ROW_H / 2.0 - 5.0), None, None).size(10.0, 10.0).radius(radius::FULL).fill(c.ink).motion(motion::FAST))
}

fn eye(s: &State, id: i32, label: &str, visible: bool) -> El {
    let c = &s.theme.c;
    el().key(format!("eye-object{id}"))
        .size(24.0, 24.0)
        .center()
        .radius(radius::TIP)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .help(format!("Show or hide {}", label.to_lowercase()))
        .on_press(move |s: &mut State| {
            if id == LAYER_RATSNEST {
                s.toggle_ratsnest();
                return;
            }
            if id == LAYER_GRID && s.ui.view == View::Footprint {
                crate::shell::tools::toggle_grid(s);
                return;
            }
            let visible = s.shown_appearance().visible(id);
            s.shown_appearance_mut().set_visible(id, !visible);
            if !visible && s.ui.view == View::Board && !s.appearance.exact_labels && matches!(id, LAYER_FP_REFERENCES | LAYER_FP_TEXT | LAYER_FP_VALUES) {
                s.appearance.exact_labels = true;
                s.apply_board_display();
            }
            s.show_shown_appearance();
        })
        .child(swap(&glyphs::EYE, &glyphs::EYE_OFF, !visible, 16.0, if visible { c.ink_muted } else { c.ink_muted.alpha(0.7) }))
}

pub fn object_row(s: &State, o: &ObjectSetting) -> El {
    let c = &s.theme.c;
    let footprint = s.ui.view == View::Footprint;
    let visible = if footprint && o.id == LAYER_GRID { crate::shell::tools::grid_shown(s) } else { !o.visibility || s.shown_appearance().visible(o.id) };
    let ink = if visible { c.ink } else { c.ink_muted };
    let id = o.id;
    let swatch = object_color(s, id).map(|color| {
        el().key(swatch_key(id))
            .size(10.0, 10.0)
            .radius(radius::MARK)
            .fill(color)
            .opacity(if visible { 1.0 } else { 0.35 })
            .motion(motion::FAST)
    });
    let swatch = swatch.map(|swatch| {
        if footprint {
            return swatch;
        }
        swatch
            .help("Left double click or middle click for color change")
            .on_double_press(move |s: &mut State| s.press_swatch(id))
            .on_middle_press(move |s: &mut State, _| s.press_swatch(id))
    });
    let opacity = o.opacity.then(|| s.shown_appearance().opacity(o.id)).flatten();
    let (label, tooltip) = (s.tr(o.label), s.tr(o.tooltip));
    row().key(format!("object{}", o.id))
        .h(space::ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .help(tooltip)
        .child(el().w(SECTION_W).center().children(swatch))
        .child(weighted(label, ty::LABEL, ty::LABEL_STRONG, false, ink))
        .child(spacer())
        .children(opacity.map(|value| slider(s, o.id, label, value)))
        .child(if o.visibility { eye(s, o.id, label, visible) } else { el().size(24.0, 24.0) })
}
