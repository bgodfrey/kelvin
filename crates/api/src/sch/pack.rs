// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) Serialize methods of eeschema/sch_line.cpp, sch_junction.cpp,
// sch_no_connect.cpp, sch_bus_entry.cpp, sch_label.cpp, sch_field.cpp, sch_shape.cpp, sch_text.cpp, sch_textbox.cpp, sch_sheet.cpp
// and sch_sheet_pin.cpp, with common/eda_text.cpp and common/eda_shape.cpp for the schematic model.

use kelvin_engine::geom::V2;
use kelvin_engine::sch::common::{Color, EdaText, Fill, FillType, KiidPath, LibId, Stroke};
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::items::{BusEntry, Junction, Line, LineLayer, NoConnect};
use kelvin_engine::sch::label::{self, Label, LabelKind};
use kelvin_engine::sch::shape::{Shape, ShapeKind};
use kelvin_engine::sch::sheet::{Sheet, SheetPin};
use kelvin_engine::sch::text::{Text, TextBox};
use prost_types::Any;

use super::enums;
use crate::kiapi::common::types as ct;
use crate::kiapi::schematic::types as st;
use crate::utils::{locked_state, pack_any, pack_kiid};

const NM_PER_IU: i64 = 100;
const NO_CONNECT_SIZE: i32 = 12192;

pub(super) fn vector(v: V2) -> Option<ct::Vector2> {
    Some(ct::Vector2 { x_nm: i64::from(v.x) * NM_PER_IU, y_nm: i64::from(v.y) * NM_PER_IU })
}

pub(super) fn distance(value: i32) -> Option<ct::Distance> {
    Some(ct::Distance { value_nm: i64::from(value) * NM_PER_IU })
}

fn color(color: Color) -> Option<ct::Color> {
    (color != Color::UNSPECIFIED).then_some(ct::Color { r: color.r, g: color.g, b: color.b, a: color.a })
}

pub(super) fn stroke(stroke: &Stroke) -> Option<ct::StrokeAttributes> {
    Some(ct::StrokeAttributes { width: distance(stroke.width), style: enums::line_style(stroke.style), color: color(stroke.color) })
}

fn fill(fill: &Fill) -> Option<ct::GraphicFillAttributes> {
    Some(ct::GraphicFillAttributes { fill_type: enums::fill_type(fill.kind), color: color(fill.color) })
}

pub(super) fn lib_id(id: &LibId) -> Option<ct::LibraryIdentifier> {
    Some(ct::LibraryIdentifier { library_nickname: id.lib_nickname.clone(), entry_name: id.item_name.clone() })
}

pub(super) fn sheet_path(path: &KiidPath, human_readable: String) -> ct::SheetPath {
    ct::SheetPath { path: path.0.iter().filter_map(|id| pack_kiid(*id)).collect(), path_human_readable: human_readable }
}

fn text_attributes(text: &EdaText) -> Option<ct::TextAttributes> {
    Some(ct::TextAttributes {
        font_name: text.font.clone(),
        horizontal_alignment: enums::h_align(text.h_align),
        vertical_alignment: enums::v_align(text.v_align),
        angle: Some(ct::Angle { value_degrees: text.angle }),
        line_spacing: text.line_spacing,
        stroke_width: distance(text.thickness),
        italic: text.italic,
        bold: text.bold,
        underlined: false,
        visible: true,
        mirrored: text.mirrored,
        multiline: text.multiline,
        keep_upright: false,
        size: vector(text.size),
        color: color(text.color),
    })
}

fn eda_text(text: &EdaText) -> Option<ct::Text> {
    Some(ct::Text { position: vector(text.pos), attributes: text_attributes(text), text: text.text.clone(), hyperlink: text.hyperlink.clone() })
}

pub(super) fn field(field: &Field) -> st::SchematicField {
    st::SchematicField {
        name: if field.id.is_mandatory() { field.id.canonical_name().to_owned() } else { field.name.clone() },
        text: eda_text(&field.text),
        visible: field.text.visible,
        show_name: field.show_name,
        allow_auto_place: field.can_autoplace,
        is_private: field.private,
    }
}

fn label_field(field: &Field) -> st::SchematicField {
    let mut packed = self::field(field);
    match packed.name.as_str() {
        "Intersheetrefs" => packed.name = "Sheet References".to_string(),
        "Netclass" => packed.name = "Net Class".to_string(),
        _ => {}
    }
    packed
}

