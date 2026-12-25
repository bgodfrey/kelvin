// Port of KiCad 10.0.8 common/plotters/DXF_plotter.cpp and include/plotters/plotter_dxf.h.

use crate::font::{Font, Metrics, TextAttributes};
use crate::geom::box2::Box2I;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::convert_basic_shapes_to_polygon::{transform_oval_to_polygon, transform_round_chamfered_rect_to_polygon};
use crate::geom::eda_angle::{ANGLE_90, EdaAngle};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::trigo::{rotate_point, rotate_point_around};
use crate::geom::{V2, V2D};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;

use super::dxf_colors::{DXF_COLOR_NAMES, DXF_COLOR_VALUES};
use super::fmt::{fixed, general};
use super::plotter::{self, FillT, HAlign, PlotData, PlotFormat, PlotTextMode, Plotter, PlotterBase, TextSpec, VAlign};
use super::DO_NOT_SET_LINE_WIDTH;

const DXF_OBLIQUE_ANGLE: f64 = 15.0;
const DXF_LINE_WIDTH: i32 = DO_NOT_SET_LINE_WIDTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DxfUnits {
    Inch,
    Mm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DxfLayerOutputMode {
    LayerName,
    CurrentLayerName,
    LayerColorName,
    CurrentLayerColorName,
}

struct DxfLayout {
    name: &'static str,
    block_name: &'static str,
    block_record_handle: String,
    layout_handle: String,
    is_paper_space: bool,
}

fn dxf_line_type(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Default | LineStyle::Solid => "CONTINUOUS",
        LineStyle::Dash => "DASHED",
        LineStyle::Dot => "DOTTED",
        LineStyle::DashDot => "DASHDOT",
        LineStyle::DashDotDot => "DIVIDE",
    }
}

fn format_coord(value: f64) -> String {
    let mut text = fixed(value, 16);
    text.truncate(text.trim_end_matches('0').len());
    text
}

use crate::ctext::to_v2i;

pub fn find_nearest_legacy_color(r: i32, g: i32, b: i32) -> usize {
    let mut nearest = 0;
    let mut nearest_distance = i32::MAX;
    for (index, &(blue, green, red)) in DXF_COLOR_VALUES.iter().enumerate() {
        let distance = (r - red) * (r - red) + (g - green) * (g - green) + (b - blue) * (b - blue);
        if distance < nearest_distance {
            nearest_distance = distance;
            nearest = index;
        }
    }
    nearest
}

fn legacy_color_name(color: &Color4d) -> &'static str {
    DXF_COLOR_NAMES[find_nearest_legacy_color((color.r * 255.0) as i32, (color.g * 255.0) as i32, (color.b * 255.0) as i32)].0
}

pub struct DxfPlotter {
    pub base: PlotterBase,
    pub text_as_lines: bool,
    current_color: Color4d,
    current_line_type: LineStyle,
    plot_units: DxfUnits,
    unit_scaling_factor: f64,
    measurement_directive: u32,
    ins_units: u32,
    handle: u64,
    model_space_handle: String,
    dxf_layouts: Vec<DxfLayout>,
    named_object_dict_handle: String,
    layout_dict_handle: String,
    plot_style_name_dict_handle: String,
    plot_style_normal_handle: String,
    pub layers_to_export: Vec<(i32, String)>,
    sketch: bool,
}

impl DxfPlotter {
    pub fn set_sketch(&mut self, sketch: bool) {
        self.sketch = sketch;
    }

    pub fn new() -> DxfPlotter {
        let mut plotter = DxfPlotter {
            base: PlotterBase::default(),
            text_as_lines: true,
            current_color: Color4d::BLACK,
            current_line_type: LineStyle::Solid,
            plot_units: DxfUnits::Inch,
            unit_scaling_factor: 0.0,
            measurement_directive: 0,
            ins_units: 0,
            handle: 0,
            model_space_handle: String::new(),
            dxf_layouts: Vec::new(),
            named_object_dict_handle: String::new(),
            layout_dict_handle: String::new(),
            plot_style_name_dict_handle: String::new(),
            plot_style_normal_handle: String::new(),
            layers_to_export: Vec::new(),
            sketch: false,
        };
        plotter.set_units(DxfUnits::Inch);
        plotter
    }

    pub fn set_units(&mut self, unit: DxfUnits) {
        self.plot_units = unit;
        match unit {
            DxfUnits::Mm => {
                self.unit_scaling_factor = 0.00254;
                self.measurement_directive = 1;
                self.ins_units = 4;
            }
            DxfUnits::Inch => {
                self.unit_scaling_factor = 0.0001;
                self.measurement_directive = 0;
                self.ins_units = 1;
            }
        }
    }

    pub fn units(&self) -> DxfUnits {
        self.plot_units
    }

