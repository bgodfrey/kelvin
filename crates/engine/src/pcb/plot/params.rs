// Port of KiCad 10.0.8 pcbnew/pcb_plot_params.cpp and pcbnew/pcb_plot_params.h.

use crate::plot::{PlotFormat, PlotTextMode};
use crate::settings::builtin_color_themes::default_theme;
use crate::settings::color4d::Color4d;
use crate::settings::color_settings::ColorSettings;

use super::super::layer::*;
use super::super::lexer::{from_chars, strtol, Result, Tok};
use super::super::out::{quote, Out};
use super::super::parser::Parser;
use super::super::units::format_double2str;

const GBR_DEFAULT_PRECISION: i32 = 6;
const SVG_PRECISION_MIN: i32 = 3;
const SVG_PRECISION_MAX: i32 = 6;
const LEGACY_PCB_LAYER_ID_COUNT: u32 = 60;

pub const NO_DRILL_SHAPE: i32 = 0;
pub const SMALL_DRILL_SHAPE: i32 = 1;
pub const FULL_DRILL_SHAPE: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DxfOutlineMode {
    Sketch,
    Filled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlotParams {
    pub layer_selection: Lset,
    pub plot_on_all_layers: Lset,
    pub gerber_disable_apert_macros: bool,
    pub use_gerber_protel_extensions: bool,
    pub use_gerber_x2_format: bool,
    pub include_gerber_netlist_info: bool,
    pub create_gerber_job_file: bool,
    pub gerber_precision: i32,
    pub dashed_line_dash_ratio: f64,
    pub dashed_line_gap_ratio: f64,
    pub svg_precision: i32,
    pub png_dpi: i32,
    pub png_antialias: bool,
    pub plot_drawing_sheet: bool,
    pub use_aux_origin: bool,
    pub pdf_front_fp_property_popups: bool,
    pub pdf_back_fp_property_popups: bool,
    pub pdf_metadata: bool,
    pub pdf_single: bool,
    pub dxf_polygon_mode: bool,
    pub dxf_units_inch: bool,
    pub dxf_use_pcbnew_font: bool,
    pub negative: bool,
    pub a4_output: bool,
    pub black_and_white: bool,
    pub sketch_pads_on_fab_layers: bool,
    pub plot_pad_numbers: bool,
    pub hide_dnp_fps_on_fab_layers: bool,
    pub sketch_dnp_fps_on_fab_layers: bool,
    pub crossout_dnp_fps_on_fab_layers: bool,
    pub subtract_mask_from_silk: bool,
    pub format: i32,
    pub mirror: bool,
    pub drill_marks: i32,
    pub scale_selection: i32,
    pub output_directory: String,
    pub legacy_plot_via_on_mask_layer: Option<bool>,
    pub plot_on_all_layers_sequence: Vec<PcbLayerId>,
    pub svg_fit_page_to_board: bool,
    pub dxf_plot_mode: DxfOutlineMode,
    pub dxf_export_as_multi_layered_file: bool,
    pub plot_reference: bool,
    pub plot_value: bool,
    pub plot_fp_text: bool,
    pub auto_scale: bool,
    pub scale: f64,
    pub fine_scale_adjust_x: f64,
    pub fine_scale_adjust_y: f64,
    pub width_adjust: i32,
    pub text_mode: PlotTextMode,
    pub pdf_background_color: Color4d,
    pub skip_npth_pads: bool,
    pub sketch_pad_line_width: i32,
    pub colors: ColorSettings,
    pub layers_to_export: Vec<(PcbLayerId, String)>,
}

impl Default for PlotParams {
    fn default() -> PlotParams {
        PlotParams {
            layer_selection: Lset::of(&[F_SILKS, B_SILKS, F_MASK, B_MASK, F_PASTE, B_PASTE, EDGE_CUTS]).or(Lset::all_cu()),
            plot_on_all_layers: Lset::EMPTY,
            gerber_disable_apert_macros: false,
            use_gerber_protel_extensions: false,
            use_gerber_x2_format: true,
            include_gerber_netlist_info: true,
            create_gerber_job_file: true,
            gerber_precision: GBR_DEFAULT_PRECISION,
            dashed_line_dash_ratio: 12.0,
            dashed_line_gap_ratio: 3.0,
            svg_precision: 4,
            png_dpi: 300,
            png_antialias: true,
            plot_drawing_sheet: false,
            use_aux_origin: false,
            pdf_front_fp_property_popups: true,
            pdf_back_fp_property_popups: true,
            pdf_metadata: true,
            pdf_single: false,
            dxf_polygon_mode: true,
            dxf_units_inch: true,
            dxf_use_pcbnew_font: true,
            negative: false,
            a4_output: false,
            black_and_white: true,
            sketch_pads_on_fab_layers: false,
            plot_pad_numbers: false,
            hide_dnp_fps_on_fab_layers: false,
            sketch_dnp_fps_on_fab_layers: true,
            crossout_dnp_fps_on_fab_layers: true,
            subtract_mask_from_silk: false,
            format: 1,
            mirror: false,
            drill_marks: 1,
            scale_selection: 1,
            output_directory: String::new(),
            legacy_plot_via_on_mask_layer: None,
            plot_on_all_layers_sequence: Vec::new(),
            svg_fit_page_to_board: false,
            dxf_plot_mode: DxfOutlineMode::Filled,
            dxf_export_as_multi_layered_file: false,
            plot_reference: true,
            plot_value: true,
            plot_fp_text: true,
            auto_scale: false,
            scale: 1.0,
            fine_scale_adjust_x: 1.0,
            fine_scale_adjust_y: 1.0,
            width_adjust: 0,
            text_mode: PlotTextMode::Default,
            pdf_background_color: Color4d::UNSPECIFIED,
            skip_npth_pads: false,
            sketch_pad_line_width: 100_000,
            colors: ColorSettings { colors: default_theme().into_iter().collect(), ..ColorSettings::default() },
            layers_to_export: Vec::new(),
        }
    }
}

impl PlotParams {
    pub fn plot_format(&self) -> PlotFormat {
        match self.format {
            0 => PlotFormat::Hpgl,
            2 => PlotFormat::Post,
            3 => PlotFormat::Dxf,
            4 => PlotFormat::Pdf,
            5 => PlotFormat::Svg,
            _ => PlotFormat::Gerber,
        }
    }

    pub fn set_format(&mut self, format: PlotFormat) {
        self.format = match format {
            PlotFormat::Hpgl => 0,
            PlotFormat::Gerber => 1,
            PlotFormat::Post => 2,
            PlotFormat::Dxf => 3,
            PlotFormat::Pdf => 4,
            PlotFormat::Svg => 5,
        };
    }

    pub fn set_gerber_precision(&mut self, precision: i32) {
        self.gerber_precision = if precision == GBR_DEFAULT_PRECISION - 1 { precision } else { GBR_DEFAULT_PRECISION };
    }

    pub fn set_svg_precision(&mut self, precision: i32) {
        self.svg_precision = precision.clamp(SVG_PRECISION_MIN, SVG_PRECISION_MAX);
    }
}

fn legacy_layer(legacy: u32) -> PcbLayerId {
    match legacy {
        0 => F_CU,
        1..=30 => PcbLayerId(2 * legacy as i32 + 2),
        31 => B_CU,
        32 => B_ADHES,
        33 => F_ADHES,
        34 => B_PASTE,
        35 => F_PASTE,
        36 => B_SILKS,
        37 => F_SILKS,
        38 => B_MASK,
        39 => F_MASK,
        40 => DWGS_USER,
        41 => CMTS_USER,
        42 => ECO1_USER,
        43 => ECO2_USER,
        44 => EDGE_CUTS,
        45 => MARGIN,
        46 => B_CRTYD,
        47 => F_CRTYD,
        48 => B_FAB,
        49 => F_FAB,
        50..=58 => PcbLayerId(USER_1.0 + 2 * (legacy as i32 - 50)),
        _ => RESCUE,
    }
}

impl Parser<'_> {
    pub fn parse_plot_params(&mut self) -> Result<PlotParams> {
        let mut params = PlotParams::default();
        loop {
            let mut tok = self.next()?;
            if tok == Tok::Right {
                return Ok(params);
            }
            if tok == Tok::Eof {
                return Err(self.lx.unexpected());
            }
            if tok == Tok::Left {
                tok = self.next()?;
            }
            if self.is("pcbplotparams") {
                continue;
            }
            let key = self.text();
            let mut skip_right = false;
            match (tok, key.as_str()) {
                (Tok::Symbol, "layerselection") => {
                    let tok = self.lx.need_symbol_or_number()?;
                    if tok == Tok::Number {
                        params.layer_selection = Lset::of(&[F_SILKS, B_SILKS]).or(Lset::all_cu());
                    } else if let Some(mask) = self.plot_hex_mask()? {
                        params.layer_selection = mask;
                    }
                }
                (Tok::Symbol, "plot_on_all_layers_selection") => {
                    self.lx.need_symbol_or_number()?;
                    if let Some(mask) = self.plot_hex_mask()? {
                        params.plot_on_all_layers = mask;
                    }
                }
                (Tok::Symbol, "disableapertmacros") => params.gerber_disable_apert_macros = self.parse_plot_bool()?,
                (Tok::Symbol, "usegerberextensions") => params.use_gerber_protel_extensions = self.parse_plot_bool()?,
                (Tok::Symbol, "usegerberattributes") => params.use_gerber_x2_format = self.parse_plot_bool()?,
                (Tok::Symbol, "usegerberadvancedattributes") => params.include_gerber_netlist_info = self.parse_plot_bool()?,
                (Tok::Symbol, "creategerberjobfile") => params.create_gerber_job_file = self.parse_plot_bool()?,
                (Tok::Symbol, "gerberprecision") => {
                    params.gerber_precision = self.parse_plot_int(GBR_DEFAULT_PRECISION - 1, GBR_DEFAULT_PRECISION)?;
                }
                (Tok::Symbol, "dashed_line_dash_ratio") => params.dashed_line_dash_ratio = self.parse_plot_double()?,
                (Tok::Symbol, "dashed_line_gap_ratio") => params.dashed_line_gap_ratio = self.parse_plot_double()?,
                (Tok::Symbol, "svgprecision") => params.svg_precision = self.parse_plot_int(SVG_PRECISION_MIN, SVG_PRECISION_MAX)?,
                (Tok::Symbol, "pngdpi") if crate::backplane::compatible() => params.png_dpi = self.parse_plot_int(72, 2400)?,
                (Tok::Symbol, "pngantialias") if crate::backplane::compatible() => params.png_antialias = self.parse_plot_bool()?,
                (Tok::Symbol, "svguseinch" | "plotinvisibletext") => {
                    self.parse_plot_bool()?;
                }
                (Tok::Symbol, "psa4output") => params.a4_output = self.parse_plot_bool()?,
                (Tok::Symbol, "excludeedgelayer") => {
                    if !self.parse_plot_bool()? {
                        params.plot_on_all_layers.set(EDGE_CUTS);
                    }
                }
                (Tok::Symbol, "plotframeref") => params.plot_drawing_sheet = self.parse_plot_bool()?,
                (Tok::Symbol, "viasonmask") => params.legacy_plot_via_on_mask_layer = Some(self.parse_plot_bool()?),
                (Tok::Symbol, "useauxorigin") => params.use_aux_origin = self.parse_plot_bool()?,
                (Tok::Symbol, "mode" | "hpglpennumber" | "hpglpenspeed" | "hpglpenoverlay") => {
                    self.parse_plot_int(i32::MIN, i32::MAX)?;
                }
                (Tok::Symbol, "pdf_front_fp_property_popups") => params.pdf_front_fp_property_popups = self.parse_plot_bool()?,
                (Tok::Symbol, "pdf_back_fp_property_popups") => params.pdf_back_fp_property_popups = self.parse_plot_bool()?,
                (Tok::Symbol, "pdf_metadata") => params.pdf_metadata = self.parse_plot_bool()?,
                (Tok::Symbol, "pdf_single_document") => params.pdf_single = self.parse_plot_bool()?,
                (Tok::Symbol, "dxfpolygonmode") => params.dxf_polygon_mode = self.parse_plot_bool()?,
                (Tok::Symbol, "dxfimperialunits") => params.dxf_units_inch = self.parse_plot_bool()?,
                (Tok::Symbol, "dxfusepcbnewfont") => params.dxf_use_pcbnew_font = self.parse_plot_bool()?,
                (Tok::Symbol, "pscolor") => {
                    self.lx.need_symbol()?;
                }
                (Tok::Symbol, "psnegative") => params.negative = self.parse_plot_bool()?,
                (Tok::Symbol, "plot_black_and_white") => params.black_and_white = self.parse_plot_bool()?,
                (Tok::Symbol, "sketchpadsonfab") => params.sketch_pads_on_fab_layers = self.parse_plot_bool()?,
                (Tok::Symbol, "plotpadnumbers") => params.plot_pad_numbers = self.parse_plot_bool()?,
                (Tok::Symbol, "hidednponfab") => params.hide_dnp_fps_on_fab_layers = self.parse_plot_bool()?,
                (Tok::Symbol, "sketchdnponfab") => params.sketch_dnp_fps_on_fab_layers = self.parse_plot_bool()?,
                (Tok::Symbol, "crossoutdnponfab") => params.crossout_dnp_fps_on_fab_layers = self.parse_plot_bool()?,
                (Tok::Symbol, "subtractmaskfromsilk") => params.subtract_mask_from_silk = self.parse_plot_bool()?,
                (Tok::Symbol, "outputformat") => params.format = self.parse_plot_int(0, 5)?,
                (Tok::Symbol, "mirror") => params.mirror = self.parse_plot_bool()?,
                (Tok::Symbol, "drillshape") => params.drill_marks = self.parse_plot_int(0, 2)?,
                (Tok::Symbol, "scaleselection") => params.scale_selection = self.parse_plot_int(0, 4)?,
                (Tok::Symbol, "outputdirectory") => {
                    self.lx.need_symbol_or_number()?;
                    params.output_directory = self.text();
                }
                _ => {
                    self.skip_current()?;
                    skip_right = true;
                }
            }
            if !skip_right {
                self.need_right()?;
            }
        }
    }

    fn plot_hex_mask(&self) -> Result<Option<Lset>> {
        let text = self.lx.text();
        if !text.starts_with(['0', 'x']) {
            return Err(self.lx.expecting("integer or hex layerSelection"));
        }
        let digits = text.get(2..).unwrap_or("");
        if self.required_version < 20240819 {
            Ok(parse_hex_bits(digits, LEGACY_PCB_LAYER_ID_COUNT).map(|legacy| {
                let mut mask = Lset::EMPTY;
                for bit in (0..LEGACY_PCB_LAYER_ID_COUNT).filter(|bit| legacy & (1 << bit) != 0) {
                    mask.set(legacy_layer(bit));
                }
                mask
            }))
        } else {
            Ok(parse_hex_bits(digits, PCB_LAYER_ID_COUNT as u32).map(Lset))
        }
    }

    fn parse_plot_bool(&mut self) -> Result<bool> {
        self.lx.need_symbol()?;
        if self.is("false") || self.is("no") {
            Ok(false)
        } else if self.is("true") || self.is("yes") {
            Ok(true)
        } else {
            Err(self.lx.expecting("true, false, yes, or no"))
        }
    }

    fn parse_plot_int(&mut self, min: i32, max: i32) -> Result<i32> {
        if self.next()? != Tok::Number {
            return Err(self.lx.expecting("number"));
        }
        Ok((strtol(self.lx.text(), 10) as i32).clamp(min, max))
    }

    fn parse_plot_double(&mut self) -> Result<f64> {
        if self.next()? != Tok::Number {
            return Err(self.lx.expecting("number"));
        }
        from_chars(self.lx.text()).ok_or_else(|| self.lx.error("Invalid floating point number"))
    }
}

