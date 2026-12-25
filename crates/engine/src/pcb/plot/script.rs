// Port of KiCad 10.0.8 include/plotters/plotter.h (the PLOTTER methods that the SWIG layer of pcbnew exposes).

use std::path::Path;

use serde_json::{json, Value};

use crate::font::attributes::TextAttributes;
use crate::font::geometry::Angle;
use crate::font::{HAlign, Metrics, VAlign};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::{V2, V2D};
use crate::pcb::export::DateTime;
use crate::pcb::layer::PcbLayerId;
use crate::plot::{FillT, PlotFormat, PlotTextMode, Plotter, TextSpec};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;
use crate::settings::color_settings::ColorSettings;

use super::controller::ControllerPlot;
use super::jobs::LoadedBoard;
use super::layers::{plot_board_layers, plot_interactive_layer, plot_one_board_layer};
use super::params::{PlotParams, NO_DRILL_SHAPE};
use super::start::{start_plot_board, PlotPage};

fn number(value: &Value) -> Result<f64, String> {
    value.as_f64().ok_or_else(|| format!("{value} is not a number"))
}

fn integer(value: &Value) -> Result<i32, String> {
    Ok(number(value)?.round() as i32)
}

fn flag(value: &Value) -> Result<bool, String> {
    value.as_bool().ok_or_else(|| format!("{value} is not a boolean"))
}

fn text(value: &Value) -> Result<&str, String> {
    value.as_str().ok_or_else(|| format!("{value} is not a string"))
}

fn tuple<'a, const N: usize>(value: &'a Value, what: &str) -> Result<&'a [Value; N], String> {
    value.as_array().and_then(|parts| parts.as_array()).ok_or_else(|| format!("{value} is not {what}"))
}

fn point(value: &Value) -> Result<V2, String> {
    let [x, y] = tuple(value, "a point")?;
    Ok(V2::new(integer(x)?, integer(y)?))
}

fn point_d(value: &Value) -> Result<V2D, String> {
    let [x, y] = tuple(value, "a point")?;
    Ok(V2D { x: number(x)?, y: number(y)? })
}

fn points(value: &Value) -> Result<Vec<V2>, String> {
    value.as_array().ok_or_else(|| format!("{value} is not a list"))?.iter().map(point).collect()
}

fn box2i(value: &Value) -> Result<Box2I, String> {
    let [x, y, width, height] = tuple(value, "a box")?;
    Ok(Box2I::from_size(V2::new(integer(x)?, integer(y)?), V2::new(integer(width)?, integer(height)?)))
}

fn poly_set(value: &Value) -> Result<ShapePolySet, String> {
    let mut set = ShapePolySet::default();
    for polygon in value.as_array().ok_or_else(|| format!("{value} is not a polygon set"))? {
        let [outline, holes] = tuple(polygon, "a polygon")?;
        let outline = set.add_outline(&ShapeLineChain::from_points(&points(outline)?, true));
        for hole in holes.as_array().ok_or_else(|| format!("{holes} is not a hole list"))? {
            set.add_hole(&ShapeLineChain::from_points(&points(hole)?, true), outline);
        }
    }
    Ok(set)
}

fn h_align(value: i32) -> HAlign {
    match value {
        -1 => HAlign::Left,
        0 => HAlign::Center,
        _ => HAlign::Right,
    }
}

fn v_align(value: i32) -> VAlign {
    match value {
        -1 => VAlign::Top,
        0 => VAlign::Center,
        _ => VAlign::Bottom,
    }
}

fn text_attributes(value: &Value) -> Result<TextAttributes, String> {
    let [angle, size, h, v, stroke_width, italic, bold, mirrored, multiline] = tuple(value, "a set of text attributes")?;
    Ok(TextAttributes {
        angle: Angle::from_degrees(number(angle)?),
        size: point(size)?,
        halign: h_align(integer(h)?),
        valign: v_align(integer(v)?),
        stroke_width: integer(stroke_width)?,
        italic: flag(italic)?,
        bold: flag(bold)?,
        mirrored: flag(mirrored)?,
        multiline: flag(multiline)?,
        ..TextAttributes::default()
    })
}