    pub fn current_layer_name(&self, mode: DxfLayerOutputMode, layer_id: Option<i32>) -> String {
        let actual_layer_id = layer_id.unwrap_or(self.base.layer);
        match mode {
            DxfLayerOutputMode::LayerName | DxfLayerOutputMode::CurrentLayerName => {
                if self.layers_to_export.is_empty() {
                    let color = if mode == DxfLayerOutputMode::CurrentLayerName {
                        self.current_color.clone()
                    } else {
                        self.base.render_settings.layer_color(actual_layer_id)
                    };
                    return legacy_color_name(&color).to_string();
                }
                self.layers_to_export
                    .iter()
                    .find(|(id, _)| *id == actual_layer_id)
                    .map_or_else(|| "BLACK".to_string(), |(_, name)| name.clone())
            }
            DxfLayerOutputMode::LayerColorName | DxfLayerOutputMode::CurrentLayerColorName => {
                let layer = if mode == DxfLayerOutputMode::CurrentLayerColorName { self.base.layer } else { actual_layer_id };
                legacy_color_name(&self.base.render_settings.layer_color(layer)).to_string()
            }
        }
    }

    fn layer(&self) -> String {
        self.current_layer_name(DxfLayerOutputMode::CurrentLayerName, None)
    }

    fn next_handle(&mut self) -> String {
        self.handle += 1;
        format!("{:X}", self.handle)
    }

    fn emit_entity_handle(&mut self, entity_type: &str, subclass: Option<&str>, layer_name: &str, owner: &str) -> String {
        let handle = self.next_handle();
        let owner = if owner.is_empty() { self.model_space_handle.clone() } else { owner.to_string() };
        let mut s = format!("  0\n{entity_type}\n  5\n{handle}\n330\n{owner}\n100\nAcDbEntity\n  8\n{layer_name}\n");
        if let Some(subclass) = subclass {
            s.push_str(&format!("100\n{subclass}\n"));
        }
        self.base.write(&s);
        handle
    }

    fn emit_symbol_table_header(&mut self, table_name: &str, count: i32) -> String {
        let handle = self.next_handle();
        let s = format!("  0\nTABLE\n  2\n{table_name}\n  5\n{handle}\n330\n0\n100\nAcDbSymbolTable\n 70\n{count}\n");
        self.base.write(&s);
        handle
    }

    fn emit_point(&mut self, pos: V2) {
        let layer = self.layer();
        let point_dev = self.base.user_to_device_coordinates(pos);
        self.emit_entity_handle("POINT", Some("AcDbPoint"), &layer, "");
        let s = format!(" 10\n{}\n 20\n{}\n 30\n0\n", format_coord(point_dev.x), format_coord(point_dev.y));
        self.base.write(&s);
    }

    fn write_objects_section(&mut self) {
        let acad_group_dict_handle = self.next_handle();
        let s = format!(
            "  0\nSECTION\n  2\nOBJECTS\n  0\nDICTIONARY\n  5\n{}\n330\n0\n100\nAcDbDictionary\n281\n1\n  3\nACAD_GROUP\n350\n{}\n  3\nACAD_LAYOUT\n350\n{}\n  3\nACAD_PLOTSTYLENAME\n350\n{}\n",
            self.named_object_dict_handle, acad_group_dict_handle, self.layout_dict_handle, self.plot_style_name_dict_handle
        );
        self.base.write(&s);
        let s = format!(
            "  0\nDICTIONARY\n  5\n{}\n330\n{}\n100\nAcDbDictionary\n281\n1\n",
            acad_group_dict_handle, self.named_object_dict_handle
        );
        self.base.write(&s);
        let s = format!(
            "  0\nACDBDICTIONARYWDFLT\n  5\n{}\n330\n{}\n100\nAcDbDictionary\n281\n1\n  3\nNormal\n350\n{}\n100\nAcDbDictionaryWithDefault\n340\n{}\n",
            self.plot_style_name_dict_handle, self.named_object_dict_handle, self.plot_style_normal_handle, self.plot_style_normal_handle
        );
        self.base.write(&s);
        let s = format!("  0\nACDBPLACEHOLDER\n  5\n{}\n330\n{}\n", self.plot_style_normal_handle, self.plot_style_name_dict_handle);
        self.base.write(&s);
        let mut s = format!(
            "  0\nDICTIONARY\n  5\n{}\n330\n{}\n100\nAcDbDictionary\n281\n1\n",
            self.layout_dict_handle, self.named_object_dict_handle
        );
        for layout in &self.dxf_layouts {
            s.push_str(&format!("  3\n{}\n350\n{}\n", layout.name, layout.layout_handle));
        }
        const PAPER_NAME: &str = "A3";
        const PAPER_WIDTH_MM: f64 = 420.0;
        const PAPER_HEIGHT_MM: f64 = 297.0;
        const PLOT_FLAG_MODELTYPE: i32 = 1024;
        for (i, layout) in self.dxf_layouts.iter().enumerate() {
            let plot_layout_flag = if layout.is_paper_space { 0 } else { PLOT_FLAG_MODELTYPE };
            s.push_str(&format!(
                "  0\nLAYOUT\n  5\n{}\n330\n{}\n100\nAcDbPlotSettings\n  1\n\n  2\nnone_device\n  4\n{}\n  6\n\n \
40\n0.0\n 41\n0.0\n 42\n0.0\n 43\n0.0\n 44\n{:.1}\n 45\n{:.1}\n 46\n0.0\n 47\n0.0\n 48\n0.0\n 49\n0.0\n\
140\n0.0\n141\n0.0\n142\n1.0\n143\n1.0\n 70\n{}\n 72\n1\n 73\n0\n 74\n5\n  7\n\n 75\n16\n 76\n0\n 77\n2\n 78\n300\n\
147\n1.0\n148\n0.0\n149\n0.0\n100\nAcDbLayout\n  1\n{}\n 70\n1\n 71\n{}\n 10\n0.0\n 20\n0.0\n 11\n{:.1}\n 21\n{:.1}\n \
12\n0.0\n 22\n0.0\n 32\n0.0\n 14\n1e+20\n 24\n1e+20\n 34\n1e+20\n 15\n-1e+20\n 25\n-1e+20\n 35\n-1e+20\n146\n0.0\n \
13\n0.0\n 23\n0.0\n 33\n0.0\n 16\n1.0\n 26\n0.0\n 36\n0.0\n 17\n0.0\n 27\n1.0\n 37\n0.0\n 76\n0\n330\n{}\n",
                layout.layout_handle,
                self.layout_dict_handle,
                PAPER_NAME,
                PAPER_WIDTH_MM,
                PAPER_HEIGHT_MM,
                plot_layout_flag,
                layout.name,
                i,
                PAPER_WIDTH_MM,
                PAPER_HEIGHT_MM,
                layout.block_record_handle
            ));
        }
        s.push_str("  0\nENDSEC\n");
        self.base.write(&s);
    }