pub(super) fn user_fields(fields: &[Field]) -> Vec<st::SchematicField> {
    fields.iter().filter(|field| !field.id.is_mandatory()).map(self::field).collect()
}

pub(super) fn line(line: &Line) -> Any {
    let kind = match line.layer {
        LineLayer::Wire => st::SchematicLineType::SltWire,
        LineLayer::Bus => st::SchematicLineType::SltBus,
        LineLayer::Notes => st::SchematicLineType::SltGraphic,
    };
    pack_any(&st::SchematicLine {
        id: pack_kiid(line.uuid),
        start: vector(line.start),
        end: vector(line.end),
        r#type: kind as i32,
        stroke: stroke(&line.stroke),
        locked: locked_state(false),
    })
}

pub(super) fn junction(junction: &Junction) -> Any {
    pack_any(&st::Junction {
        id: pack_kiid(junction.uuid),
        position: vector(junction.position),
        diameter: distance(junction.diameter),
        color: color(junction.color),
        locked: locked_state(false),
    })
}

pub(super) fn no_connect(marker: &NoConnect) -> Any {
    pack_any(&st::NoConnectMarker {
        id: pack_kiid(marker.uuid),
        position: vector(marker.position),
        size: distance(NO_CONNECT_SIZE),
        locked: locked_state(false),
    })
}

pub(super) fn bus_entry(entry: &BusEntry) -> Any {
    pack_any(&st::BusEntry {
        id: pack_kiid(entry.uuid),
        position: vector(entry.position),
        size: vector(entry.size),
        stroke: stroke(&entry.stroke),
        locked: locked_state(false),
        r#type: st::BusEntryType::BetWireToBus as i32,
    })
}

pub(super) fn label(label: &Label) -> Any {
    let id = pack_kiid(label.uuid);
    let position = vector(label.text.pos);
    let text = eda_text(&label.text);
    let spin_style = enums::spin_style(label::spin_style(&label.text));
    let shape = enums::label_shape(label.shape);
    let fields = label.fields.iter().filter(|field| !field.id.is_mandatory()).map(label_field).collect();
    let locked = locked_state(false);
    let fields_autoplaced = label.fields_autoplaced;
    match label.kind {
        LabelKind::Local => pack_any(&st::LocalLabel { id, position, text, spin_style, fields, locked, fields_autoplaced }),
        LabelKind::Global => {
            let intersheet_refs_field = label.fields.iter().find(|field| field.id == FieldId::IntersheetRefs).map(label_field);
            pack_any(&st::GlobalLabel { id, position, text, spin_style, shape, fields, locked, intersheet_refs_field, fields_autoplaced })
        }
        LabelKind::Hierarchical => pack_any(&st::HierarchicalLabel { id, position, text, spin_style, shape, fields, locked, fields_autoplaced }),
        LabelKind::Directive => pack_any(&st::DirectiveLabel {
            id,
            position,
            text,
            spin_style,
            shape,
            fields,
            locked,
            pin_length: distance(label.pin_length),
            symbol_size: distance(kelvin_engine::sch::format::mils_to_iu(20.0)),
            fields_autoplaced,
        }),
    }
}

fn polygon(points: &[V2], closed: bool) -> ct::graphic_shape::Geometry {
    let nodes = points.iter().map(|point| ct::PolyLineNode { geometry: vector(*point).map(ct::poly_line_node::Geometry::Point) }).collect();
    let outline = Some(ct::PolyLine { nodes, closed });
    ct::graphic_shape::Geometry::Polygon(ct::PolySet { polygons: vec![ct::PolygonWithHoles { outline, holes: Vec::new() }] })
}

pub(super) fn shape(shape: &Shape) -> Any {
    pack_any(&st::SchematicGraphicShape { shape: Some(graphic_shape(shape)), id: pack_kiid(shape.uuid), locked: locked_state(false) })
}

