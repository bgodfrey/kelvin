// Port of KiCad 10.0.8 eeschema/sch_field.cpp (Plot, GetBoundingBox, GetDefaultLayer, GetDrawFont).

use crate::font::Angle;
use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::plot::Plotter;
use crate::sch::field::{Field, FieldId};
use crate::sch::symbol::Transform;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::eda_text::{self, effective_text_pen_width, rotate_point, text_angle};
use super::resolve::FieldOwner;
use super::shape::dim;
use super::{PlotContext, color4d, transform_coordinate};

pub fn field_layer(field: &Field, owner: FieldOwner) -> i32 {
    if let FieldOwner::Label(label) = owner
        && label.kind == crate::sch::label::LabelKind::Local
        && (crate::sch::field::is_netclass_label_field_name(&field.name) || field.name == "Component Class")
    {
        return LAYER_NETCLASS_REFS;
    }
    match field.id {
        FieldId::Reference => LAYER_REFERENCEPART,
        FieldId::Value => LAYER_VALUEPART,
        FieldId::SheetName => LAYER_SHEETNAME,
        FieldId::SheetFilename => LAYER_SHEETFILENAME,
        FieldId::SheetUser => LAYER_SHEETFIELDS,
        FieldId::IntersheetRefs => LAYER_INTERSHEET_REFS,
        _ => LAYER_FIELDS,
    }
}

fn owner_position(owner: FieldOwner) -> V2 {
    match owner {
        FieldOwner::Symbol(symbol) => symbol.position,
        FieldOwner::LibSymbol(_) => V2::ZERO,
        FieldOwner::Sheet(sheet) => sheet.position,
        FieldOwner::Label(label) => label.text.pos,
    }
}

fn field_text_pos(field: &Field, owner: FieldOwner) -> V2 {
    match owner {
        FieldOwner::Symbol(symbol) => {
            transform_coordinate(&super::inverse_transform(&symbol.transform), field.text.pos - symbol.position) + symbol.position
        }
        _ => field.text.pos,
    }
}

pub fn field_bounding_box(field: &Field, shown: &str, owner: FieldOwner, ctx: &PlotContext) -> Box2I {
    let mut text = field.text.clone();
    text.pos = field_text_pos(field, owner);
    let bbox = eda_text::text_box(&text, shown, ctx.render.default_font(), -1, &ctx.settings.font_metrics);
    let origin = owner_position(owner);
    let pos = text.pos - origin;
    let begin = rotate_point(bbox.origin() - origin, pos, text_angle(&field.text));
    let end = rotate_point(bbox.end() - origin, pos, text_angle(&field.text));
    let transform = if let FieldOwner::Symbol(symbol) = owner { symbol.transform } else { Transform::IDENTITY };
    let mut out = Box2I::default();
    out.set_origin(transform_coordinate(&transform, begin));
    out.set_end(transform_coordinate(&transform, end));
    out.move_by(origin);
    out.normalize();
    out
}

pub fn plot_field(
    plotter: &mut dyn Plotter,
    field: &Field,
    owner: FieldOwner,
    background: bool,
    transform: &Transform,
    offset: V2,
    dimmed: bool,
    ctx: &PlotContext,
) {
    let text = ctx.field_shown_text(field, owner, true, 0);
    plot_field_text(plotter, field, &text, owner, background, transform, offset, dimmed, ctx);
}

#[allow(clippy::too_many_arguments)]
pub fn plot_field_text(
    plotter: &mut dyn Plotter,
    field: &Field,
    text: &str,
    owner: FieldOwner,
    background: bool,
    transform: &Transform,
    offset: V2,
    dimmed: bool,
    ctx: &PlotContext,
) {
    let visible = match owner {
        FieldOwner::Label(_) if field.id == FieldId::IntersheetRefs => ctx.settings.intersheet_refs_show,
        _ => field.text.visible,
    };
    if !visible || text.is_empty() || background {
        return;
    }
    let color_mode = plotter.color_mode();
    let mut color = ctx.render.layer_color(field_layer(field, owner));
    let mut pen_width = effective_text_pen_width(&field.text, ctx.render.default_pen_width());
    let text_color = color4d(field.text.color);
    if color_mode && text_color != Color4d::UNSPECIFIED {
        color = text_color;
    }
    if dimmed {
        dim(&mut color, ctx, color_mode);
    }
    pen_width = pen_width.max(ctx.render.min_pen_width());
    pen_width = pen_width.min(field.text.size.x.min(field.text.size.y) / 4);
    let mut orient = text_angle(&field.text);
    let mut text_pos = field.text.pos;
    let mut h_justify = field.text.h_align;
    let mut v_justify = field.text.v_align;
    if transform.y1 != 0 {
        orient = if orient.is_horizontal() { crate::geom::eda_angle::ANGLE_VERTICAL } else { crate::geom::eda_angle::ANGLE_HORIZONTAL };
    }
    match owner {
        FieldOwner::Symbol(_) => {
            h_justify = crate::font::HAlign::Center;
            v_justify = crate::font::VAlign::Center;
            text_pos = field_bounding_box(field, text, owner, ctx).centre();
        }
        FieldOwner::LibSymbol(_) => text_pos = transform_coordinate(transform, text_pos) + offset,
        FieldOwner::Label(label) => {
            if label.kind == crate::sch::label::LabelKind::Global {
                text_pos = text_pos + super::label::schematic_text_offset(label, ctx);
            } else if label.kind == crate::sch::label::LabelKind::Directive {
                let net_class = ctx.net_class(label.uuid);
                if net_class.color != Color4d::UNSPECIFIED && color_mode {
                    color = net_class.color.clone();
                }
            }
        }
        FieldOwner::Sheet(_) => {}
    }
    let font = eda_text::draw_font(&field.text, ctx.render.default_font());
    let mut attributes = eda_text::attributes(&field.text, ctx.render.default_font());
    attributes.stroke_width = pen_width;
    attributes.halign = h_justify;
    attributes.valign = v_justify;
    attributes.angle = Angle::from_degrees(orient.as_degrees());
    attributes.multiline = false;
    plotter.plot_text(text_pos, &color, text, &attributes, Some(font), &ctx.settings.font_metrics, None);
    if field.id == FieldId::IntersheetRefs
        && let FieldOwner::Label(label) = owner
    {
        let hrefs: Vec<String> = ctx.intersheet_ref_pages(label).iter().map(|page| format!("#{page}")).collect();
        let mut bbox = match ctx.intersheet_ref_boxes.get(&(ctx.sheet().screen, label.uuid)) {
            Some(text_box) => *text_box,
            None => field_bounding_box(field, text, owner, ctx),
        };
        bbox.move_by(super::label::schematic_text_offset(label, ctx));
        plotter.hyperlink_menu(bbox, &hrefs);
    }
}