    fn plot_one_line_of_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes) {
        let origin_dev = self.base.user_to_device_coordinates(pos);
        self.set_color(color);
        let layer = self.layer();
        let size_dev = self.base.user_to_device_size_v(attributes.size);
        let h_code = match attributes.halign {
            HAlign::Left => 0,
            HAlign::Center => 1,
            HAlign::Right => 2,
        };
        let v_code = match attributes.valign {
            VAlign::Top => 3,
            VAlign::Center => 2,
            VAlign::Bottom => 1,
        };
        let text_style = match (attributes.bold, attributes.italic) {
            (true, true) => "KICADBI",
            (true, false) => "KICADB",
            (false, true) => "KICADI",
            (false, false) => "KICAD",
        };
        self.emit_entity_handle("TEXT", Some("AcDbText"), &layer, "");
        let s = format!(
            " 10\n{}\n 20\n{}\n 30\n0\n 40\n{}\n",
            format_coord(origin_dev.x),
            format_coord(origin_dev.y),
            format_coord(size_dev.y)
        );
        self.base.write(&s);
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut bytes = b"  1\n".to_vec();
        let mut brace_nesting = 0;
        let mut overbar_depth = -1;
        let mut i = 0;
        while i < units.len() {
            let ch = units[i];
            if ch > 255 {
                bytes.push(b'?');
            } else if ch == u16::from(b'~') && units.get(i + 1) == Some(&u16::from(b'{')) {
                bytes.extend_from_slice(b"%%o");
                overbar_depth = brace_nesting;
                i += 2;
                continue;
            } else {
                if ch == u16::from(b'{') {
                    brace_nesting += 1;
                } else if ch == u16::from(b'}') {
                    if brace_nesting > 0 {
                        brace_nesting -= 1;
                    }
                    if brace_nesting == overbar_depth {
                        bytes.extend_from_slice(b"%%O");
                        overbar_depth = -1;
                        i += 1;
                        continue;
                    }
                }
                bytes.push(ch as u8);
            }
            i += 1;
        }
        bytes.push(b'\n');
        self.base.out.extend_from_slice(&bytes);
        let s = format!(
            " 50\n{:.8}\n 41\n{}\n 51\n{:.8}\n  7\n{}\n 71\n{}\n 72\n{}\n 11\n{}\n 21\n{}\n 31\n0\n100\nAcDbText\n 73\n{}\n",
            attributes.angle.degrees,
            format_coord((size_dev.x / size_dev.y).abs()),
            if attributes.italic { DXF_OBLIQUE_ANGLE } else { 0.0 },
            text_style,
            if attributes.mirrored { 2 } else { 0 },
            h_code,
            format_coord(origin_dev.x),
            format_coord(origin_dev.y),
            v_code
        );
        self.base.write(&s);
    }
}

impl Default for DxfPlotter {
    fn default() -> DxfPlotter {
        DxfPlotter::new()
    }
}

fn contains_non_ascii_chars(text: &str) -> bool {
    text.encode_utf16().any(|ch| ch > 255)
}

fn needs_graphic_text(as_lines: bool, text: &str, multiline: bool) -> bool {
    let process_super_sub = text.contains("^{") || text.contains("_{");
    as_lines || contains_non_ascii_chars(text) || multiline || process_super_sub
}

impl Plotter for DxfPlotter {
    fn base(&self) -> &PlotterBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut PlotterBase {
        &mut self.base
    }

