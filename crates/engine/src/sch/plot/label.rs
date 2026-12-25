// Port of KiCad 10.0.8 eeschema/sch_label.cpp (Plot, CreateGraphicShape, GetSchematicTextOffset, GetLabelBoxExpansion,
// GetLabelColor, GetShownText) and eeschema/sch_sheet_pin.cpp (CreateGraphicShape).

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::util::ki_round;
use crate::kiid::Kiid;
use crate::plot::{FillT, Plotter};
use crate::sch::bounding_box::{directive_shape, global_label_outline};
use crate::sch::common::EdaText;
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, spin_style};
use crate::sch::sheet::SheetPin;
use crate::sch::symbol::Transform;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::eda_text::{self, effective_text_pen_width};
use super::field::plot_field;
use super::resolve::FieldOwner;
use super::{NetInfo, PlotContext, color4d};

const TEMPLATE_IN_HN: &[i32] = &[6, 0, 0, -1, -1, -2, -1, -2, 1, -1, 1, 0, 0];
const TEMPLATE_IN_HI: &[i32] = &[6, 0, 0, 1, 1, 2, 1, 2, -1, 1, -1, 0, 0];
const TEMPLATE_IN_UP: &[i32] = &[6, 0, 0, 1, -1, 1, -2, -1, -2, -1, -1, 0, 0];
const TEMPLATE_IN_BOTTOM: &[i32] = &[6, 0, 0, 1, 1, 1, 2, -1, 2, -1, 1, 0, 0];
const TEMPLATE_OUT_HN: &[i32] = &[6, -2, 0, -1, 1, 0, 1, 0, -1, -1, -1, -2, 0];
const TEMPLATE_OUT_HI: &[i32] = &[6, 2, 0, 1, -1, 0, -1, 0, 1, 1, 1, 2, 0];
const TEMPLATE_OUT_UP: &[i32] = &[6, 0, -2, 1, -1, 1, 0, -1, 0, -1, -1, 0, -2];
const TEMPLATE_OUT_BOTTOM: &[i32] = &[6, 0, 2, 1, 1, 1, 0, -1, 0, -1, 1, 0, 2];
const TEMPLATE_UNSPC_HN: &[i32] = &[5, 0, -1, -2, -1, -2, 1, 0, 1, 0, -1];
const TEMPLATE_UNSPC_HI: &[i32] = &[5, 0, -1, 2, -1, 2, 1, 0, 1, 0, -1];
const TEMPLATE_UNSPC_UP: &[i32] = &[5, 1, 0, 1, -2, -1, -2, -1, 0, 1, 0];
const TEMPLATE_UNSPC_BOTTOM: &[i32] = &[5, 1, 0, 1, 2, -1, 2, -1, 0, 1, 0];
const TEMPLATE_BIDI_HN: &[i32] = &[5, 0, 0, -1, -1, -2, 0, -1, 1, 0, 0];
const TEMPLATE_BIDI_HI: &[i32] = &[5, 0, 0, 1, -1, 2, 0, 1, 1, 0, 0];
const TEMPLATE_BIDI_UP: &[i32] = &[5, 0, 0, -1, -1, 0, -2, 1, -1, 0, 0];
const TEMPLATE_BIDI_BOTTOM: &[i32] = &[5, 0, 0, -1, 1, 0, 2, 1, 1, 0, 0];

fn template_shape(shape: LabelShape, spin: SpinStyle) -> &'static [i32] {
    let row: [&'static [i32]; 4] = match shape {
        LabelShape::Input => [TEMPLATE_IN_HN, TEMPLATE_IN_UP, TEMPLATE_IN_HI, TEMPLATE_IN_BOTTOM],
        LabelShape::Output => [TEMPLATE_OUT_HN, TEMPLATE_OUT_UP, TEMPLATE_OUT_HI, TEMPLATE_OUT_BOTTOM],
        LabelShape::Bidi | LabelShape::TriState => [TEMPLATE_BIDI_HN, TEMPLATE_BIDI_UP, TEMPLATE_BIDI_HI, TEMPLATE_BIDI_BOTTOM],
        _ => [TEMPLATE_UNSPC_HN, TEMPLATE_UNSPC_UP, TEMPLATE_UNSPC_HI, TEMPLATE_UNSPC_BOTTOM],
    };
    row[match spin {
        SpinStyle::Left => 0,
        SpinStyle::Up => 1,
        SpinStyle::Right => 2,
        SpinStyle::Bottom => 3,
    }]
}