fn color(value: &Value) -> Result<Color4d, String> {
    let [red, green, blue, alpha] = tuple(value, "a colour")?;
    Ok(Color4d::new(number(red)?, number(green)?, number(blue)?, number(alpha)?))
}

fn angle(value: &Value) -> Result<EdaAngle, String> {
    Ok(EdaAngle::degrees(number(value)?))
}

fn fill(value: &Value) -> Result<FillT, String> {
    Ok(match integer(value)? {
        1 => FillT::NoFill,
        2 => FillT::FilledShape,
        3 => FillT::FilledWithBgBodycolor,
        4 => FillT::FilledWithColor,
        5 => FillT::Hatch,
        6 => FillT::ReverseHatch,
        7 => FillT::CrossHatch,
        other => return Err(format!("no fill type {other}")),
    })
}

fn line_style(value: &Value) -> Result<LineStyle, String> {
    Ok(match integer(value)? {
        -1 => LineStyle::Default,
        0 => LineStyle::Solid,
        1 => LineStyle::Dash,
        2 => LineStyle::Dot,
        3 => LineStyle::DashDot,
        4 => LineStyle::DashDotDot,
        other => return Err(format!("no line style {other}")),
    })
}

fn format_number(format: PlotFormat) -> i32 {
    match format {
        PlotFormat::Hpgl => 0,
        PlotFormat::Gerber => 1,
        PlotFormat::Post => 2,
        PlotFormat::Dxf => 3,
        PlotFormat::Pdf => 4,
        PlotFormat::Svg => 5,
    }
}

fn argument(args: &[Value], index: usize) -> Result<&Value, String> {
    args.get(index).ok_or_else(|| format!("argument {} is missing", index + 1))
}

