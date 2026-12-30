// Port of KiCad 10.0.8 eeschema/sch_view.h (SCH_LAYER_ORDER), eeschema/sch_view.cpp (DisplaySheet) and the
// ViewGetLayers functions of the schematic items: the scene of one sheet.

use std::collections::{BTreeMap, HashMap, HashSet};

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::label::LabelKind;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::settings::layer_ids::*;

use crate::pcb::shape_bounds;
use crate::scene::{Handle, LayerId, LayerStyle, Scene, Shape};

use super::context::SheetContext;
use super::dangling::Dangling;
use super::gal::{NO_PART, Prim};
use super::inputs::Connectivity;
use super::painter::{Painter, is_background_layer};
use super::settings::{SchRenderSettings, SchematicSettings};
use super::shapes::shape_view_layers;
use super::sheets::SHEET_LAYERS;
use super::textboxes::{text_box_view_layers, TABLE_LAYERS};
use super::context::Owner;
use super::symbols::SYMBOL_LAYERS;

pub const SCH_LAYER_ORDER: [i32; 39] = [
    LAYER_GP_OVERLAY,
    LAYER_SELECT_OVERLAY,
    LAYER_ERC_ERR,
    LAYER_ERC_WARN,
    LAYER_ERC_EXCLUSION,
    LAYER_DANGLING,
    LAYER_OP_VOLTAGES,
    LAYER_OP_CURRENTS,
    LAYER_REFERENCEPART,
    LAYER_VALUEPART,
    LAYER_FIELDS,
    LAYER_PINNUM,
    LAYER_PINNAM,
    LAYER_INTERSHEET_REFS,
    LAYER_NETCLASS_REFS,
    LAYER_RULE_AREAS,
    LAYER_BUS_JUNCTION,
    LAYER_JUNCTION,
    LAYER_NOCONNECT,
    LAYER_HIERLABEL,
    LAYER_GLOBLABEL,
    LAYER_LOCLABEL,
    LAYER_SHEETFILENAME,
    LAYER_SHEETNAME,
    LAYER_SHEETLABEL,
    LAYER_SHEETFIELDS,
    LAYER_NOTES,
    LAYER_PRIVATE_NOTES,
    LAYER_WIRE,
    LAYER_BUS,
    LAYER_DEVICE,
    LAYER_SHEET,
    LAYER_SELECTION_SHADOWS,
    LAYER_DRAW_BITMAPS,
    LAYER_SHAPES_BACKGROUND,
    LAYER_DEVICE_BACKGROUND,
    LAYER_SHEET_BACKGROUND,
    LAYER_NOTES_BACKGROUND,
    LAYER_DRAWINGSHEET,
];

const OVERLAY_LAYERS: [i32; 5] = [LAYER_GP_OVERLAY, LAYER_SELECT_OVERLAY, LAYER_OP_VOLTAGES, LAYER_OP_CURRENTS, LAYER_SELECTION_SHADOWS];

#[derive(Clone, Debug, PartialEq)]
pub struct PartHandles {
    pub item: usize,
    pub part: u32,
    pub handles: Vec<Handle>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemHandles {
    pub uuid: Kiid,
    pub handles: Vec<Handle>,
}

pub struct SheetScene {
    pub scene: Scene,
    pub items: Vec<ItemHandles>,
    pub markers: Vec<ItemHandles>,
    pub parts: Vec<PartHandles>,
    pub drawing_sheet: Vec<Handle>,
    pub page_size: V2,
    pub backgrounds: HashSet<Handle>,
    pub bounds: Option<(V2, V2)>,
    pub layers: SheetLayers,
}

#[derive(Clone, Default)]
pub struct SheetLayers {
    scene: u64,
    by_key: HashMap<(i32, [u32; 4], bool, bool), LayerId>,
    pub(super) order: Vec<((usize, bool), LayerId)>,
    pub(super) mark_color: [f32; 4],
    pub(super) mark_layer: Option<LayerId>,
    pub(super) marks: Vec<Handle>,
}

impl SheetLayers {
    pub fn reissue(&self, built: &Scene) -> (Scene, SheetLayers) {
        let mut scene = built.clone();
        scene.renew_id();
        let layers = SheetLayers { scene: scene.serial(), ..self.clone() };
        (scene, layers)
    }

    pub fn belong_to(&self, scene: &Scene) -> bool {
        self.scene == scene.serial()
    }

