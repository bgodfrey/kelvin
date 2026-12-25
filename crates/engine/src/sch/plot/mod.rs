// Port of KiCad 10.0.8 eeschema/sch_screen.cpp (SCH_SCREEN::Plot), eeschema/sch_render_settings.cpp,
// eeschema/schematic_settings.cpp (the settings that plotting reads) and eeschema/sch_plotter.h (SCH_PLOT_OPTS).

use crate::plot::dxf::DxfUnits;

pub(crate) mod eda_text;
pub(crate) mod field;
mod items;
pub mod job;
mod nets;
pub(crate) mod label;
pub(crate) mod pin;
pub(crate) mod resolve;
pub(crate) mod shape;
pub(crate) mod sheet;
pub mod sym_export;
mod symbol;
mod text;
#[cfg(test)]
mod pdf_pages_tests;
#[cfg(test)]
mod text_vars_tests;
mod xref;
pub use xref::{directive_in_rule_area, Attribute};
#[cfg(test)]
pub(crate) mod xref_tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::sch::{bbox, tree};

use crate::font::Metrics;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::plot::{Plotter, RenderSettings};
use crate::project::project_file::{NetClass, SchematicDrawing};
use crate::settings::color4d::Color4d;
use crate::settings::color_settings::ColorSettings;
use crate::settings::layer_ids::*;

use super::common::{Color, LineStyle};
use super::hierarchy::{Schematic, SheetPath};
use super::items::LineLayer;
use super::label::Label;
use super::screen::{SchItem, Screen};
use super::symbol::{Symbol, Transform};

pub use resolve::ProjectInfo;