impl Out<'_> {
    pub fn format_plot_params(&mut self, params: &PlotParams) {
        self.print("(pcbplotparams");
        self.print(&format!("(layerselection 0x{})", params.layer_selection.fmt_hex()));
        self.print(&format!("(plot_on_all_layers_selection 0x{})", params.plot_on_all_layers.fmt_hex()));
        self.format_bool("disableapertmacros", params.gerber_disable_apert_macros);
        self.format_bool("usegerberextensions", params.use_gerber_protel_extensions);
        self.format_bool("usegerberattributes", params.use_gerber_x2_format);
        self.format_bool("usegerberadvancedattributes", params.include_gerber_netlist_info);
        self.format_bool("creategerberjobfile", params.create_gerber_job_file);
        if params.gerber_precision != GBR_DEFAULT_PRECISION {
            self.print(&format!("(gerberprecision {})", params.gerber_precision));
        }
        self.print(&format!("(dashed_line_dash_ratio {})", format_double2str(params.dashed_line_dash_ratio)));
        self.print(&format!("(dashed_line_gap_ratio {})", format_double2str(params.dashed_line_gap_ratio)));
        self.print(&format!("(svgprecision {})", params.svg_precision));
        if crate::backplane::compatible() {
            self.print(&format!("(pngdpi {})", params.png_dpi));
            self.format_bool("pngantialias", params.png_antialias);
        }
        self.format_bool("plotframeref", params.plot_drawing_sheet);
        self.print("(mode 1)");
        self.format_bool("useauxorigin", params.use_aux_origin);
        self.format_bool("pdf_front_fp_property_popups", params.pdf_front_fp_property_popups);
        self.format_bool("pdf_back_fp_property_popups", params.pdf_back_fp_property_popups);
        self.format_bool("pdf_metadata", params.pdf_metadata);
        self.format_bool("pdf_single_document", params.pdf_single);
        self.format_bool("dxfpolygonmode", params.dxf_polygon_mode);
        self.format_bool("dxfimperialunits", params.dxf_units_inch);
        self.format_bool("dxfusepcbnewfont", params.dxf_use_pcbnew_font);
        self.format_bool("psnegative", params.negative);
        self.format_bool("psa4output", params.a4_output);
        self.format_bool("plot_black_and_white", params.black_and_white);
        self.format_bool("sketchpadsonfab", params.sketch_pads_on_fab_layers);
        self.format_bool("plotpadnumbers", params.plot_pad_numbers);
        self.format_bool("hidednponfab", params.hide_dnp_fps_on_fab_layers);
        self.format_bool("sketchdnponfab", params.sketch_dnp_fps_on_fab_layers);
        self.format_bool("crossoutdnponfab", params.crossout_dnp_fps_on_fab_layers);
        self.format_bool("subtractmaskfromsilk", params.subtract_mask_from_silk);
        self.print(&format!("(outputformat {})", params.format));
        self.format_bool("mirror", params.mirror);
        self.print(&format!("(drillshape {})", params.drill_marks));
        self.print(&format!("(scaleselection {})", params.scale_selection));
        self.print(&format!("(outputdirectory {})", quote(&params.output_directory)));
        self.print(")");
    }
}
