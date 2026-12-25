// Port of KiCad 10.0.8 common/drawing_sheet/ds_data_item.cpp (SyncDrawItems and the coordinate rules), ds_draw_item.cpp (BuildDrawItemsList), ds_data_model.cpp (SetupDrawEnvironment) and ds_painter.cpp (BuildFullText).
use std::collections::HashMap;

use super::draw_item::{DrawBitmap, DrawItem, DrawLine, DrawPolygons, DrawRect, DrawText, Peer};
use super::increment::increment_string;
use super::page_info::PageInfo;
use super::title_block::{Clock, ProjectVars, TitleBlock};
use crate::font::geometry::{ki_round, rotate_point_d, rotate_point_i};
use crate::font::strings::{expand_text_vars, ExpandFlags};
use crate::font::text::pen_size_for_bold;
use crate::font::{Angle, Metrics};
use crate::geom::{V2, V2D};
use crate::project::drawing_sheet::{CornerAnchor, DrawingSheet, DsBitmap, DsItem, DsItemKind, DsPolygons, DsText, PageOption, PointCoord, Xy};

const MILS_TO_MM: f64 = 25.4 / 1000.0;

#[derive(Debug, Clone)]
pub struct SheetContext {
    pub iu_per_mm: f64,
    pub default_pen_width: i32,
    pub page_number: String,
    pub sheet_count: i32,
    pub file_name: String,
    pub sheet_name: String,
    pub sheet_path: String,
    pub sheet_layer: String,
    pub variant_name: String,
    pub variant_description: String,
    pub is_first_page: bool,
    pub properties: HashMap<String, String>,
    pub project: ProjectVars,
    pub clock: Clock,
    pub kicad_version: Option<String>,
    pub edit_mode: bool,
    pub flags: ExpandFlags,
}

impl SheetContext {
    pub fn new(iu_per_mm: f64) -> SheetContext {
        SheetContext {
            iu_per_mm,
            default_pen_width: 1,
            page_number: "1".into(),
            sheet_count: 1,
            file_name: String::new(),
            sheet_name: String::new(),
            sheet_path: String::new(),
            sheet_layer: String::new(),
            variant_name: String::new(),
            variant_description: String::new(),
            is_first_page: true,
            properties: HashMap::new(),
            project: ProjectVars::default(),
            clock: Clock::default(),
            kicad_version: None,
            flags: ExpandFlags::default(),
            edit_mode: false,
        }
    }

    pub fn board() -> SheetContext {
        SheetContext::new(1e6)
    }

    pub fn schematic() -> SheetContext {
        SheetContext::new(1e4)
    }
}

fn mils_to_iu(context: &SheetContext) -> f64 {
    context.iu_per_mm * 0.0254 / 10.0 * 10.0
}

pub fn text_vars() -> Vec<String> {
    let mut vars: Vec<String> =
        ["KICAD_VERSION", "#", "##", "SHEETNAME", "SHEETPATH", "FILENAME", "FILEPATH", "PROJECTNAME", "PAPER", "LAYER", "VARIANT", "VARIANT_DESC"]
            .into_iter()
            .map(String::from)
            .collect();
    super::title_block::contextual_text_vars(&mut vars);
    vars
}

struct Text<'a> {
    context: &'a SheetContext,
    title_block: &'a TitleBlock,
    paper_format: &'a str,
}

impl Text<'_> {
    fn build_full_text(&self, text_base: &str) -> String {
        crate::text_eval::evaluate_expressions(&self.expand(text_base, true)).into_owned()
    }

    fn expand(&self, source: &str, with_title_block: bool) -> String {
        expand_text_vars(source, Some(&|token| self.resolve(token, with_title_block)), self.context.flags, 0)
    }

    fn resolve(&self, token: &mut String, with_title_block: bool) -> bool {
        let context = self.context;
        let mut updated = true;
        match token.as_str() {
            "KICAD_VERSION" if context.kicad_version.is_some() => {
                *token = format!("KiCad E.D.A. {}", context.kicad_version.as_deref().unwrap_or_default());
            }
            "#" => *token = context.page_number.clone(),
            "##" => *token = context.sheet_count.to_string(),
            "SHEETNAME" => *token = context.sheet_name.clone(),
            "SHEETPATH" => *token = context.sheet_path.clone(),
            "FILENAME" => *token = context.file_name.rsplit(['/', '\\']).next().unwrap_or_default().to_string(),
            "FILEPATH" => {
                *token = context.file_name.clone();
                return true;
            }
            "PAPER" => *token = self.paper_format.to_string(),
            "LAYER" => *token = context.sheet_layer.clone(),
            "VARIANT" => *token = context.variant_name.clone(),
            "VARIANT_DESC" => *token = context.variant_description.clone(),
            other => {
                if with_title_block {
                    if self.title_block.text_var_resolver(token, &context.project, &context.clock, context.flags) {
                        *token = self.expand(token, false);
                        return true;
                    }
                    updated = false;
                } else if let Some(value) = context.properties.get(other) {
                    *token = value.clone();
                } else {
                    updated = false;
                }
            }
        }
        if updated {
            *token = context.project.expand(token, &context.clock, context.flags);
            return true;
        }
        context.project.text_var_resolver(token, &context.clock)
    }
}