pub fn plotter_op(out: &mut dyn Plotter, name: &str, args: &[Value]) -> Result<Value, String> {
    let arg = |index: usize| argument(args, index);
    match name {
        "StartPlot" => return Ok(json!(out.start_plot(text(arg(0)?)?))),
        "EndPlot" => return Ok(json!(out.end_plot())),
        "SetNegative" => out.set_negative(flag(arg(0)?)?),
        "SetColorMode" => out.set_color_mode(flag(arg(0)?)?),
        "GetColorMode" => return Ok(json!(out.color_mode())),
        "SetPlotMirrored" => out.set_plot_mirrored(flag(arg(0)?)?),
        "GetPlotMirrored" => return Ok(json!(out.base().plot_mirror)),
        "SetCurrentLineWidth" => out.set_current_line_width(integer(arg(0)?)?, None),
        "GetCurrentLineWidth" => return Ok(json!(out.current_line_width())),
        "SetColor" => out.set_color(&color(arg(0)?)?),
        "SetDash" => out.set_dash(integer(arg(0)?)?, line_style(arg(1)?)?),
        "SetCreator" => out.set_creator(text(arg(0)?)?),
        "SetTitle" => out.set_title(text(arg(0)?)?),
        "SetAuthor" => out.set_author(text(arg(0)?)?),
        "SetSubject" => out.set_subject(text(arg(0)?)?),
        "GetPlotterType" => return Ok(json!(format_number(out.plotter_type()))),
        "GetIUsPerDecimil" => return Ok(json!(out.ius_per_decimil())),
        "GetPlotterArcLowDef" => return Ok(json!(out.base().plotter_arc_low_def())),
        "GetPlotterArcHighDef" => return Ok(json!(out.base().plotter_arc_high_def())),
        "GetPlotOffsetUserUnits" => {
            let offset = out.base().plot_offset;
            return Ok(json!([offset.x, offset.y]));
        }
        "SetLayerPolarity" => out.set_layer_polarity(flag(arg(0)?)?),
        "Circle" => out.circle(point(arg(0)?)?, integer(arg(1)?)?, fill(arg(2)?)?, integer(arg(3)?)?),
        "Rect" => out.rect(point(arg(0)?)?, point(arg(1)?)?, fill(arg(2)?)?, integer(arg(3)?)?, args.get(4).map_or(Ok(0), integer)?),
        "Arc" => out.arc(point_d(arg(0)?)?, angle(arg(1)?)?, angle(arg(2)?)?, number(arg(3)?)?, fill(arg(4)?)?, integer(arg(5)?)?),
        "Arc3" => out.arc_3pt(point_d(arg(0)?)?, point_d(arg(1)?)?, point_d(arg(2)?)?, fill(arg(3)?)?, integer(arg(4)?)?),
        "BezierCurve" => out.bezier_curve(point(arg(0)?)?, point(arg(1)?)?, point(arg(2)?)?, point(arg(3)?)?, integer(arg(4)?)?, integer(arg(5)?)?),
        "PenTo" => {
            let plume = text(arg(1)?)?.bytes().next().ok_or("the pen state is empty")?;
            out.pen_to(point(arg(0)?)?, plume);
        }
        "MoveTo" => out.move_to(point(arg(0)?)?),
        "LineTo" => out.line_to(point(arg(0)?)?),
        "FinishTo" => out.finish_to(point(arg(0)?)?),
        "PenFinish" => out.pen_finish(),
        "PlotPoly" => out.plot_poly(&points(arg(0)?)?, fill(arg(1)?)?, integer(arg(2)?)?, None),
        "ThickSegment" => out.thick_segment(point(arg(0)?)?, point(arg(1)?)?, integer(arg(2)?)?, None),
        "ThickArc" => out.thick_arc(point_d(arg(0)?)?, angle(arg(1)?)?, angle(arg(2)?)?, number(arg(3)?)?, integer(arg(4)?)?, None),
        "ThickRect" => out.thick_rect(point(arg(0)?)?, point(arg(1)?)?, integer(arg(2)?)?, None),
        "ThickCircle" => out.thick_circle(point(arg(0)?)?, integer(arg(1)?)?, integer(arg(2)?)?, None),
        "FilledCircle" => out.filled_circle(point(arg(0)?)?, integer(arg(1)?)?, None),
        "ThickOval" => out.thick_oval(point(arg(0)?)?, point(arg(1)?)?, angle(arg(2)?)?, integer(arg(3)?)?, None),
        "FlashPadCircle" => out.flash_pad_circle(point(arg(0)?)?, integer(arg(1)?)?, None),
        "FlashPadOval" => out.flash_pad_oval(point(arg(0)?)?, point(arg(1)?)?, angle(arg(2)?)?, None),
        "FlashPadRect" => out.flash_pad_rect(point(arg(0)?)?, point(arg(1)?)?, angle(arg(2)?)?, None),
        "FlashPadRoundRect" => out.flash_pad_round_rect(point(arg(0)?)?, point(arg(1)?)?, integer(arg(2)?)?, angle(arg(3)?)?, None),
        "FlashPadTrapez" => {
            let corners = points(arg(1)?)?;
            let corners: [V2; 4] = corners.try_into().map_err(|_| "a trapezoid pad has four corners".to_string())?;
            out.flash_pad_trapez(point(arg(0)?)?, &corners, angle(arg(2)?)?, None);
        }
        "FlashRegularPolygon" => out.flash_regular_polygon(point(arg(0)?)?, integer(arg(1)?)?, integer(arg(2)?)?, angle(arg(3)?)?, None),
        "Marker" => out.marker(point(arg(0)?)?, integer(arg(1)?)?, integer(arg(2)?)? as u32),
        "Text" => {
            let h_justify = h_align(integer(arg(5)?)?);
            let v_justify = v_align(integer(arg(6)?)?);
            let spec = TextSpec {
                orient: angle(arg(3)?)?,
                size: point(arg(4)?)?,
                h_justify,
                v_justify,
                pen_width: integer(arg(7)?)?,
                italic: flag(arg(8)?)?,
                bold: flag(arg(9)?)?,
                multiline: flag(arg(10)?)?,
                font: None,
                metrics: &Metrics::DEFAULT,
            };
            out.text(point(arg(0)?)?, &color(arg(1)?)?, text(arg(2)?)?, &spec, None);
        }
        "AddLineToHeader" => out.add_line_to_header(text(arg(0)?)?),
        "ClearHeaderLinesList" => out.base_mut().header_extra_lines.clear(),
        "Bookmark" => out.bookmark(box2i(arg(0)?)?, text(arg(1)?)?, text(arg(2)?)?),
        "HyperlinkBox" => out.hyperlink_box(box2i(arg(0)?)?, text(arg(1)?)?),
        "StartBlock" => out.start_block(None),
        "EndBlock" => out.end_block(None),
        "SetTextMode" => out.set_text_mode(match integer(arg(0)?)? {
            0 => PlotTextMode::Stroke,
            1 => PlotTextMode::Native,
            2 => PlotTextMode::Phantom,
            _ => PlotTextMode::Default,
        }),
        "SetSvgCoordinatesFormat" => out.set_svg_coordinates_format(integer(arg(0)?)?.max(0) as usize),
        "SetGerberCoordinatesFormat" => out.set_gerber_coordinates_format(integer(arg(0)?)?, flag(arg(1)?)?),
        "SetViewport" => out.set_viewport(point(arg(0)?)?, number(arg(1)?)?, number(arg(2)?)?, flag(arg(3)?)?),
        "ThickPoly" => out.thick_poly(&poly_set(arg(0)?)?, integer(arg(1)?)?, None),
        "FlashPadCustom" => out.flash_pad_custom(point(arg(0)?)?, point(arg(1)?)?, angle(arg(2)?)?, &poly_set(arg(3)?)?, None),
        "PlotText" => out.plot_text(point(arg(0)?)?, &color(arg(1)?)?, text(arg(2)?)?, &text_attributes(arg(3)?)?, None, &Metrics::DEFAULT, None),
        other => return Err(format!("the plotter has no method {other}")),
    }
    Ok(Value::Null)
}