pub fn label_layer(kind: LabelKind) -> i32 {
    match kind {
        LabelKind::Local => LAYER_LOCLABEL,
        LabelKind::Global => LAYER_GLOBLABEL,
        LabelKind::Hierarchical => LAYER_HIERLABEL,
        LabelKind::Directive => LAYER_NETCLASS_REFS,
    }
}

pub fn label_pen_width(label: &Label, ctx: &PlotContext) -> i32 {
    let default = if label.kind == LabelKind::Directive { ctx.settings.default_line_width } else { 0 };
    effective_text_pen_width(&label.text, default)
}

fn text_offset(text: &EdaText, ctx: &PlotContext) -> i32 {
    ki_round(ctx.render.text_offset_ratio * f64::from(text.size.y))
}

fn label_box_expansion(text: &EdaText, ctx: &PlotContext) -> i32 {
    ki_round(ctx.render.label_size_ratio * f64::from(text.size.y))
}

pub fn label_shown_text(label: &Label, ctx: &PlotContext) -> String {
    label_shown_text_at(label, ctx, 0)
}

pub fn label_shown_text_at(label: &Label, ctx: &PlotContext, depth: i32) -> String {
    let mut text = crate::font::strings::unescape_string(&label.text.text);
    if text.contains("${") || text.contains("@{") {
        let resolver = |token: &mut String| -> bool { ctx.resolve_label_token(label, token, depth + 1) };
        text = ctx.resolve_text(&text, &resolver, 0);
    }
    crate::font::strings::restore_escaped_markers(&text)
}

pub fn schematic_text_offset(label: &Label, ctx: &PlotContext) -> V2 {
    let text = &label.text;
    let spin = spin_style(text);
    match label.kind {
        LabelKind::Global => {
            let mut horiz = label_box_expansion(text, ctx);
            let vert = (f64::from(text.size.y) * 0.0715) as i32;
            if matches!(label.shape, LabelShape::Input | LabelShape::Bidi | LabelShape::TriState) {
                horiz += text.size.y * 3 / 4;
            }
            match spin {
                SpinStyle::Left => V2::new(-horiz, vert),
                SpinStyle::Up => V2::new(vert, -horiz),
                SpinStyle::Right => V2::new(horiz, vert),
                SpinStyle::Bottom => V2::new(vert, horiz),
            }
        }
        LabelKind::Hierarchical => hier_text_offset(text, ctx),
        LabelKind::Local | LabelKind::Directive => {
            let dist = text_offset(text, ctx) + label_pen_width(label, ctx);
            match spin {
                SpinStyle::Up | SpinStyle::Bottom => V2::new(-dist, 0),
                SpinStyle::Left | SpinStyle::Right => V2::new(0, -dist),
            }
        }
    }
}

fn hier_text_offset(text: &EdaText, ctx: &PlotContext) -> V2 {
    let dist = text_offset(text, ctx) + text.size.x;
    match spin_style(text) {
        SpinStyle::Left => V2::new(-dist, 0),
        SpinStyle::Up => V2::new(0, -dist),
        SpinStyle::Right => V2::new(dist, 0),
        SpinStyle::Bottom => V2::new(0, dist),
    }
}

fn hier_shape(text: &EdaText, shape: LabelShape) -> Vec<V2> {
    let template = template_shape(shape, spin_style(text));
    let half_size = text.size.y / 2;
    let pos = text.pos;
    (0..template[0] as usize).map(|i| V2::new(half_size * template[1 + 2 * i] + pos.x, half_size * template[2 + 2 * i] + pos.y)).collect()
}

fn global_shape(label: &Label, text_box: Box2I, ctx: &PlotContext) -> Vec<V2> {
    global_label_outline(label, text_box.width() as i32, label_box_expansion(&label.text, ctx), label_pen_width(label, ctx))
}