    pub(super) fn in_draw_order(&self, prims: &[Prim]) -> Vec<usize> {
        let ranks = draw_order();
        let mut order: Vec<usize> = (0..prims.len()).filter(|&k| ranks.contains(&prims[k].layer)).collect();
        order.sort_by_key(|&k| ranks.iter().position(|&layer| layer == prims[k].layer));
        order
    }

    pub(super) fn insert(&mut self, scene: &mut Scene, settings: &SchRenderSettings, prim: &Prim) -> Handle {
        let color = plotted_color(settings, prim.color);
        let key = (prim.layer, color.map(f32::to_bits), matches!(prim.shape, Shape::Image { .. }), prim.halo);
        let layer = match self.by_key.get(&key) {
            Some(&layer) => layer,
            None => {
                let layer = scene.add_layer(LayerStyle { color: [color[0], color[1], color[2]], opacity: color[3], visible: true });
                scene.layers[layer.index()].backdrop = prim.halo;
                self.by_key.insert(key, layer);
                let rank = draw_order().iter().position(|&view| view == prim.layer).unwrap_or(usize::MAX);
                let place = (rank, !prim.halo);
                let after = self.order.partition_point(|&(other, _)| other <= place);
                self.order.insert(after, (place, layer));
                if after + 1 < self.order.len() {
                    scene.set_layer_order(&self.order.iter().map(|&(_, layer)| layer).collect::<Vec<_>>());
                }
                layer
            }
        };
        scene.insert(layer, &prim.shape)
    }
}

pub(super) fn paint_item(painter: &Painter, out: &mut Vec<Prim>, index: usize, item: &SchItem) {
    if let SchItem::Symbol(symbol) = item {
        painter.draw_symbol(out, index, symbol, &SYMBOL_LAYERS);
        return;
    }
    for layer in painter.view_layers(item) {
        painter.draw_item(out, index, item, layer);
    }
}

pub const DRAWING_SHEET_ITEM: usize = usize::MAX;

fn draw_order() -> Vec<i32> {
    let mut cached = vec![LAYER_SCHEMATIC_ANCHOR, LAYER_NET_COLOR_HIGHLIGHT];
    cached.extend(SCH_LAYER_ORDER.iter().rev().copied().filter(|l| !OVERLAY_LAYERS.contains(l)));
    cached.extend(SCH_LAYER_ORDER.iter().rev().copied().filter(|l| OVERLAY_LAYERS.contains(l)));
    cached
}

pub fn build_sheet_scene(sheet: &SheetContext, settings: &SchRenderSettings, schematic: &SchematicSettings, conn: &Connectivity) -> SheetScene {
    let dangling = Dangling::compute(sheet);
    let painter = Painter { settings, schematic, conn, sheet, dangling: &dangling };
    let mut prims: Vec<Prim> = Vec::new();
    for (index, item) in sheet.items().iter().enumerate() {
        paint_item(&painter, &mut prims, index, item);
    }
    let item_count = sheet.items().len();
    for (k, marker) in conn.markers.iter().enumerate() {
        for layer in painter.marker_view_layers(marker) {
            painter.draw_marker(&mut prims, item_count + k, marker, layer);
        }
    }
    painter.draw_drawing_sheet(&mut prims);

    let bounds = prims
        .iter()
        .filter(|prim| prim.item != DRAWING_SHEET_ITEM)
        .map(|prim| shape_bounds(&prim.shape))
        .reduce(|(lo, hi), (a, b)| (V2::new(lo.x.min(a.x), lo.y.min(a.y)), V2::new(hi.x.max(b.x), hi.y.max(b.y))));
    let background = settings.background();
    let mut scene = Scene::new([background.r as f32, background.g as f32, background.b as f32]);
    let mark = settings.layer_color(LAYER_SELECTION_SHADOWS);
    let mut layers = SheetLayers { scene: scene.serial(), mark_color: [mark.r as f32, mark.g as f32, mark.b as f32, 1.0], ..SheetLayers::default() };
    let mut by_layer: HashMap<i32, Vec<usize>> = HashMap::new();
    for (k, prim) in prims.iter().enumerate() {
        by_layer.entry(prim.layer).or_default().push(k);
    }
    let mut items: Vec<ItemHandles> = sheet.items().iter().map(|item| ItemHandles { uuid: item.uuid(), handles: Vec::new() }).collect();
    let mut markers: Vec<ItemHandles> = conn.markers.iter().map(|marker| ItemHandles { uuid: marker.uuid, handles: Vec::new() }).collect();
    let mut drawing_sheet = Vec::new();
    let mut parts: BTreeMap<(usize, u32), Vec<Handle>> = BTreeMap::new();
    let mut backgrounds = HashSet::new();
    for view_layer in draw_order() {
        let Some(indices) = by_layer.get(&view_layer) else { continue };
        for &k in indices {
            let prim = &prims[k];
            let handle = layers.insert(&mut scene, settings, prim);
            if prim.item == DRAWING_SHEET_ITEM {
                drawing_sheet.push(handle);
            } else if prim.item >= item_count {
                markers[prim.item - item_count].handles.push(handle);
            } else {
                items[prim.item].handles.push(handle);
                if prim.part != NO_PART {
                    parts.entry((prim.item, prim.part)).or_default().push(handle);
                }
                if is_background_layer(view_layer) {
                    backgrounds.insert(handle);
                }
            }
        }
    }
    let page_size = sheet.page_size();
    let parts = parts.into_iter().map(|((item, part), handles)| PartHandles { item, part, handles }).collect();
    SheetScene { scene, items, markers, parts, drawing_sheet, page_size, backgrounds, bounds, layers }
}

pub fn sheet_item_prims(sheet: &SheetContext, settings: &SchRenderSettings, schematic: &SchematicSettings, conn: &Connectivity, indices: &[usize]) -> Vec<(usize, bool, Shape)> {
    let dangling = Dangling::compute(sheet);
    let painter = Painter { settings, schematic, conn, sheet, dangling: &dangling };
    let mut prims: Vec<Prim> = Vec::new();
    for &index in indices {
        paint_item(&painter, &mut prims, index, &sheet.items()[index]);
    }
    prims.into_iter().filter(|prim| !is_decoration_layer(prim.layer)).map(|prim| (prim.item, is_background_layer(prim.layer), prim.shape)).collect()
}

fn is_decoration_layer(layer: i32) -> bool {
    matches!(layer, LAYER_DANGLING | LAYER_SELECTION_SHADOWS | LAYER_OP_VOLTAGES | LAYER_NET_COLOR_HIGHLIGHT)
}

impl Painter<'_> {
    pub fn view_layers(&self, item: &SchItem) -> Vec<i32> {
        match item {
            SchItem::Line(line) => {
                let layer = super::lines::line_layer(line.layer);
                if layer == LAYER_NOTES {
                    vec![LAYER_DANGLING, layer, LAYER_SELECTION_SHADOWS, LAYER_OP_VOLTAGES]
                } else {
                    vec![LAYER_DANGLING, layer, LAYER_SELECTION_SHADOWS, LAYER_NET_COLOR_HIGHLIGHT, LAYER_OP_VOLTAGES]
                }
            }
            SchItem::BusEntry(_) => vec![LAYER_WIRE, LAYER_NET_COLOR_HIGHLIGHT, LAYER_SELECTION_SHADOWS],
            SchItem::Junction(junction) => vec![self.junction_layer(junction), LAYER_SELECTION_SHADOWS],
            SchItem::NoConnect(_) => vec![LAYER_NOCONNECT, LAYER_SELECTION_SHADOWS],
            SchItem::Text(text) => vec![if text.private { LAYER_PRIVATE_NOTES } else { LAYER_NOTES }, LAYER_SELECTION_SHADOWS],
            SchItem::Label(label) if label.kind == LabelKind::Global => vec![
                LAYER_DANGLING,
                LAYER_GLOBLABEL,
                LAYER_DEVICE,
                LAYER_INTERSHEET_REFS,
                LAYER_NETCLASS_REFS,
                LAYER_FIELDS,
                LAYER_SELECTION_SHADOWS,
            ],
            SchItem::Label(_) => vec![LAYER_DANGLING, LAYER_DEVICE, LAYER_NETCLASS_REFS, LAYER_FIELDS, LAYER_SELECTION_SHADOWS],
            SchItem::Shape(shape) => shape_view_layers(shape, LAYER_NOTES),
            SchItem::RuleArea(_) => vec![LAYER_RULE_AREAS, LAYER_NOTES_BACKGROUND, LAYER_SELECTION_SHADOWS],
            SchItem::Sheet(_) => SHEET_LAYERS.to_vec(),
            SchItem::TextBox(text_box) => text_box_view_layers(text_box, LAYER_NOTES),
            SchItem::Table(_) => TABLE_LAYERS.to_vec(),
            SchItem::Bitmap(_) => vec![LAYER_DRAW_BITMAPS, LAYER_SELECTION_SHADOWS],
            SchItem::Group(_) => vec![LAYER_SCHEMATIC_ANCHOR],
            _ => Vec::new(),
        }
    }