    fn plotter_type(&self) -> PlotFormat {
        PlotFormat::Dxf
    }

    fn set_text_mode(&mut self, mode: PlotTextMode) {
        if mode != PlotTextMode::Default {
            self.text_as_lines = mode != PlotTextMode::Native;
        }
    }

    fn set_viewport(&mut self, offset: V2, ius_per_decimil: f64, scale: f64, _mirror: bool) {
        self.base.plot_offset = offset;
        self.base.plot_scale = scale;
        self.base.paper_size = V2::ZERO;
        self.base.ius_per_decimil = ius_per_decimil;
        self.base.iu_per_device_unit = 1.0 / ius_per_decimil;
        self.base.iu_per_device_unit *= self.unit_scaling_factor;
        self.base.plot_mirror = false;
        self.current_color = Color4d::BLACK;
    }

    fn set_current_line_width(&mut self, _width: i32, _data: PlotData) {
        self.base.current_pen_width = 0;
    }

    fn set_color(&mut self, color: &Color4d) {
        if self.base.color_mode || *color == Color4d::BLACK || *color == Color4d::WHITE {
            self.current_color = color.clone();
        } else {
            self.current_color = Color4d::BLACK;
        }
    }

    fn set_dash(&mut self, _line_width: i32, line_style: LineStyle) {
        self.current_line_type = line_style;
    }