pub fn label_shape_points(label: &Label, text_box: Box2I, ctx: &PlotContext) -> Vec<V2> {
    match label.kind {
        LabelKind::Local => Vec::new(),
        LabelKind::Global => global_shape(label, text_box, ctx),
        LabelKind::Hierarchical => hier_shape(&label.text, label.shape),
        LabelKind::Directive => directive_shape(label),
    }
}

pub fn net_menu_entries(net: Option<&NetInfo>) -> Vec<String> {
    match net {
        Some(NetInfo { net: Some(name), net_class, .. }) => vec![format!("!Net = {name}"), format!("!Resolved netclass = {net_class}")],
        _ => Vec::new(),
    }
}

struct LabelPlot<'a> {
    text: &'a EdaText,
    shown: String,
    bus: bool,
    layer: i32,
    shape: LabelShape,
    points: Vec<V2>,
    text_pos: V2,
    net_class_color: Color4d,
    pen_width: i32,
}

fn plot_label_body(plotter: &mut dyn Plotter, label: &LabelPlot, dimmed: bool, ctx: &PlotContext) {
    let color_mode = plotter.color_mode();
    let layer = if label.bus { LAYER_BUS } else { label.layer };
    let mut color = ctx.render.layer_color(layer);
    let mut pen_width = label.pen_width;
    let mut bg = ctx.render.background_color.clone();
    if bg == Color4d::UNSPECIFIED || !color_mode {
        bg = Color4d::WHITE;
    }
    let text_color = color4d(label.text.color);
    let label_color = if text_color != Color4d::UNSPECIFIED { text_color.clone() } else { label.net_class_color.clone() };
    if color_mode && label_color != Color4d::UNSPECIFIED {
        color = label_color;
    }
    if dimmed {
        color.desaturate();
        color = color.mix(&bg, 0.5);
    }
    pen_width = pen_width.max(ctx.render.min_pen_width());
    plotter.set_current_line_width(pen_width, None);
    let font = eda_text::draw_font(label.text, ctx.render.default_font());
    let mut attributes = eda_text::attributes(label.text, ctx.render.default_font());
    attributes.stroke_width = pen_width;
    attributes.multiline = false;
    plotter.plot_text(label.text_pos, &color, &label.shown, &attributes, Some(font), &ctx.settings.font_metrics, None);
    if color_mode {
        let mut shape_color = if text_color != Color4d::UNSPECIFIED { text_color } else { ctx.render.layer_color(label.layer) };
        if dimmed {
            shape_color.desaturate();
            shape_color = shape_color.mix(&bg, 0.5);
        }
        plotter.set_color(&shape_color);
    }
    let points = &label.points;
    match label.shape {
        LabelShape::Dot => {
            plotter.move_to(points[0]);
            plotter.line_to(points[1]);
            plotter.pen_finish();
            let diameter = (points[2] - points[1]).euclidean_norm() * 2;
            plotter.filled_circle(points[2], diameter, None);
        }
        LabelShape::Round => {
            plotter.move_to(points[0]);
            plotter.line_to(points[1]);
            plotter.pen_finish();
            let diameter = (points[2] - points[1]).euclidean_norm() * 2;
            plotter.thick_circle(points[2], diameter, pen_width, None);
        }
        _ => {
            if !points.is_empty() {
                plotter.plot_poly(points, FillT::NoFill, pen_width, None);
            }
        }
    }
}

fn set_label_pen_width(plotter: &mut dyn Plotter, text: &EdaText, ctx: &PlotContext) {
    let pen_width = effective_text_pen_width(text, ctx.render.default_pen_width()).max(ctx.render.min_pen_width());
    plotter.set_current_line_width(pen_width, None);
}

