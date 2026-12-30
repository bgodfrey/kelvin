// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (PCB_PAINTER::Draw: the bounding box of each painted item, behind the advanced setting DrawBoundingBoxes) and eeschema/sch_painter.cpp (SCH_PAINTER::drawItemBoundingBox).

use std::collections::BTreeSet;

use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::bounding_box::{DrawingSettings, symbol_body_bbox, symbol_field_bbox, symbol_pin_bbox};
use kelvin_engine::sch::connectivity::design::Design as TextResolver;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::{SchItem, Screen};
use kelvin_engine::sch::symbol::Symbol;
use rune::{Color, El, LineCap, Shape, canvas, el, text};
use crate::theme::{space, text as ty};

use super::super::{SHEET, State, View};
use super::{board, screen};

const SELECTED: Color = Color { r: 1.0, g: 0.2, b: 0.2, a: 1.0 };
const CYAN: Color = Color { r: 0.0, g: 1.0, b: 1.0, a: 1.0 };
const FOOTPRINT: Color = Color { r: 1.0, g: 0.0, b: 1.0, a: 1.0 };
const SCHEMATIC_ITEM: Color = Color { r: 0.2, g: 0.2, b: 0.2, a: 1.0 };
const SCHEMATIC_LINE_NM: f64 = 76_200.0;
const ITEM: Color = Color { r: 0.4, g: 0.4, b: 0.4, a: 1.0 };

pub fn toggle(s: &mut State) {
    if s.ui.advanced.draw_bounding_boxes {
        s.ui.bounding_boxes = !s.ui.bounding_boxes;
    }
}

fn labelled_boxes(s: &State) -> Vec<((V2, V2), Color, Option<String>)> {
    if s.ui.view == View::Schematic {
        return sheet_boxes(s);
    }
    board_boxes(s)
}

fn sheet_boxes(s: &State) -> Vec<((V2, V2), Color, Option<String>)> {
    let Some(sheets) = s.sheets.as_ref().filter(|_| s.ui.bounding_boxes) else { return Vec::new() };
    let scene = &s.canvases[SHEET].scene;
    let mut boxes = Vec::new();
    let symbols = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let schematic = design.schematic.as_ref()?;
        Some((schematic, sheets.screen(schematic), TextResolver::new(schematic, Vec::new(), design.text_vars.clone())))
    });
    for (k, item) in sheets.items.iter().enumerate() {
        let color = if s.selected.contains(&item.uuid) { SELECTED } else { SCHEMATIC_ITEM };
        let symbol = symbols.as_ref().and_then(|(schematic, screen, resolver)| match screen.items.iter().find(|candidate| candidate.uuid() == item.uuid)? {
            SchItem::Symbol(symbol) => Some(symbol_boxes(schematic, screen, resolver, sheets.current, symbol)),
            _ => None,
        });
        match symbol {
            Some(parts) => boxes.extend(parts.into_iter().map(|(rect, label)| (rect, color, label))),
            None => boxes.extend(sheets.bounds_of(scene, k).map(|rect| (rect, color, None))),
        }
    }
    boxes
}

fn symbol_boxes(schematic: &Schematic, screen: &Screen, resolver: &TextResolver, sheet: usize, symbol: &Symbol) -> Vec<((V2, V2), Option<String>)> {
    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
    let max_error = DrawingSettings::default().max_error;
    let sheet_screen = schematic.hierarchy[sheet].screen;
    let ends = |rect: Box2I| (rect.origin(), rect.end());
    let reference = symbol.fields.iter().find(|field| field.id == kelvin_engine::sch::field::FieldId::Reference).map(|field| resolver.symbol_field_text(sheet_screen, symbol, field, sheet));
    let mut boxes = vec![(ends(symbol_body_bbox(symbol, lib, true, max_error)), reference)];
    if let Some(lib) = lib {
        let shown = |item: &&LibItem| matches!(item, LibItem::Pin(pin) if pin.visible && (pin.unit == 0 || symbol.unit == 0 || pin.unit == symbol.unit) && (pin.body_style == 0 || symbol.body_style == 0 || pin.body_style == symbol.body_style));
        boxes.extend(lib.items.iter().filter(shown).filter_map(|item| match item {
            LibItem::Pin(pin) => Some((ends(symbol_pin_bbox(symbol, lib, pin)), None)),
            _ => None,
        }));
    }
    boxes.extend(symbol.fields.iter().filter(|field| field.text.visible && !field.private).map(|field| (ends(symbol_field_bbox(symbol, field, &resolver.symbol_field_text(sheet_screen, symbol, field, sheet))), None)));
    boxes
}