struct Environment {
    units_to_iu: f64,
    left_top: Xy,
    right_bottom: Xy,
}

fn anchored(point: &PointCoord, increment: Xy, index: i32, environment: &Environment) -> Xy {
    let (x, y) = (point.pos.x + increment.x * f64::from(index), point.pos.y + increment.y * f64::from(index));
    let (lt, rb) = (environment.left_top, environment.right_bottom);
    match point.anchor {
        CornerAnchor::RbCorner => Xy { x: rb.x - x, y: rb.y - y },
        CornerAnchor::RtCorner => Xy { x: rb.x - x, y: lt.y + y },
        CornerAnchor::LbCorner => Xy { x: lt.x + x, y: rb.y - y },
        CornerAnchor::LtCorner => Xy { x: lt.x + x, y: lt.y + y },
    }
}

fn to_iu(point: Xy, environment: &Environment) -> V2 {
    V2::new(ki_round(point.x * environment.units_to_iu), ki_round(point.y * environment.units_to_iu))
}

struct Page {
    min: Xy,
    size: Xy,
}

impl Page {
    fn new(environment: &Environment) -> Page {
        let (lt, rb) = (environment.left_top, environment.right_bottom);
        Page { min: lt, size: Xy { x: rb.x - lt.x, y: rb.y - lt.y } }
    }

    fn merge(&mut self, point: Xy) {
        let end = Xy { x: self.min.x + self.size.x, y: self.min.y + self.size.y };
        self.min = Xy { x: self.min.x.min(point.x), y: self.min.y.min(point.y) };
        let end = Xy { x: end.x.max(point.x), y: end.y.max(point.y) };
        self.size = Xy { x: end.x - self.min.x, y: end.y - self.min.y };
    }

    fn contains(&self, point: Xy) -> bool {
        let (mut rel, mut size) = (Xy { x: point.x - self.min.x, y: point.y - self.min.y }, self.size);
        if size.x < 0.0 {
            size.x = -size.x;
            rel.x += size.x;
        }
        if size.y < 0.0 {
            size.y = -size.y;
            rel.y += size.y;
        }
        rel.x >= 0.0 && rel.y >= 0.0 && rel.x <= size.x && rel.y <= size.y
    }
}

fn polygon_extent(polygons: &DsPolygons) -> (Xy, Xy) {
    let rotated = |corner: &Xy| {
        let truncated = V2D::new(corner.x, corner.y).to_v2();
        rotate_point_i(truncated, Angle::from_degrees(polygons.orient))
    };
    let mut corners = polygons.contours.iter().flatten().map(rotated);
    let Some(first) = corners.next() else { return (Xy::default(), Xy::default()) };
    let (mut min, mut max) = (first, first);
    for corner in corners {
        min = V2::new(min.x.min(corner.x), min.y.min(corner.y));
        max = V2::new(max.x.max(corner.x), max.y.max(corner.y));
    }
    (Xy { x: f64::from(min.x), y: f64::from(min.y) }, Xy { x: f64::from(max.x), y: f64::from(max.y) })
}

fn is_inside_page(item: &DsItem, index: i32, environment: &Environment) -> bool {
    let start = |ii| anchored(&item.pos, item.increment, ii, environment);
    let mut page = Page::new(environment);
    if let DsItemKind::Polygons(polygons) = &item.kind {
        let (min, max) = polygon_extent(polygons);
        let first = start(0);
        page.merge(Xy { x: first.x + min.x, y: first.y + min.y });
        page.merge(Xy { x: first.x + max.x, y: first.y + max.y });
        let position = start(index);
        return page.contains(Xy { x: position.x + min.x, y: position.y + min.y }) && page.contains(Xy { x: position.x + max.x, y: position.y + max.y });
    }
    page.merge(start(0));
    if matches!(item.kind, DsItemKind::Segment | DsItemKind::Rect) {
        page.merge(anchored(&item.end, item.increment, 0, environment));
        if !page.contains(anchored(&item.end, item.increment, index, environment)) {
            return false;
        }
    }
    page.contains(start(index))
}