    pub fn draw_item(&self, out: &mut Vec<Prim>, index: usize, item: &SchItem, layer: i32) {
        match item {
            SchItem::Line(line) => self.draw_line(out, index, line, layer),
            SchItem::BusEntry(entry) => self.draw_bus_entry(out, index, entry, layer),
            SchItem::Junction(junction) => self.draw_junction(out, index, junction, layer),
            SchItem::NoConnect(no_connect) => self.draw_no_connect(out, index, no_connect, layer),
            SchItem::Text(text) => self.draw_text(out, index, text, layer),
            SchItem::Label(label) => self.draw_label(out, index, label, layer),
            SchItem::Shape(shape) => self.draw_shape(out, index, shape, shape.uuid, LAYER_NOTES, layer, false),
            SchItem::Sheet(sheet) => self.draw_sheet(out, index, sheet, layer),
            SchItem::TextBox(text_box) => self.draw_text_box(out, index, text_box, Owner::Page, LAYER_NOTES, layer, false, false),
            SchItem::Table(table) => self.draw_table(out, index, table, layer),
            SchItem::Bitmap(bitmap) => self.draw_bitmap(out, index, bitmap, layer),
            SchItem::Group(group) => self.draw_group(out, index, group, layer),
            SchItem::RuleArea(area) => self.draw_shape(out, index, &area.polyline, item.uuid(), LAYER_RULE_AREAS, layer, false),
            _ => {}
        }
    }
}