fn painted_items(s: &State, host: &board::Host<'_>) -> Vec<kelvin_render::pcb::ItemId> {
    let scene = &s.canvases[host.canvas].scene;
    let [width, height] = s.canvases[host.canvas].viewport();
    let (lo, hi) = super::canvas(s).world_bounds([0.0, 0.0, width, height]);
    let (lo, hi) = (V2::new(lo[0].round() as i32, lo[1].round() as i32), V2::new(hi[0].round() as i32, hi[1].round() as i32));
    scene.query(lo, hi).into_iter().filter_map(|h| host.pcb.item_of(h)).collect::<BTreeSet<_>>().into_iter().collect()
}

pub fn hulls(s: &State) -> Vec<(Vec<V2>, Color)> {
    let Some(host) = board::host(s).filter(|_| s.ui.bounding_boxes) else { return Vec::new() };
    let footprints: BTreeSet<usize> = painted_items(s, &host).iter().filter_map(|&p| board::engine_item(p)).filter_map(|item| item.parent_footprint()).collect();
    footprints
        .into_iter()
        .filter_map(|f| {
            let fp = &host.board.footprints[f];
            let hull = kelvin_engine::pcb::footprint_hull::bounding_hull(host.board, fp)?;
            Some((hull.coutline(0).cpoints().to_vec(), if s.selected.contains(&fp.uuid) { SELECTED } else { CYAN }))
        })
        .collect()
}

fn board_boxes(s: &State) -> Vec<((V2, V2), Color, Option<String>)> {
    let Some(host) = board::host(s).filter(|_| s.ui.bounding_boxes) else { return Vec::new() };
    let scene = &s.canvases[host.canvas].scene;
    let painted = painted_items(s, &host);
    let footprints: BTreeSet<usize> = painted.iter().filter_map(|&p| board::engine_item(p)).filter_map(|item| item.parent_footprint()).collect();
    let mut out: Vec<((V2, V2), Color, Option<String>)> = painted
        .iter()
        .filter_map(|&p| {
            let item = board::engine_item(p)?;
            let rect = super::super::sheets::box_of(scene, host.pcb.handles(p))?;
            Some((rect, if s.selected.contains(&host.top(item).uuid(host.board)) { SELECTED } else { ITEM }, None))
        })
        .collect();
    for f in footprints {
        let fp = &host.board.footprints[f];
        let parts = (0..fp.pads.len()).map(|p| kelvin_render::pcb::ItemId::FpPad(f, p)).chain((0..fp.drawings.len()).map(|d| kelvin_render::pcb::ItemId::FpDrawing(f, d)));
        if let Some(rect) = parts.filter_map(|part| super::super::sheets::box_of(scene, host.pcb.handles(part))).reduce(super::super::sheets::join) {
            let label = (!fp.reference().is_empty()).then(|| fp.reference().to_owned());
            out.push((rect, if s.selected.contains(&fp.uuid) { SELECTED } else { FOOTPRINT }, label));
        }
    }
    out
}

pub fn line_width(s: &State) -> f32 {
    if s.ui.view == View::Schematic { ((SCHEMATIC_LINE_NM * super::canvas(s).points_per_nm) as f32).max(1.0) } else { 1.0 }
}

pub fn overlay(s: &State) -> Vec<El> {
    let boxes = labelled_boxes(s);
    if boxes.is_empty() {
        return Vec::new();
    }
    let mut labels = Vec::new();
    let width = line_width(s);
    let shape = boxes.into_iter().fold(Shape::new(), |shape, ((lo, hi), color, label)| {
        let [x, y, w, h] = super::screen_bounds(s, lo, hi);
        if let Some(reference) = label.filter(|name| w >= space::ROW_PAD * name.chars().count() as f32 && h >= space::FIELD_H) {
            labels.push(text(reference).font(ty::MICRO).color(s.theme.c.ink).fill(s.theme.c.panel).pin(Some(x), Some(y), None, None));
        }
        let corners = vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        shape.stroke_with(corners, true, width, LineCap::Butt, color.alpha(0.55))
    });
    let shape = hulls(s).into_iter().fold(shape, |shape, (points, color)| shape.stroke_with(points.into_iter().map(|p| screen(s, super::editor(s).mirror(s, p))).collect::<Vec<_>>(), true, width, LineCap::Butt, color.alpha(0.55)));
    vec![el().key("bounding-boxes").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_rounded(0.0).inert()
        .child(canvas(shape).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))).children(labels)]
}