fn replace_anti_slash_sequence(text: &str) -> (String, bool) {
    let mut result = String::with_capacity(text.len());
    let mut multiline = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                multiline = true;
                result.push(c);
            }
            '\\' => match chars.next() {
                Some('\\') => result.push('\\'),
                Some('n') => {
                    multiline = true;
                    result.push('\n');
                }
                Some(other) => {
                    result.push('\\');
                    result.push(other);
                }
                None => result.push('\\'),
            },
            _ => result.push(c),
        }
    }
    (result, multiline)
}

struct Builder<'a> {
    sheet: &'a DrawingSheet,
    context: &'a SheetContext,
    environment: Environment,
    text: Text<'a>,
}

impl Builder<'_> {
    fn units(&self, mm: f64) -> i32 {
        ki_round(mm * self.environment.units_to_iu)
    }

    fn start_iu(&self, item: &DsItem, index: i32) -> V2 {
        to_iu(anchored(&item.pos, item.increment, index, &self.environment), &self.environment)
    }

    fn end_iu(&self, item: &DsItem, index: i32) -> V2 {
        to_iu(anchored(&item.end, item.increment, index, &self.environment), &self.environment)
    }

    fn repeats<'s>(&'s self, item: &'s DsItem) -> impl Iterator<Item = i32> + 's {
        (0..item.repeat_count).filter(move |&j| j == 0 || is_inside_page(item, j, &self.environment))
    }

    fn segments_and_rects(&self, item_index: usize, item: &DsItem, out: &mut Vec<DrawItem>) {
        let line_width = if item.line_width != 0.0 { item.line_width } else { self.sheet.default_line_width };
        let mut pen_width = self.units(line_width);
        if pen_width == 0 {
            pen_width = self.context.default_pen_width;
        }
        for j in self.repeats(item) {
            let (peer, start, end) = (Peer { item: item_index, index: j }, self.start_iu(item, j), self.end_iu(item, j));
            out.push(match item.kind {
                DsItemKind::Segment => DrawItem::Line(DrawLine { peer, start, end, pen_width }),
                _ => DrawItem::Rect(DrawRect { peer, start, end, pen_width }),
            });
        }
    }

    fn polygons(&self, item_index: usize, item: &DsItem, polygons: &DsPolygons, out: &mut Vec<DrawItem>) {
        let pen_width = self.units(item.line_width);
        for j in self.repeats(item) {
            let start = anchored(&item.pos, item.increment, j, &self.environment);
            let outlines = polygons
                .contours
                .iter()
                .map(|contour| {
                    let mut outline: Vec<V2> = Vec::with_capacity(contour.len());
                    for corner in contour {
                        let rotated = rotate_point_d(crate::font::V2D::new(corner.x, corner.y), Angle::from_degrees(polygons.orient));
                        let units = self.environment.units_to_iu;
                        let point = V2D::new((rotated.x + start.x) * units, (rotated.y + start.y) * units).to_v2();
                        if outline.last() != Some(&point) {
                            outline.push(point);
                        }
                    }
                    outline
                })
                .collect();
            out.push(DrawItem::Polygons(DrawPolygons { peer: Peer { item: item_index, index: j }, position: self.start_iu(item, j), pen_width, outlines }));
        }
    }

    fn bitmap(&self, item_index: usize, item: &DsItem, bitmap: &DsBitmap, out: &mut Vec<DrawItem>) {
        let Some(header) = bitmap.header() else { return };
        let pixel_size_iu = mils_to_iu(self.context) * 1000.0 / f64::from(header.ppi);
        let scaling_factor = pixel_size_iu * bitmap.scale;
        let size = V2::new(ki_round(f64::from(header.width) * scaling_factor), ki_round(f64::from(header.height) * scaling_factor));
        for j in self.repeats(item) {
            let peer = Peer { item: item_index, index: j };
            out.push(DrawItem::Bitmap(DrawBitmap { peer, position: self.start_iu(item, j), pixel_width: header.width, pixel_height: header.height, scaling_factor, size }));
        }
    }

    fn constrained_text_size(&self, text: &DsText, full_text: &str) -> Xy {
        let defaults = self.sheet.default_text_size;
        let mut size = Xy { x: if text.size.x == 0.0 { defaults.x } else { text.size.x }, y: if text.size.y == 0.0 { defaults.y } else { text.size.y } };
        if text.bounding_box_size.x > 0.0 || text.bounding_box_size.y > 0.0 {
            const FSCALE: f64 = 1000.0;
            let probe = self.draw_text(Peer { item: 0, index: 0 }, full_text, V2::ZERO, V2::new(ki_round(size.x * FSCALE), ki_round(size.y * FSCALE)), 0, text, true);
            let rect = probe.text_item().text_box(-1, &Metrics::DEFAULT);
            let measured = Xy { x: f64::from(ki_round(f64::from(rect.width as i32) / FSCALE)), y: f64::from(ki_round(f64::from(rect.height as i32) / FSCALE)) };
            if text.bounding_box_size.x > 0.0 && measured.x > text.bounding_box_size.x {
                size.x *= text.bounding_box_size.x / measured.x;
            }
            if text.bounding_box_size.y > 0.0 && measured.y > text.bounding_box_size.y {
                size.y *= text.bounding_box_size.y / measured.y;
            }
        }
        size
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&self, peer: Peer, full_text: &str, position: V2, size: V2, pen_width: i32, text: &DsText, multiline: bool) -> DrawText {
        DrawText {
            peer,
            text: full_text.to_string(),
            position,
            size,
            pen_width,
            font_face: text.font_face.clone(),
            italic: text.italic,
            bold: text.bold,
            color: text.color,
            halign: text.h_justify,
            valign: text.v_justify,
            angle_degrees: text.orient,
            multiline,
        }
    }

    fn text(&self, item_index: usize, item: &DsItem, text: &DsText, out: &mut Vec<DrawItem>) {
        let line_width = if item.line_width != 0.0 { item.line_width } else { self.sheet.default_text_thickness };
        let mut pen_width = self.units(line_width);
        let (mut full_text, multilines) =
            if self.context.edit_mode { (text.text_base.clone(), false) } else { replace_anti_slash_sequence(&self.text.build_full_text(&text.text_base)) };
        if pen_width == 0 {
            pen_width = self.context.default_pen_width;
        }
        let constrained = self.constrained_text_size(text, &full_text);
        let size = V2::new(self.units(constrained.x), self.units(constrained.y));
        if text.bold {
            pen_width = pen_size_for_bold(size.x.min(size.y));
        }
        for j in self.repeats(item) {
            let peer = Peer { item: item_index, index: j };
            out.push(DrawItem::Text(self.draw_text(peer, &full_text, self.start_iu(item, j), size, pen_width, text, multilines)));
            if item.repeat_count > 1 && !multilines {
                full_text = increment_string(&text.text_base, (j + 1) * item.increment_label, 0).unwrap_or_else(|| text.text_base.clone());
            }
        }
    }
}