fn plotted_color(settings: &SchRenderSettings, color: [f32; 4]) -> [f32; 4] {
    if settings.plotter_black_and_white && color != [1.0; 4] { [0.0, 0.0, 0.0, 1.0] } else { color }
}

#[cfg(test)]
mod tests {
    use kelvin_engine::sch::load_schematic;

    use super::*;
    use crate::sch::{SheetPatch, paint_items};
    use crate::{render_rgba, Camera};

    #[test]
    fn a_rectangle_of_the_same_colour_leaves_a_note_as_it_was() {
        let note = r#"(text "This note is inside a dashed box" (at 32 32 0) (effects (font (size 1.27 1.27)) (justify left top)) (uuid "84c32d66-b222-4823-ba00-6f778ab9acc3"))"#;
        let rectangle = r#"(rectangle (start 28 28) (end 90 45) (stroke (width 0) (type dash)) (fill (type none)) (uuid "4071b5a7-9e16-41b1-91c7-4aa1cbf14acd"))"#;
        let pixels = |name: &str, items: &str| {
            let file = crate::model3d::synth::tests::scratch(name).join("notes.kicad_sch");
            std::fs::write(&file, format!(r#"(kicad_sch (version 20260306) (generator "eeschema") (uuid "4c3b7313-138c-4b34-a1ff-6456d0c6d8a2") (paper "A4") (lib_symbols) {items})"#)).unwrap();
            let schematic = load_schematic(&file, "notes").unwrap();
            let settings = SchematicSettings::default();
            let sheet = SheetContext::new(&schematic, 0, &settings.text_vars);
            let render = SchRenderSettings::editor(&settings);
            let conn = Connectivity::defaults(&settings);
            let mut built = build_sheet_scene(&sheet, &render, &settings, &conn);
            let size = (600, 80);
            let camera = Camera::fit(V2::new(310_000, 310_000), V2::new(770_000, 370_000), size, 0.0);
            let fresh = render_rgba(&built.scene, &camera, size);
            let all = sheet.items().iter().map(|item| item.uuid()).collect();
            let paint = paint_items(&sheet, &render, &settings, &conn, &Dangling::compute(&sheet), &all);
            let hidden = built.items.iter().flat_map(|item| item.handles.iter().copied());
            SheetPatch::apply(&mut built.scene, &mut built.layers, &render, hidden, &paint, |_, _| Default::default());
            (fresh, render_rgba(&built.scene, &camera, size))
        };
        let (alone, alone_patched) = pixels("note-alone", note);
        let (boxed, boxed_patched) = pixels("note-boxed", &format!("{rectangle}{note}"));
        assert!(alone == boxed, "built");
        assert!(alone_patched == boxed_patched, "drag patch");
        assert!(alone == alone_patched, "drag patch against built");
    }
}