    fn start_plot(&mut self, _page_number: &str) -> bool {
        self.handle = 0;
        self.model_space_handle.clear();
        let s = format!(
            "  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1018\n  9\n$HANDSEED\n  5\nFFFFFFFF\n  9\n$ANGBASE\n  50\n0.0\n  9\n\
$ANGDIR\n  70\n1\n  9\n$MEASUREMENT\n  70\n{}\n  9\n$INSUNITS\n  70\n{}\n  0\nENDSEC\n",
            self.measurement_directive, self.ins_units
        );
        self.base.write(&s);
        self.base.write("  0\nSECTION\n  2\nTABLES\n");
        let appid_table_handle = self.emit_symbol_table_header("APPID", 1);
        let handle = self.next_handle();
        let s = format!(
            "  0\nAPPID\n  5\n{handle}\n330\n{appid_table_handle}\n100\nAcDbSymbolTableRecord\n100\nAcDbRegAppTableRecord\n  2\nACAD\n 70\n0\n  0\nENDTAB\n"
        );
        self.base.write(&s);

        const LTYPES: [(&str, &str, i32, f64, &str); 6] = [
            ("ByBlock", "", 0, 0.0, ""),
            ("ByLayer", "", 0, 0.0, ""),
            ("CONTINUOUS", "Solid line", 0, 0.0, ""),
            ("DASHDOT", "Dash Dot ____ _ ____ _", 4, 2.0, " 49\n1.25\n 74\n0\n 49\n-0.25\n 74\n0\n 49\n0.25\n 74\n0\n 49\n-0.25\n 74\n0\n"),
            ("DASHED", "Dashed __ __ __ __ __", 2, 0.75, " 49\n0.5\n 74\n0\n 49\n-0.25\n 74\n0\n"),
            ("DOTTED", "Dotted .  .  .  .", 2, 0.2, " 49\n0.0\n 74\n0\n 49\n-0.2\n 74\n0\n"),
        ];
        let ltype_table_handle = self.emit_symbol_table_header("LTYPE", LTYPES.len() as i32);
        for (name, description, element_count, pattern_length, dashes) in LTYPES {
            let handle = self.next_handle();
            let s = format!(
                "  0\nLTYPE\n  5\n{handle}\n330\n{ltype_table_handle}\n100\nAcDbSymbolTableRecord\n100\nAcDbLinetypeTableRecord\n  2\n{name}\n \
70\n0\n  3\n{description}\n 72\n65\n 73\n{element_count}\n 40\n{pattern_length}\n{dashes}"
            );
            self.base.write(&s);
        }
        self.base.write("  0\nENDTAB\n");

        let style_table_handle = self.emit_symbol_table_header("STYLE", 4);
        for (i, style_name) in ["KICAD", "KICADB", "KICADI", "KICADBI"].iter().enumerate() {
            let handle = self.next_handle();
            let oblique = if i < 2 { 0.0 } else { DXF_OBLIQUE_ANGLE };
            let s = format!(
                "  0\nSTYLE\n  5\n{handle}\n330\n{style_table_handle}\n100\nAcDbSymbolTableRecord\n100\nAcDbTextStyleTableRecord\n  2\n{style_name}\n \
70\n0\n 40\n0\n 41\n1\n 42\n1\n 50\n{}\n 71\n0\n  3\nisocp.shx\n",
                general(oblique, 6)
            );
            self.base.write(&s);
        }
        self.base.write("  0\nENDTAB\n");

        let mut num_layers = if self.layers_to_export.is_empty() { DXF_COLOR_NAMES.len() as i32 } else { self.layers_to_export.len() as i32 };
        if !self.base.color_mode && self.layers_to_export.is_empty() {
            num_layers = 1;
        }
        let layer_table_handle = self.emit_symbol_table_header("LAYER", num_layers + 1);
        self.plot_style_normal_handle = self.next_handle();
        self.plot_style_name_dict_handle = self.next_handle();
        let handle = self.next_handle();
        let s = format!(
            "  0\nLAYER\n  5\n{handle}\n330\n{layer_table_handle}\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n  2\n0\n 70\n0\n 62\n7\n  6\nCONTINUOUS\n390\n{}\n",
            self.plot_style_normal_handle
        );
        self.base.write(&s);
        let mut actual_color = None;
        for i in 0..num_layers as usize {
            let (layer_name, color_number) = if !self.layers_to_export.is_empty() {
                let layer_id = self.layers_to_export[i].0;
                let layer_name = self.current_layer_name(DxfLayerOutputMode::LayerName, Some(layer_id));
                let color_name = self.current_layer_name(DxfLayerOutputMode::LayerColorName, Some(layer_id));
                let color_number = DXF_COLOR_NAMES.iter().find(|(name, _)| *name == color_name).map_or(7, |&(_, index)| index);
                actual_color = Some(self.base.render_settings.layer_color(layer_id));
                (layer_name, color_number)
            } else {
                (DXF_COLOR_NAMES[i].0.to_string(), DXF_COLOR_NAMES[i].1)
            };
            let handle = self.next_handle();
            let mut s = format!(
                "  0\nLAYER\n  5\n{handle}\n330\n{layer_table_handle}\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n  2\n{layer_name}\n 70\n0\n 62\n{color_number}\n"
            );
            if let Some(color) = &actual_color {
                let (r, g, b) = ((color.r * 255.0) as i32, (color.g * 255.0) as i32, (color.b * 255.0) as i32);
                s.push_str(&format!("420\n{}\n", (r << 16) | (g << 8) | b));
            }
            s.push_str(&format!("  6\nCONTINUOUS\n390\n{}\n", self.plot_style_normal_handle));
            self.base.write(&s);
        }
        self.base.write("  0\nENDTAB\n");
        for table_name in ["VPORT", "VIEW", "UCS"] {
            self.emit_symbol_table_header(table_name, 0);
            self.base.write("  0\nENDTAB\n");
        }
        let dimstyle_table_handle = self.emit_symbol_table_header("DIMSTYLE", 1);
        let handle = self.next_handle();
        let s = format!(
            "100\nAcDbDimStyleTable\n 71\n0\n  0\nDIMSTYLE\n105\n{handle}\n330\n{dimstyle_table_handle}\n100\nAcDbSymbolTableRecord\n\
100\nAcDbDimStyleTableRecord\n  2\nStandard\n 70\n0\n  0\nENDTAB\n"
        );
        self.base.write(&s);

        let block_record_table_handle = self.emit_symbol_table_header("BLOCK_RECORD", 3);
        self.model_space_handle = self.next_handle();
        let paper_space_br = self.next_handle();
        let paper_space0_br = self.next_handle();
        let model_layout = self.next_handle();
        let paper_layout = self.next_handle();
        let paper0_layout = self.next_handle();
        self.dxf_layouts = vec![
            DxfLayout {
                name: "Model",
                block_name: "*Model_Space",
                block_record_handle: self.model_space_handle.clone(),
                layout_handle: model_layout,
                is_paper_space: false,
            },
            DxfLayout { name: "Layout1", block_name: "*Paper_Space", block_record_handle: paper_space_br, layout_handle: paper_layout, is_paper_space: true },
            DxfLayout { name: "Layout2", block_name: "*Paper_Space0", block_record_handle: paper_space0_br, layout_handle: paper0_layout, is_paper_space: true },
        ];
        self.named_object_dict_handle = self.next_handle();
        self.layout_dict_handle = self.next_handle();
        let mut s = String::new();
        for layout in &self.dxf_layouts {
            s.push_str(&format!(
                "  0\nBLOCK_RECORD\n  5\n{}\n330\n{}\n100\nAcDbSymbolTableRecord\n100\nAcDbBlockTableRecord\n  2\n{}\n340\n{}\n 70\n0\n280\n1\n281\n0\n",
                layout.block_record_handle, block_record_table_handle, layout.block_name, layout.layout_handle
            ));
        }
        s.push_str("  0\nENDTAB\n  0\nENDSEC\n");
        s.push_str("  0\nSECTION\n  2\nBLOCKS\n");
        self.base.write(&s);
        for index in 0..self.dxf_layouts.len() {
            let end = self.next_handle();
            let begin = self.next_handle();
            let layout = &self.dxf_layouts[index];
            let paper = if layout.is_paper_space { " 67\n1\n" } else { "" };
            // Forced by MSVC: it evaluates the arguments of KiCad's fmt::print from right to left.
            let s = format!(
                "  0\nBLOCK\n  5\n{begin}\n330\n{}\n100\nAcDbEntity\n{paper}  8\n0\n100\nAcDbBlockBegin\n  2\n{}\n 70\n0\n 10\n0.0\n 20\n0.0\n 30\n0.0\n  \
3\n{}\n  1\n\n  0\nENDBLK\n  5\n{end}\n330\n{}\n100\nAcDbEntity\n{paper}  8\n0\n100\nAcDbBlockEnd\n",
                layout.block_record_handle, layout.block_name, layout.block_name, layout.block_record_handle
            );
            self.base.write(&s);
        }
        self.base.write("  0\nENDSEC\n");
        self.base.write("  0\nSECTION\n  2\nENTITIES\n");
        true
    }