pub(super) fn graphic_shape(shape: &Shape) -> ct::GraphicShape {
    use ct::graphic_shape::Geometry;
    let geometry = match shape.kind {
        ShapeKind::Rectangle => Geometry::Rectangle(ct::GraphicRectangleAttributes {
            top_left: vector(shape.start),
            bottom_right: vector(shape.end),
            corner_radius: distance(shape.corner_radius),
        }),
        ShapeKind::Arc => Geometry::Arc(ct::GraphicArcAttributes { start: vector(shape.start), mid: vector(shape.arc_mid()), end: vector(shape.end) }),
        ShapeKind::Circle => Geometry::Circle(ct::GraphicCircleAttributes { center: vector(shape.start), radius_point: vector(shape.end) }),
        ShapeKind::Poly => polygon(&shape.points, false),
        ShapeKind::Ellipse | ShapeKind::EllipseArc => polygon(&shape.ellipse_points(), shape.kind == ShapeKind::Ellipse),
        ShapeKind::Bezier => Geometry::Bezier(ct::GraphicBezierAttributes {
            start: vector(shape.start),
            control1: vector(shape.bezier_c1),
            control2: vector(shape.bezier_c2),
            end: vector(shape.end),
        }),
    };
    let attributes = Some(ct::GraphicAttributes { stroke: stroke(&shape.stroke), fill: fill(&shape.fill) });
    ct::GraphicShape { attributes, geometry: Some(geometry) }
}

pub(super) fn text(text: &Text) -> Any {
    pack_any(&st::SchematicText {
        id: pack_kiid(text.uuid),
        text: eda_text(&text.text),
        locked: locked_state(false),
        exclude_from_sim: text.excluded_from_sim,
    })
}

pub(super) fn text_box(text_box: &TextBox) -> Any {
    pack_any(&text_box_message(text_box))
}

pub(super) fn text_box_message(text_box: &TextBox) -> st::SchematicTextBox {
    let attributes = text_attributes(&text_box.text).map(|attributes| ct::TextAttributes { visible: false, ..attributes });
    st::SchematicTextBox {
        id: pack_kiid(text_box.uuid),
        textbox: Some(ct::TextBox {
            top_left: vector(text_box.start),
            bottom_right: vector(text_box.end),
            attributes,
            text: text_box.text.text.clone(),
            border_enabled: text_box.stroke.width >= 0,
            ..Default::default()
        }),
        graphic_attributes: Some(ct::GraphicAttributes { stroke: stroke(&text_box.stroke), fill: fill(&text_box.fill) }),
        locked: locked_state(false),
        exclude_from_sim: text_box.excluded_from_sim,
        margin_left: distance(text_box.margins[0]),
        margin_top: distance(text_box.margins[1]),
        margin_right: distance(text_box.margins[2]),
        margin_bottom: distance(text_box.margins[3]),
    }
}

fn sheet_pin(pin: &SheetPin) -> st::SheetPin {
    st::SheetPin {
        id: pack_kiid(pin.uuid),
        position: vector(pin.text.pos),
        text: eda_text(&pin.text),
        spin_style: enums::spin_style(label::spin_style(&pin.text)),
        shape: enums::label_shape(pin.shape),
        side: enums::sheet_side(pin.side),
        locked: locked_state(false),
    }
}

pub(super) fn sheet(sheet: &Sheet, path: &KiidPath, human_readable: String) -> Any {
    let filled = sheet.background_color != Color::UNSPECIFIED;
    let instance = sheet.instances.iter().find(|instance| &instance.path == path);
    let variants = instance.iter().flat_map(|instance| instance.variants.values()).map(|variant| st::SheetVariant {
        name: variant.name.clone(),
        description: None,
        exclude_from_sim: Some(variant.excluded_from_sim),
        exclude_from_bom: Some(variant.excluded_from_bom),
        dnp: Some(variant.dnp),
        fields: variant.fields.clone(),
    });
    pack_any(&st::SheetSymbol {
        id: pack_kiid(sheet.uuid),
        position: vector(sheet.position),
        size: vector(sheet.size),
        border_stroke: Some(ct::StrokeAttributes {
            width: distance(sheet.border_width),
            style: ct::StrokeLineStyle::SlsSolid as i32,
            color: color(sheet.border_color),
        }),
        fill: fill(&Fill { kind: if filled { FillType::Color } else { FillType::None }, color: sheet.background_color }),
        locked: locked_state(false),
        name_field: sheet.field(FieldId::SheetName).map(field),
        filename_field: sheet.field(FieldId::SheetFilename).map(field),
        user_fields: user_fields(&sheet.fields),
        pins: sheet.pins.iter().map(sheet_pin).collect(),
        exclude_from_sim: sheet.excluded_from_sim,
        exclude_from_bom: sheet.excluded_from_bom,
        exclude_from_board: sheet.excluded_from_board,
        dnp: sheet.dnp,
        path: Some(sheet_path(path, human_readable)),
        page_number: instance.map(|instance| instance.page_number.clone()).unwrap_or_default(),
        fields_autoplaced: sheet.fields_autoplaced,
        variants: Some(st::SheetVariants { variants: variants.collect() }),
    })
}
