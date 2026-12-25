// Port of KiCad 10.0.8 common/drawing_sheet/ds_painter.cpp (DS_PAINTER::draw) and common/drawing_sheet/ds_proxy_view_item.cpp
// (ViewDraw): the scene of a drawing sheet on its own page, as the drawing sheet editor shows it.

use std::collections::HashMap;

use kelvin_engine::drawing_sheet::{DrawItem, PngHeader};
use kelvin_engine::font::{self, Metrics};
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::settings::color4d::Color4d;

use crate::scene::{Handle, Image, LayerId, LayerStyle, Scene, Shape};

use super::bitmaps::{decode_png, draw_centred};
use super::gal::{Gal, Prim};

const PAGE_LIMITS_ITEM: usize = usize::MAX;
const PAGE_LIMITS_WIDTH: f64 = 1500.0;

pub struct DsLook {
    pub background: Color4d,
    pub line: Color4d,
    pub page_limits: Color4d,
    pub default_font: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DsHandle {
    pub item: usize,
    pub index: i32,
    pub draw: usize,
    pub handle: Handle,
}

pub struct DrawingSheetScene {
    pub scene: Scene,
    pub handles: Vec<DsHandle>,
    pub page_size: V2,
    pub layers: DsLayers,
}

#[derive(Clone, Default)]
pub struct DsLayers(HashMap<([u32; 4], bool), LayerId>);

impl DsLayers {
    pub fn ids(&self) -> Vec<LayerId> {
        let mut ids: Vec<LayerId> = self.0.values().copied().collect();
        ids.sort();
        ids
    }
}

pub fn build_drawing_sheet_scene(items: &[DrawItem], sheet: &DrawingSheet, look: &DsLook, page_size: V2) -> DrawingSheetScene {
    let mut prims: Vec<Prim> = Vec::new();
    {
        let mut gal = Gal::new(&mut prims, 0, PAGE_LIMITS_ITEM);
        gal.is_stroke = true;
        gal.is_fill = false;
        gal.stroke_color = look.page_limits.clone();
        gal.line_width = PAGE_LIMITS_WIDTH;
        gal.draw_rectangle(V2D::new(0.0, 0.0), V2D::new(f64::from(page_size.x), f64::from(page_size.y)));
    }
    let mut scene = Scene::new([look.background.r as f32, look.background.g as f32, look.background.b as f32]);
    let mut layers = DsLayers::default();
    insert_prims(&mut scene, &mut layers, &prims, &[]);
    let handles = insert_drawing_sheet_items(&mut scene, &mut layers, items, sheet, look);
    DrawingSheetScene { scene, handles, page_size, layers }
}

pub fn insert_drawing_sheet_items(scene: &mut Scene, layers: &mut DsLayers, items: &[DrawItem], sheet: &DrawingSheet, look: &DsLook) -> Vec<DsHandle> {
    insert_drawing_sheet_items_mirrored(scene, layers, items, sheet, look, None)
}

pub fn insert_drawing_sheet_items_mirrored(scene: &mut Scene, layers: &mut DsLayers, items: &[DrawItem], sheet: &DrawingSheet, look: &DsLook, page_width: Option<i32>) -> Vec<DsHandle> {
    let mut prims: Vec<Prim> = Vec::new();
    for (draw, item) in items.iter().enumerate() {
        draw_item(&mut prims, draw, item, sheet, look);
    }
    if let Some(width) = page_width {
        for prim in &mut prims {
            prim.shape = mirrored_about_page(&prim.shape, width);
        }
    }
    let peers: Vec<(usize, i32)> = items.iter().map(peer).collect();
    insert_prims(scene, layers, &prims, &peers)
}

fn mirrored_about_page(shape: &Shape, width: i32) -> Shape {
    let at = |p: &V2| V2::new(width - p.x, p.y);
    match shape {
        Shape::Segment { a, b, width: line } => Shape::Segment { a: at(a), b: at(b), width: *line },
        Shape::Arc { center, radius, start, end, width: line } => Shape::Arc { center: at(center), radius: *radius, start: at(end), end: at(start), width: *line },
        Shape::Circle { center, radius } => Shape::Circle { center: at(center), radius: *radius },
        Shape::Ring { center, radius, width: line } => Shape::Ring { center: at(center), radius: *radius, width: *line },
        Shape::Polygon { outline, holes } => Shape::Polygon { outline: outline.iter().map(at).collect(), holes: holes.iter().map(|hole| hole.iter().map(at).collect()).collect() },
        Shape::Polyline { points, width: line } => Shape::Polyline { points: points.iter().map(at).collect(), width: *line },
        Shape::Image { min, max, image } => {
            let row = image.width as usize * 4;
            let rgba = image.rgba.chunks(row).flat_map(|line| line.chunks(4).rev().flatten().copied().collect::<Vec<u8>>()).collect();
            Shape::Image { min: V2::new(width - max.x, min.y), max: V2::new(width - min.x, max.y), image: std::sync::Arc::new(Image { width: image.width, height: image.height, rgba }) }
        }
        other => other.clone(),
    }
}

fn insert_prims(scene: &mut Scene, layers: &mut DsLayers, prims: &[Prim], peers: &[(usize, i32)]) -> Vec<DsHandle> {
    let mut handles = Vec::new();
    for prim in prims {
        let image = matches!(prim.shape, crate::scene::Shape::Image { .. });
        let layer = *layers.0.entry((prim.color.map(f32::to_bits), image)).or_insert_with(|| {
            scene.add_layer(LayerStyle { color: [prim.color[0], prim.color[1], prim.color[2]], opacity: prim.color[3], visible: true })
        });
        let handle = scene.insert(layer, &prim.shape);
        if prim.item != PAGE_LIMITS_ITEM {
            let (item, index) = peers[prim.item];
            handles.push(DsHandle { item, index, draw: prim.item, handle });
        }
    }
    handles
}

fn peer(item: &DrawItem) -> (usize, i32) {
    let peer = match item {
        DrawItem::Line(line) => line.peer,
        DrawItem::Rect(rect) => rect.peer,
        DrawItem::Polygons(polygons) => polygons.peer,
        DrawItem::Text(text) => text.peer,
        DrawItem::Bitmap(bitmap) => bitmap.peer,
    };
    (peer.item, peer.index)
}

fn draw_item(out: &mut Vec<Prim>, draw: usize, item: &DrawItem, sheet: &DrawingSheet, look: &DsLook) {
    let mut gal = Gal::new(out, 1, draw);
    gal.stroke_color = look.line.clone();
    match item {
        DrawItem::Line(line) => {
            gal.is_stroke = true;
            gal.is_fill = false;
            gal.line_width = f64::from(line.pen_width);
            gal.draw_line(V2D::from(line.start), V2D::from(line.end));
        }
        DrawItem::Rect(rect) => {
            gal.is_stroke = true;
            gal.is_fill = false;
            gal.line_width = f64::from(rect.pen_width);
            gal.draw_rectangle(V2D::from(rect.start), V2D::from(rect.end));
        }
        DrawItem::Polygons(polygons) => {
            gal.fill_color = look.line.clone();
            gal.is_fill = true;
            gal.is_stroke = false;
            for outline in &polygons.outlines {
                let points: Vec<V2D> = outline.iter().map(|&p| V2D::from(p)).collect();
                gal.draw_polygon(&points);
            }
        }
        DrawItem::Text(text) => {
            let color = match text.color {
                Some(c) => Color4d::new(f64::from(c.r) / 255.0, f64::from(c.g) / 255.0, f64::from(c.b) / 255.0, c.a),
                None => look.line.clone(),
            };
            gal.stroke_color = color.clone();
            gal.fill_color = color;
            let mut text_item = text.text_item();
            let font_name = if text.font_face.is_empty() { &look.default_font } else { &text.font_face };
            text_item.attributes.stroke_width = text_item.effective_pen_width(0);
            let face = font::get_font(&font_name, text.bold, text.italic, &[]);
            let glyphs = face.draw(&text_item.shown_text, text_item.draw_pos, kelvin_engine::geom::V2::ZERO, &text_item.attributes, &Metrics::DEFAULT);
            gal.line_width = f64::from(text_item.attributes.stroke_width);
            gal.draw_glyphs(&glyphs);
        }
        DrawItem::Bitmap(bitmap) => {
            let kelvin_engine::project::drawing_sheet::DsItemKind::Bitmap(data) = &sheet.items[bitmap.peer.item].kind else { return };
            if PngHeader::read(&data.image).is_none() {
                return;
            }
            let Some(image) = decode_png(&data.image, false) else { return };
            draw_centred(&mut gal, V2D::from(bitmap.position), bitmap.scaling_factor, image);
        }
    }
}