    fn end_plot(&mut self) -> bool {
        self.base.write("  0\nENDSEC\n");
        self.write_objects_section();
        self.base.write("  0\nEOF\n");
        true
    }

    fn rect(&mut self, p1: V2, p2: V2, fill: FillT, width: i32, corner_radius: i32) {
        if corner_radius > 0 {
            let mut bbox = Box2I::from_size(p1, V2::new(p2.x - p1.x, p2.y - p1.y));
            bbox.normalize();
            let mut rect = ShapeRect::from_box(&bbox);
            rect.set_radius(corner_radius);
            self.plot_poly_chain(&rect.outline(), fill, width, None);
            return;
        }
        if p1 != p2 {
            self.move_to(p1);
            self.line_to(V2::new(p1.x, p2.y));
            self.line_to(V2::new(p2.x, p2.y));
            self.line_to(V2::new(p2.x, p1.y));
            self.finish_to(V2::new(p1.x, p1.y));
        } else {
            self.emit_point(p1);
        }
    }

    fn circle(&mut self, centre: V2, diameter: i32, fill: FillT, _width: i32) {
        let radius = self.base.user_to_device_size(f64::from(diameter / 2));
        let centre_dev = self.base.user_to_device_coordinates(centre);
        let layer = self.layer();
        if radius > 0.0 {
            if fill == FillT::NoFill {
                self.emit_entity_handle("CIRCLE", Some("AcDbCircle"), &layer, "");
                let s = format!(
                    " 10\n{}\n 20\n{}\n 30\n0\n 40\n{}\n",
                    format_coord(centre_dev.x),
                    format_coord(centre_dev.y),
                    format_coord(radius)
                );
                self.base.write(&s);
            } else if fill == FillT::FilledShape {
                let r = radius * 0.5;
                let poly_handle = self.emit_entity_handle("POLYLINE", Some("AcDb2dPolyline"), &layer, "");
                let r_str = format_coord(radius);
                let s = format!(" 66\n1\n 10\n0\n 20\n0\n 30\n0\n 70\n1\n 40\n{r_str}\n 41\n{r_str}\n");
                self.base.write(&s);
                for offset in [-r, r] {
                    self.emit_entity_handle("VERTEX", Some("AcDbVertex"), &layer, &poly_handle);
                    let s = format!(
                        "100\nAcDb2dVertex\n 10\n{}\n 20\n{}\n 30\n0\n 42\n1.0\n",
                        format_coord(centre_dev.x + offset),
                        format_coord(centre_dev.y)
                    );
                    self.base.write(&s);
                }
                self.emit_entity_handle("SEQEND", None, &layer, &poly_handle);
            }
        } else {
            self.emit_point(centre);
        }
    }