pub(crate) const MILS: i32 = 254;
pub(super) const DEFAULT_LINE_WIDTH_MILS: i32 = 6;
const DEFAULT_TEXT_SIZE: i32 = 50;
pub(crate) const DEFAULT_TEXT_OFFSET_RATIO: f64 = 0.15;
const DEFAULT_LABEL_SIZE_RATIO: f64 = 0.375;
const JUNCTION_SIZE_MULT_LIST: [f64; 6] = [0.0, 1.7, 4.0, 6.0, 9.0, 12.0];
const HOPOVER_SIZE_MULT_LIST: [f64; 6] = [0.0, 1.7, 4.0, 6.0, 9.0, 12.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSizeSelect {
    Auto,
    A4,
    A,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchPlotOpts {
    pub plot_all: bool,
    pub plot_drawing_sheet: bool,
    pub plot_pages: Vec<String>,
    pub black_and_white: bool,
    pub use_background_color: bool,
    pub page_size_select: PageSizeSelect,
    pub plot_hop_over: bool,
    pub pdf_property_popups: bool,
    pub pdf_hierarchical_links: bool,
    pub pdf_metadata: bool,
    pub theme: String,
    pub output_directory: String,
    pub output_file: String,
    pub variant: String,
    pub dxf_units: DxfUnits,
}

impl Default for SchPlotOpts {
    fn default() -> SchPlotOpts {
        SchPlotOpts {
            plot_all: true,
            plot_drawing_sheet: true,
            plot_pages: Vec::new(),
            black_and_white: false,
            use_background_color: true,
            page_size_select: PageSizeSelect::Auto,
            plot_hop_over: false,
            pdf_property_popups: false,
            pdf_hierarchical_links: false,
            pdf_metadata: false,
            theme: String::new(),
            output_directory: String::new(),
            output_file: String::new(),
            variant: String::new(),
            dxf_units: DxfUnits::Inch,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EeschemaDrawingDefaults {
    pub default_line_thickness: i32,
    pub default_text_size: i32,
    pub pin_symbol_size: i32,
    pub junction_size_choice: i32,
    pub hop_over_size_choice: i32,
}

impl Default for EeschemaDrawingDefaults {
    fn default() -> EeschemaDrawingDefaults {
        EeschemaDrawingDefaults {
            default_line_thickness: DEFAULT_LINE_WIDTH_MILS,
            default_text_size: DEFAULT_TEXT_SIZE,
            pin_symbol_size: DEFAULT_TEXT_SIZE / 2,
            junction_size_choice: 3,
            hop_over_size_choice: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchematicSettings {
    pub default_line_width: i32,
    pub default_text_size: i32,
    pub label_size_ratio: f64,
    pub text_offset_ratio: f64,
    pub pin_symbol_size: i32,
    pub junction_size_choice: usize,
    pub hop_over_size_choice: usize,
    pub intersheet_refs_show: bool,
    pub intersheet_refs_list_own_page: bool,
    pub intersheet_refs_format_short: bool,
    pub intersheet_refs_prefix: String,
    pub intersheet_refs_suffix: String,
    pub dashed_line_dash_ratio: f64,
    pub dashed_line_gap_ratio: f64,
    pub font_metrics: Metrics,
    pub template_field_names: Vec<String>,
}

fn scaled_mils(value: Option<f64>, default_mils: i32, min_mils: i32, max_mils: i32) -> i32 {
    let mils = value.unwrap_or(f64::from(default_mils));
    let mils = if mils > f64::from(max_mils) || mils < f64::from(min_mils) { f64::from(default_mils) } else { mils };
    crate::geom::util::ki_round(mils * f64::from(MILS))
}

fn ranged(value: Option<f64>, default: f64, min: f64, max: f64) -> f64 {
    match value {
        Some(v) if (min..=max).contains(&v) => v,
        _ => default,
    }
}

impl SchematicSettings {
    pub fn new(app: &EeschemaDrawingDefaults, drawing: &SchematicDrawing) -> SchematicSettings {
        SchematicSettings {
            default_line_width: scaled_mils(drawing.default_line_thickness, app.default_line_thickness, 5, 1000),
            default_text_size: scaled_mils(drawing.default_text_size, app.default_text_size, 5, 1000),
            label_size_ratio: ranged(drawing.label_size_ratio, DEFAULT_LABEL_SIZE_RATIO, 0.0, 2.0),
            text_offset_ratio: ranged(drawing.text_offset_ratio, DEFAULT_TEXT_OFFSET_RATIO, 0.0, 2.0),
            pin_symbol_size: scaled_mils(drawing.pin_symbol_size, app.pin_symbol_size, 0, 1000),
            junction_size_choice: drawing.junction_size_choice.unwrap_or(i64::from(app.junction_size_choice)).clamp(0, 5) as usize,
            hop_over_size_choice: drawing.hop_over_size_choice.unwrap_or(i64::from(app.hop_over_size_choice)).clamp(0, 5) as usize,
            intersheet_refs_show: drawing.intersheets_ref_show.unwrap_or(false),
            intersheet_refs_list_own_page: drawing.intersheets_ref_own_page.unwrap_or(false),
            intersheet_refs_format_short: drawing.intersheets_ref_short.unwrap_or(false),
            intersheet_refs_prefix: drawing.intersheets_ref_prefix.clone().unwrap_or_default(),
            intersheet_refs_suffix: drawing.intersheets_ref_suffix.clone().unwrap_or_default(),
            dashed_line_dash_ratio: drawing.dashed_lines_dash_length_ratio.unwrap_or(12.0),
            dashed_line_gap_ratio: drawing.dashed_lines_gap_length_ratio.unwrap_or(3.0),
            font_metrics: Metrics {
                overbar_height: drawing.overbar_offset_ratio.unwrap_or(Metrics::DEFAULT.overbar_height),
                ..Metrics::DEFAULT
            },
            template_field_names: Vec::new(),
        }
    }

    pub fn junction_size(&self, default_netclass: &NetClassStyle) -> i32 {
        let multiplier = JUNCTION_SIZE_MULT_LIST[self.junction_size_choice];
        crate::geom::util::ki_round(f64::from(default_netclass.wire_width) * multiplier).max(1)
    }

    pub fn hop_over_scale(&self) -> f64 {
        HOPOVER_SIZE_MULT_LIST[self.hop_over_size_choice]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SchRenderSettings {
    pub base: RenderSettings,
    pub background_color: Color4d,
    pub show_hidden_pins: bool,
    pub show_hidden_fields: bool,
    pub show_pin_alt_icons: bool,
    pub override_item_colors: bool,
    pub label_size_ratio: f64,
    pub text_offset_ratio: f64,
    pub pin_symbol_size: i32,
    pub symbol_line_width: i32,
}

impl SchRenderSettings {
    pub fn new(colors: &ColorSettings, settings: &SchematicSettings, default_font: &str, min_pen_width: i32) -> SchRenderSettings {
        let mut base = RenderSettings::default();
        for layer in (SCH_LAYER_ID_START..SCH_LAYER_ID_END).chain(GAL_LAYER_ID_START..GAL_LAYER_ID_END) {
            base.layer_colors.insert(layer, colors.get_color(layer));
        }
        let aux = base.layer_colors[&LAYER_SCHEMATIC_AUX_ITEMS].clone();
        base.layer_colors.insert(LAYER_AUX_ITEMS, aux);
        base.default_pen_width = settings.default_line_width;
        base.dash_length_ratio = settings.dashed_line_dash_ratio;
        base.gap_length_ratio = settings.dashed_line_gap_ratio;
        base.default_font = default_font.to_string();
        base.min_pen_width = min_pen_width;
        base.background_color = colors.get_color(LAYER_SCHEMATIC_BACKGROUND);
        SchRenderSettings {
            background_color: base.background_color.clone(),
            base,
            show_hidden_pins: false,
            show_hidden_fields: false,
            show_pin_alt_icons: false,
            override_item_colors: colors.override_sch_item_colors,
            label_size_ratio: settings.label_size_ratio,
            text_offset_ratio: settings.text_offset_ratio,
            pin_symbol_size: settings.pin_symbol_size,
            symbol_line_width: DEFAULT_LINE_WIDTH_MILS * MILS,
        }
    }

    pub fn layer_color(&self, layer: i32) -> Color4d {
        self.base.layer_color(layer)
    }

    pub fn default_pen_width(&self) -> i32 {
        self.base.default_pen_width
    }

    pub fn min_pen_width(&self) -> i32 {
        self.base.min_pen_width
    }

    pub fn default_font(&self) -> &str {
        &self.base.default_font
    }

    pub fn plot_background(&self, color_mode: bool) -> Color4d {
        if self.background_color == Color4d::UNSPECIFIED || !color_mode { Color4d::WHITE } else { self.background_color.clone() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetClassStyle {
    pub wire_width: i32,
    pub bus_width: i32,
    pub color: Color4d,
    pub line_style: LineStyle,
}

impl NetClassStyle {
    pub fn from_net_class(net_class: &NetClass) -> NetClassStyle {
        let color = net_class.schematic_color.as_deref().map_or(Color4d::UNSPECIFIED, Color4d::from_string);
        let width = |mils: Option<f64>| mils.map_or(-1, |mils| crate::geom::util::ki_round(mils * f64::from(MILS)));
        NetClassStyle {
            wire_width: width(net_class.wire_width),
            bus_width: width(net_class.bus_width),
            color,
            line_style: LineStyle::from_value(net_class.line_style.unwrap_or(0)).or_solid(),
        }
    }
}

impl Default for NetClassStyle {
    fn default() -> NetClassStyle {
        NetClassStyle { wire_width: 6 * MILS, bus_width: 12 * MILS, color: Color4d::UNSPECIFIED, line_style: LineStyle::Solid }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetInfo {
    pub net: Option<String>,
    pub local_name: String,
    pub bus: bool,
    pub members: Vec<String>,
    pub net_class: String,
    pub net_class_name: String,
    pub style: NetClassStyle,
    pub bus_junction: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Connectivity {
    pub default_net_class: NetClassStyle,
    pub items: HashMap<(usize, Kiid), NetInfo>,
}

impl Connectivity {
    pub fn net_class(&self, sheet: usize, item: Kiid) -> &NetClassStyle {
        self.items.get(&(sheet, item)).map_or(&self.default_net_class, |info| &info.style)
    }

    pub fn net(&self, sheet: usize, item: Kiid) -> Option<&NetInfo> {
        self.items.get(&(sheet, item))
    }
}

pub struct PlotContext<'a> {
    pub schematic: &'a Schematic,
    pub sheet_index: usize,
    pub settings: &'a SchematicSettings,
    pub render: &'a SchRenderSettings,
    pub connectivity: &'a Connectivity,
    pub page_refs: &'a BTreeMap<String, BTreeSet<usize>>,
    pub opts: &'a SchPlotOpts,
    pub project: &'a ProjectInfo,
    pub sheet_list: &'a [usize],
    pub earlier_sheet_lists: &'a [Vec<usize>],
    pub label_text_boxes: &'a BTreeMap<(usize, Kiid), Box2I>,
    pub intersheet_ref_boxes: &'a BTreeMap<(usize, Kiid), Box2I>,
    pub virtual_page_override: Option<usize>,
    pub parsed_symbols: &'a BTreeMap<(usize, usize), Symbol>,
}

impl PlotContext<'_> {
    pub fn sheet(&self) -> &SheetPath {
        &self.schematic.hierarchy[self.sheet_index]
    }

    pub fn screen(&self) -> &Screen {
        &self.schematic.screens[self.sheet().screen].screen
    }

    pub fn current_virtual_page(&self) -> usize {
        self.virtual_page_override.unwrap_or(self.sheet().virtual_page_number)
    }

    pub fn plotted_label_text_box(&self, label: &Label, shown: &str) -> Box2I {
        match self.label_text_boxes.get(&(self.sheet().screen, label.uuid)) {
            Some(text_box) => *text_box,
            None => bbox::label_text_box(label, shown, self),
        }
    }

    pub fn variant(&self) -> &str {
        &self.opts.variant
    }

    pub fn net_class(&self, item: Kiid) -> &NetClassStyle {
        self.connectivity.net_class(self.sheet_index, item)
    }

    pub fn net(&self, item: Kiid) -> Option<&NetInfo> {
        self.connectivity.net(self.sheet_index, item)
    }

    pub fn with_sheet(&self, sheet_index: usize) -> Self {
        PlotContext { sheet_index, ..*self }
    }

    pub fn plot_sheets(&self) -> Vec<usize> {
        self.sheet_list.to_vec()
    }
}

pub fn color4d(color: Color) -> Color4d {
    Color4d::new(color.r, color.g, color.b, color.a)
}

pub fn transform_coordinate(transform: &Transform, point: V2) -> V2 {
    V2::new(transform.x1 * point.x + transform.y1 * point.y, transform.x2 * point.x + transform.y2 * point.y)
}

pub fn inverse_transform(transform: &Transform) -> Transform {
    let inverse = crate::geom::transform::Transform::new(transform.x1, transform.y1, transform.x2, transform.y2).inverse_transform();
    Transform { x1: inverse.x1, y1: inverse.y1, x2: inverse.x2, y2: inverse.y2 }
}

pub fn effective_pen_width(pen_width: i32, render: &SchRenderSettings) -> i32 {
    if pen_width < 0 {
        0
    } else if pen_width == 0 {
        render.default_pen_width().max(render.min_pen_width())
    } else {
        pen_width.max(render.min_pen_width())
    }
}

pub fn effective_lib_pen_width(pen_width: i32, render: &SchRenderSettings) -> i32 {
    if pen_width < 0 {
        0
    } else if pen_width == 0 {
        render.symbol_line_width.max(render.min_pen_width())
    } else {
        pen_width.max(render.min_pen_width())
    }
}

const MARKER_TYPE_RANK: u8 = 5;

fn plot_marker(plotter: &mut dyn Plotter, ctx: &PlotContext) {
    plotter.set_current_line_width(effective_pen_width(0, ctx.render), None);
}

fn plot_sort_key(item: &SchItem) -> (u8, i32) {
    let layer = match item {
        SchItem::Line(line) => match line.layer {
            LineLayer::Wire => LAYER_WIRE,
            LineLayer::Bus => LAYER_BUS,
            LineLayer::Notes => LAYER_NOTES,
        },
        SchItem::Label(label) => label::label_layer(label.kind),
        SchItem::Symbol(_) => LAYER_DEVICE,
        SchItem::Sheet(_) => LAYER_SHEET,
        SchItem::Junction(_) => LAYER_JUNCTION,
        SchItem::NoConnect(_) => LAYER_NOCONNECT,
        SchItem::BusEntry(_) => LAYER_WIRE,
        SchItem::RuleArea(_) => LAYER_RULE_AREAS,
        _ => LAYER_NOTES,
    };
    (item.type_rank(), layer)
}

pub(super) fn item_pen_width(item: &SchItem, ctx: &PlotContext) -> i32 {
    match item {
        SchItem::Line(line) => items::line_pen_width(line, ctx),
        SchItem::BusEntry(entry) => items::bus_entry_pen_width(entry, ctx),
        SchItem::NoConnect(_) => ctx.settings.default_line_width.max(1),
        SchItem::Shape(shape) => shape.stroke.width,
        SchItem::RuleArea(area) => area.polyline.stroke.width,
        SchItem::TextBox(text_box) => text_box.stroke.width,
        SchItem::Text(text) => eda_text::effective_text_pen_width(&text.text, 0),
        SchItem::Label(label) => label::label_pen_width(label, ctx),
        SchItem::Sheet(sheet) => sheet::sheet_pen_width(sheet, ctx),
        SchItem::Table(table) => table.border_stroke.width,
        _ => 0,
    }
}

fn plot_item(plotter: &mut dyn Plotter, item: &SchItem, background: bool, ctx: &PlotContext) {
    match item {
        SchItem::Line(line) => items::plot_line(plotter, line, background, ctx),
        SchItem::Junction(junction) => items::plot_junction(plotter, junction, background, ctx),
        SchItem::NoConnect(no_connect) => items::plot_no_connect(plotter, no_connect, background, ctx),
        SchItem::BusEntry(entry) => items::plot_bus_entry(plotter, entry, background, ctx),
        SchItem::Bitmap(bitmap) => items::plot_bitmap(plotter, bitmap, background, ctx),
        SchItem::Shape(shape) => shape::plot_sch_shape(plotter, shape, background, ctx),
        SchItem::RuleArea(area) => shape::plot_rule_area(plotter, area, background, ctx),
        SchItem::Text(text) => text::plot_text(plotter, text, background, ctx),
        SchItem::TextBox(text_box) => text::plot_text_box(plotter, text_box, background, ctx),
        SchItem::Table(table) => text::plot_table(plotter, table, background, ctx),
        SchItem::Label(label) => label::plot_label(plotter, label, background, ctx),
        SchItem::Sheet(sheet) => sheet::plot_sheet(plotter, sheet, background, ctx),
        SchItem::Symbol(symbol) => symbol::plot_symbol(plotter, symbol, background, ctx),
        SchItem::Group(_) => {}
    }
}

pub struct PlotOrder {
    pub bitmaps: Vec<usize>,
    pub other: Vec<usize>,
    pub overlapping: Vec<usize>,
    pub junctions: Vec<usize>,
}

pub fn plot_order(ctx: &PlotContext, tree: &tree::ScreenTree) -> PlotOrder {
    let screen = ctx.screen();
    let mut order = PlotOrder { bitmaps: Vec::new(), other: Vec::new(), overlapping: Vec::new(), junctions: Vec::new() };
    for index in tree.items_and_markers() {
        let Some(item) = screen.items.get(index) else {
            order.other.push(index);
            continue;
        };
        match item {
            SchItem::Junction(_) => order.junctions.push(index),
            SchItem::Bitmap(_) => order.bitmaps.push(index),
            _ => order.other.push(index),
        }
        if let SchItem::Symbol(symbol) = item {
            let bbox = bbox::item_bbox(&SchItem::Symbol(tree::plotted_symbol(symbol, ctx)), true, ctx);
            if tree.overlapping(bbox::SCH_SYMBOL_T, &bbox).iter().any(|&other| other != index) {
                order.overlapping.push(index);
            }
        }
    }
    crate::geom::stl_sort::sort_by(&mut order.other, |&a, &b| {
        let key = |index: usize| screen.items.get(index).map_or((MARKER_TYPE_RANK, LAYER_WIRE), plot_sort_key);
        let (a, b) = (key(a), key(b));
        if a.0 == b.0 { a.1 > b.1 } else { a.0 > b.0 }
    });
    order
}

pub fn plot_screen_item(plotter: &mut dyn Plotter, item: &SchItem, background: bool, ctx: &PlotContext) {
    plotter.set_current_line_width(effective_pen_width(item_pen_width(item, ctx), ctx.render), None);
    plot_item(plotter, item, background, ctx);
}

pub fn plot_screen(plotter: &mut dyn Plotter, ctx: &PlotContext) {
    let tree = tree::ScreenTree::at_plot(ctx);
    let order = plot_order(ctx, &tree);
    plot_screen_in_order(plotter, ctx, &tree, &order);
}

pub fn plot_screen_in_order(plotter: &mut dyn Plotter, ctx: &PlotContext, tree: &tree::ScreenTree, order: &PlotOrder) {
    plot_screen_bitmaps(plotter, ctx, order);
    plot_screen_after_bitmaps(plotter, ctx, tree, order);
}

pub fn plot_screen_bitmaps(plotter: &mut dyn Plotter, ctx: &PlotContext, order: &PlotOrder) {
    let items = &ctx.screen().items;
    for &index in &order.bitmaps {
        plot_screen_item(plotter, &items[index], true, ctx);
    }
}

pub fn plot_screen_after_bitmaps(plotter: &mut dyn Plotter, ctx: &PlotContext, tree: &tree::ScreenTree, order: &PlotOrder) {
    let items = &ctx.screen().items;
    for &index in &order.other {
        match items.get(index) {
            Some(item) => plot_screen_item(plotter, item, true, ctx),
            None => plot_marker(plotter, ctx),
        }
    }
    for &index in &order.other {
        let Some(item) = items.get(index) else {
            plot_marker(plotter, ctx);
            continue;
        };
        match item {
            SchItem::Line(line) if line.layer != LineLayer::Notes && ctx.opts.plot_hop_over => {
                let overlapping = tree.overlapping(bbox::SCH_LINE_T, &items::line_bbox(line, ctx)).into_iter().filter_map(|other| match &items[other] {
                    SchItem::Line(other) => Some(other),
                    _ => None,
                });
                items::plot_line_with_hops(plotter, line, overlapping, ctx);
            }
            item => plot_screen_item(plotter, item, false, ctx),
        }
    }
    for &index in &order.overlapping {
        let SchItem::Symbol(symbol) = &items[index] else { unreachable!("an overlapping item is a symbol") };
        symbol::plot_overlapping_symbol(plotter, symbol, ctx);
    }
    for &index in &order.junctions {
        plot_screen_item(plotter, &items[index], false, ctx);
    }
}