pub fn run_script(loaded: &LoadedBoard, variant: &str, opts: &PlotParams, request: &ControllerPlot, ops: &[Value], path: &Path) -> Result<Vec<Value>, String> {
    let Some(&first) = request.layers.first() else { return Err("No layers selected for plotting.".into()) };
    let mut ctx = loaded.plot_board(variant);
    if !request.kicad_version {
        ctx.kicad_version = None;
    }
    let mut opts = opts.clone();
    opts.colors = ColorSettings::default();
    let opts = &opts;
    let page = PlotPage { sheet_name: request.sheet_name, sheet_path: request.sheet_path, page_name: "1", page_number: "", page_count: 1 };
    let layer_name = loaded.board.layer_name(first);
    let mut out = start_plot_board(&ctx, opts, first, &layer_name, path, &page, &DateTime::now()).ok_or_else(|| format!("Failed to create file '{}'.", path.display()))?;
    if let Some(color_mode) = request.color_mode {
        out.p().set_color_mode(color_mode);
    }
    let mut results = Vec::new();
    let mut closed = false;
    for op in ops {
        let name = op["op"].as_str().ok_or("an operation has no name")?;
        let args = op["args"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let result = match name {
            "@set_color_mode" => {
                out.p().set_color_mode(flag(argument(args, 0)?)?);
                Value::Null
            }
            "@plot_layer" => {
                let layers: Vec<PcbLayerId> = argument(args, 0)?.as_array().ok_or("the layers are no list")?.iter().map(|id| integer(id).map(PcbLayerId)).collect::<Result<_, _>>()?;
                let Some(&layer) = layers.first() else { return Err("No layers selected for plotting.".into()) };
                if flag(argument(args, 1)?)? && opts.drill_marks == NO_DRILL_SHAPE {
                    plot_one_board_layer(&mut out, &ctx, layer, opts, true);
                } else {
                    plot_board_layers(&mut out, &ctx, &layers, opts);
                }
                plot_interactive_layer(&mut out, &ctx, opts);
                Value::Null
            }
            "@close" => {
                out.p().end_plot();
                closed = true;
                Value::Null
            }
            method => plotter_op(out.p(), method, args)?,
        };
        results.push(result);
    }
    if closed {
        out.write_output(path.as_ref()).map_err(|_| format!("Failed to create file '{}'.", path.display()))?;
    }
    Ok(results)
}