    fn arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, _fill: FillT, _width: i32) {
        if radius <= 0.0 {
            return;
        }
        let mut start = -start_angle;
        let mut end = start - angle;
        if end < start {
            std::mem::swap(&mut start, &mut end);
        }
        let centre_device = self.base.user_to_device_coordinates(to_v2i(center));
        let radius_device = self.base.user_to_device_size(radius);
        let layer = self.layer();
        self.emit_entity_handle("ARC", Some("AcDbCircle"), &layer, "");
        let s = format!(
            " 10\n{}\n 20\n{}\n 30\n0\n 40\n{}\n100\nAcDbArc\n 50\n{:.8}\n 51\n{:.8}\n",
            format_coord(centre_device.x),
            format_coord(centre_device.y),
            format_coord(radius_device),
            start.as_degrees(),
            end.as_degrees()
        );
        self.base.write(&s);
    }

    fn plot_poly(&mut self, corner_list: &[V2], fill: FillT, width: i32, _data: PlotData) {
        if corner_list.len() <= 1 {
            return;
        }
        let last = corner_list.len() - 1;
        if width <= 0 || fill == FillT::NoFill {
            self.move_to(corner_list[0]);
            for corner in &corner_list[1..] {
                self.line_to(*corner);
            }
            if fill != FillT::NoFill && corner_list[last] != corner_list[0] {
                self.line_to(corner_list[0]);
            }
            self.pen_finish();
            return;
        }
        let mut buffer_outline = ShapePolySet::new();
        let mut buffer_polybase = ShapePolySet::new();
        buffer_polybase.new_outline();
        let error = self.base.plotter_arc_high_def();
        for &[start, end] in corner_list.array_windows() {
            transform_oval_to_polygon(&mut buffer_outline, start, end, width, error, ErrorLoc::Inside, 0);
        }
        for corner in corner_list {
            buffer_polybase.append(*corner, -1, -1);
        }
        buffer_polybase.boolean_add(&buffer_outline);
        buffer_polybase.fracture(true);
        if buffer_polybase.outline_count() < 1 {
            return;
        }
        let path = buffer_polybase.coutline(0).clone();
        if path.point_count() < 2 {
            return;
        }
        let start_point = path.cpoint(0);
        self.move_to(start_point);
        for ii in 1..path.point_count() {
            self.line_to(path.cpoint(ii));
        }
        if path.cpoint(path.point_count() - 1) != start_point {
            self.line_to(start_point);
        }
        self.pen_finish();
    }

    fn plot_poly_chain(&mut self, line_chain: &ShapeLineChain, fill: FillT, width: i32, data: PlotData) {
        if line_chain.point_count() == 0 {
            return;
        }
        plotter::base_plot_poly_chain(self, line_chain, fill, width, data);
    }

    fn pen_to(&mut self, pos: V2, plume: u8) {
        if plume == b'Z' {
            return;
        }
        let pos_dev = self.base.user_to_device_coordinates(pos);
        let pen_lastpos_dev = self.base.user_to_device_coordinates(self.base.pen_lastpos);
        if self.base.pen_lastpos != pos && plume == b'D' {
            let layer = self.layer();
            let handle = self.next_handle();
            let s = format!(
                "  0\nLINE\n  5\n{handle}\n330\n{}\n100\nAcDbEntity\n  8\n{layer}\n  6\n{}\n100\nAcDbLine\n 10\n{}\n 20\n{}\n 30\n0\n 11\n{}\n 21\n{}\n 31\n0\n",
                self.model_space_handle,
                dxf_line_type(self.current_line_type),
                format_coord(pen_lastpos_dev.x),
                format_coord(pen_lastpos_dev.y),
                format_coord(pos_dev.x),
                format_coord(pos_dev.y)
            );
            self.base.write(&s);
        }
        self.base.pen_lastpos = pos;
    }

    fn thick_segment(&mut self, start: V2, end: V2, width: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            let mut outline_buffer = ShapePolySet::new();
            transform_oval_to_polygon(&mut outline_buffer, start, end, width, self.base.plotter_arc_high_def(), ErrorLoc::Inside, 0);
            let mut corner_list: Vec<V2> = outline_buffer.coutline(0).cpoints().to_vec();
            if corner_list.first() != corner_list.last() {
                corner_list.push(corner_list[0]);
            }
            self.plot_poly(&corner_list, FillT::NoFill, DXF_LINE_WIDTH, None);
        } else {
            self.move_to(start);
            self.finish_to(end);
        }
    }

    fn thick_arc(&mut self, centre: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, width: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            self.arc(centre, start_angle, angle, radius - f64::from(width / 2), FillT::NoFill, DXF_LINE_WIDTH);
            self.arc(centre, start_angle, angle, radius + f64::from(width / 2), FillT::NoFill, DXF_LINE_WIDTH);
        } else {
            self.arc(centre, start_angle, angle, radius, FillT::NoFill, DXF_LINE_WIDTH);
        }
    }

    fn thick_rect(&mut self, p1: V2, p2: V2, width: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            let mut offset_p1 = V2::new(p1.x - width / 2, p1.y - width / 2);
            let mut offset_p2 = V2::new(p2.x + width / 2, p2.y + width / 2);
            self.rect(offset_p1, offset_p2, FillT::NoFill, DXF_LINE_WIDTH, 0);
            offset_p1.x += width;
            offset_p1.y += width;
            offset_p2.x -= width;
            offset_p2.y -= width;
            self.rect(offset_p1, offset_p2, FillT::NoFill, DXF_LINE_WIDTH, 0);
        } else {
            self.rect(p1, p2, FillT::NoFill, DXF_LINE_WIDTH, 0);
        }
    }

    fn thick_circle(&mut self, pos: V2, diametre: i32, width: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            self.circle(pos, diametre - width, FillT::NoFill, DXF_LINE_WIDTH);
            self.circle(pos, diametre + width, FillT::NoFill, DXF_LINE_WIDTH);
        } else {
            self.circle(pos, diametre, FillT::NoFill, DXF_LINE_WIDTH);
        }
    }

    fn filled_circle(&mut self, pos: V2, diametre: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            self.circle(pos, diametre, FillT::NoFill, DXF_LINE_WIDTH);
        } else {
            self.circle(pos, diametre, FillT::FilledShape, 0);
        }
    }

    fn thick_poly(&mut self, poly: &ShapePolySet, width: i32, data: PlotData) {
        if self.sketch && data.is_some() {
            let max_error = self.base.plotter_arc_high_def();
            let mut outline = poly.clone_drop_triangulation();
            outline.inflate(width / 2, CornerStrategy::RoundAllCorners, max_error, false);
            plotter::base_plot_poly_chain(self, outline.coutline(0), FillT::NoFill, DXF_LINE_WIDTH, data);
            let mut outline = poly.clone_drop_triangulation();
            outline.deflate(width / 2, CornerStrategy::RoundAllCorners, max_error);
            plotter::base_plot_poly_chain(self, outline.coutline(0), FillT::NoFill, DXF_LINE_WIDTH, data);
        } else {
            plotter::base_plot_poly_chain(self, poly.coutline(0), FillT::NoFill, width, data);
        }
    }

    fn flash_pad_circle(&mut self, pos: V2, diametre: i32, _data: PlotData) {
        self.circle(pos, diametre, FillT::NoFill, DXF_LINE_WIDTH);
    }

    fn flash_pad_oval(&mut self, pos: V2, size: V2, orient: EdaAngle, data: PlotData) {
        let mut size = size;
        let mut orient = orient;
        if size.x > size.y {
            std::mem::swap(&mut size.x, &mut size.y);
            orient += ANGLE_90;
        }
        self.thick_oval(pos, size, orient, DXF_LINE_WIDTH, data);
    }

    fn flash_pad_rect(&mut self, pos: V2, pad_size: V2, orient: EdaAngle, _data: PlotData) {
        let size = V2::new((pad_size.x / 2).max(0), (pad_size.y / 2).max(0));
        let rotated = |p: V2| {
            let mut p = p;
            rotate_point_around(&mut p, pos, orient);
            p
        };
        if size.x == 0 {
            self.move_to(rotated(V2::new(pos.x, pos.y - size.y)));
            self.finish_to(rotated(V2::new(pos.x, pos.y + size.y)));
            return;
        }
        if size.y == 0 {
            self.move_to(rotated(V2::new(pos.x - size.x, pos.y)));
            self.finish_to(rotated(V2::new(pos.x + size.x, pos.y)));
            return;
        }
        let start = rotated(V2::new(pos.x - size.x, pos.y - size.y));
        self.move_to(start);
        self.line_to(rotated(V2::new(pos.x - size.x, pos.y + size.y)));
        self.line_to(rotated(V2::new(pos.x + size.x, pos.y + size.y)));
        self.line_to(rotated(V2::new(pos.x + size.x, pos.y - size.y)));
        self.finish_to(start);
    }

    fn flash_pad_round_rect(&mut self, pad_pos: V2, size: V2, corner_radius: i32, orient: EdaAngle, _data: PlotData) {
        let mut outline = ShapePolySet::new();
        let error = self.base.plotter_arc_high_def();
        transform_round_chamfered_rect_to_polygon(&mut outline, pad_pos, size, orient, corner_radius, 0.0, 0, 0, error, ErrorLoc::Inside);
        let points = outline.coutline(0).cpoints().to_vec();
        self.move_to(points[0]);
        for point in &points[1..] {
            self.line_to(*point);
        }
        self.finish_to(points[0]);
    }

    fn flash_pad_custom(&mut self, _pad_pos: V2, _size: V2, _orient: EdaAngle, polygons: &ShapePolySet, _data: PlotData) {
        for index in 0..polygons.outline_count() {
            let points = polygons.coutline(index).cpoints().to_vec();
            self.move_to(points[0]);
            for point in &points[1..] {
                self.line_to(*point);
            }
            self.finish_to(points[0]);
        }
    }

    fn flash_pad_trapez(&mut self, pad_pos: V2, corners: &[V2; 4], pad_orient: EdaAngle, _data: PlotData) {
        let coord = corners.map(|corner| {
            let mut corner = corner;
            rotate_point(&mut corner, pad_orient);
            corner + pad_pos
        });
        self.move_to(coord[0]);
        self.line_to(coord[1]);
        self.line_to(coord[2]);
        self.line_to(coord[3]);
        self.finish_to(coord[0]);
    }

    fn text(&mut self, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
        let multiline = spec.multiline && text.contains('\n');
        if needs_graphic_text(self.text_as_lines, text, multiline) {
            let mut inner = spec.clone();
            inner.multiline = multiline;
            plotter::base_text(self, pos, color, text, &inner, data);
        } else {
            let attributes = TextAttributes {
                halign: spec.h_justify,
                valign: spec.v_justify,
                stroke_width: spec.pen_width,
                angle: crate::font::Angle { degrees: spec.orient.as_degrees() },
                italic: spec.italic,
                bold: spec.bold,
                mirrored: spec.size.x < 0,
                multiline: false,
                ..TextAttributes::default()
            };
            self.plot_one_line_of_text(pos, color, text, &attributes);
        }
    }

    fn plot_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes, font: Option<Font>, metrics: &Metrics, data: PlotData) {
        let mut attrs = attributes.clone();
        if attrs.multiline && !text.contains('\n') {
            attrs.multiline = false;
        }
        if needs_graphic_text(self.text_as_lines, text, attrs.multiline) {
            plotter::base_plot_text(self, pos, color, text, attributes, font, metrics, data);
        } else {
            self.plot_one_line_of_text(pos, color, text, &attrs);
        }
    }
}