pub fn build_draw_items(sheet: &DrawingSheet, page: &PageInfo, title_block: &TitleBlock, context: &SheetContext) -> Vec<DrawItem> {
    let units_to_iu = mils_to_iu(context) / MILS_TO_MM;
    let environment = Environment {
        units_to_iu,
        left_top: Xy { x: sheet.left_margin, y: sheet.top_margin },
        right_bottom: Xy { x: page.width_mils * MILS_TO_MM - sheet.right_margin, y: page.height_mils * MILS_TO_MM - sheet.bottom_margin },
    };
    let text = Text { context, title_block, paper_format: page.type_as_string() };
    let builder = Builder { sheet, context, environment, text };
    let mut out = Vec::new();
    for (index, item) in sheet.items.iter().enumerate() {
        match (item.page_option, context.is_first_page) {
            (PageOption::FirstPageOnly, false) | (PageOption::SubsequentPages, true) => continue,
            _ => {}
        }
        match &item.kind {
            DsItemKind::Segment | DsItemKind::Rect => builder.segments_and_rects(index, item, &mut out),
            DsItemKind::Polygons(polygons) => builder.polygons(index, item, polygons, &mut out),
            DsItemKind::Text(text) => builder.text(index, item, text, &mut out),
            DsItemKind::Bitmap(bitmap) => builder.bitmap(index, item, bitmap, &mut out),
        }
    }
    out
}