pub fn plot_label(plotter: &mut dyn Plotter, label: &Label, background: bool, ctx: &PlotContext) {
    set_label_pen_width(plotter, &label.text, ctx);
    if !background {
        let shown = label_shown_text(label, ctx);
        let text_box = ctx.plotted_label_text_box(label, &shown);
        let points = label_shape_points(label, text_box, ctx);
        let net = ctx.net(label.uuid);
        let body = LabelPlot {
            text: &label.text,
            bus: net.is_some_and(|net| net.bus),
            layer: label_layer(label.kind),
            shape: label.shape,
            points,
            text_pos: label.text.pos + schematic_text_offset(label, ctx),
            net_class_color: ctx.net_class(label.uuid).color.clone(),
            pen_width: effective_text_pen_width(&label.text, ctx.render.default_pen_width()),
            shown,
        };
        plot_label_body(plotter, &body, false, ctx);
        let body_bbox = super::bbox::label_body_bbox_of(label, text_box, ctx);
        let hierarchical = label.kind == LabelKind::Hierarchical;
        let mut link_plotted = false;
        let len = ctx.sheet().path.0.len();
        if ctx.opts.pdf_hierarchical_links
            && hierarchical
            && len >= 2
            && let Some(parent) = ctx.prefix_entry(len - 1)
        {
            plotter.hyperlink_box(body_bbox, &format!("#{}", parent.page_number));
            link_plotted = true;
        }
        if ctx.opts.pdf_property_popups && !link_plotted {
            let mut properties = net_menu_entries(net);
            properties.extend(label.fields.iter().map(|field| {
                let text = ctx.field_shown_text(field, FieldOwner::Label(label), false, 0);
                format!("!{} = {}", label_field_name(&field.name), text)
            }));
            if !properties.is_empty() {
                plotter.hyperlink_menu(body_bbox, &properties);
            }
        }
        if hierarchical {
            plotter.bookmark(body_bbox, &body.shown, "Hierarchical Labels");
        }
    }
    for field in &label.fields {
        plot_field(plotter, field, FieldOwner::Label(label), background, &Transform::IDENTITY, V2::ZERO, false, ctx);
    }
}

fn label_field_name(name: &str) -> &str {
    match name {
        "Intersheetrefs" => "Sheet References",
        "Netclass" => "Net Class",
        "" => "Field",
        other => other,
    }
}

pub fn sheet_pin_shown_text(pin: &SheetPin, sheet: Kiid, ctx: &PlotContext) -> String {
    let mut shown = crate::font::strings::unescape_string(&pin.text.text);
    if shown.contains("${") || shown.contains("@{") {
        let sheet_ctx = ctx.child_sheet_index(sheet).map(|index| ctx.with_sheet(index));
        let resolver = |token: &mut String| -> bool { sheet_ctx.as_ref().unwrap_or(ctx).resolve_sheet_token(token, 1) };
        shown = ctx.resolve_text(&shown, &resolver, 0);
    }
    crate::font::strings::restore_escaped_markers(&shown)
}

pub fn plot_sheet_pin(plotter: &mut dyn Plotter, pin: &SheetPin, sheet: Kiid, background: bool, dimmed: bool, child_page: &str, ctx: &PlotContext) {
    set_label_pen_width(plotter, &pin.text, ctx);
    if background {
        return;
    }
    let shown = sheet_pin_shown_text(pin, sheet, ctx);
    let shape = match pin.shape {
        LabelShape::Input => LabelShape::Output,
        LabelShape::Output => LabelShape::Input,
        other => other,
    };
    let net = ctx.net(pin.uuid);
    let body = LabelPlot {
        text: &pin.text,
        bus: net.is_some_and(|net| net.bus),
        layer: LAYER_SHEETLABEL,
        shape: pin.shape,
        points: hier_shape(&pin.text, shape),
        text_pos: pin.text.pos + hier_text_offset(&pin.text, ctx),
        net_class_color: ctx.net_class(pin.uuid).color.clone(),
        pen_width: effective_text_pen_width(&pin.text, ctx.render.default_pen_width()),
        shown,
    };
    plot_label_body(plotter, &body, dimmed, ctx);
    let text_box = eda_text::text_box(&pin.text, &body.shown, ctx.render.default_font(), -1, &ctx.settings.font_metrics);
    let body_bbox = super::bbox::hier_body_bbox(&pin.text, text_box, ctx);
    if ctx.opts.pdf_hierarchical_links {
        plotter.hyperlink_box(body_bbox, &format!("#{child_page}"));
    } else if ctx.opts.pdf_property_popups {
        let properties = net_menu_entries(net);
        if !properties.is_empty() {
            plotter.hyperlink_menu(body_bbox, &properties);
        }
    }
}
