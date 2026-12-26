// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) Deserialize methods of eeschema/sch_line.cpp, sch_junction.cpp,
// sch_no_connect.cpp, sch_bus_entry.cpp, sch_label.cpp, sch_field.cpp, sch_shape.cpp, sch_text.cpp, sch_textbox.cpp, sch_sheet.cpp
// and sch_sheet_pin.cpp, with common/api/api_text_attributes.cpp, common/eda_text.cpp and common/eda_shape.cpp for the schematic model.

use kelvin_engine::geom::V2;
use kelvin_engine::sch::common::{Color, EdaText, Fill, FillType, LibId, Stroke};
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::items::{BusEntry, Junction, Line, LineLayer, NoConnect};
use kelvin_engine::sch::label::{set_spin_style, Label, LabelKind};
use kelvin_engine::sch::line_ending::NO_ENDINGS;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::shape::{Shape, ShapeKind};
use kelvin_engine::sch::sheet::{Sheet, SheetPin};
use kelvin_engine::sch::text::{Text, TextBox, TextBoxLayer};
use prost_types::Any;

use super::enums;
use crate::kiapi::common::types as ct;
use crate::kiapi::schematic::types as st;
use crate::utils::{kiid_or_random, unpack_any};

const NM_PER_IU: f64 = 100.0;
const STROKE_FONT: &str = "KiCad Font";

fn iu(nm: i64) -> i32 {
    (nm as f64 / NM_PER_IU).round() as i32
}

pub(super) fn vector(v: Option<&ct::Vector2>) -> V2 {
    v.map_or(V2::ZERO, |v| V2::new(iu(v.x_nm), iu(v.y_nm)))
}

pub(super) fn distance(value: Option<&ct::Distance>) -> i32 {
    value.map_or(0, |value| iu(value.value_nm))
}

pub(super) fn lib_id(id: Option<&ct::LibraryIdentifier>) -> LibId {
    id.map_or_else(LibId::default, |id| LibId { lib_nickname: id.library_nickname.clone(), item_name: id.entry_name.clone() })
}

fn color(color: Option<&ct::Color>) -> Color {
    color.map_or(Color::UNSPECIFIED, |c| Color { r: c.r.clamp(0.0, 1.0), g: c.g.clamp(0.0, 1.0), b: c.b.clamp(0.0, 1.0), a: c.a.clamp(0.0, 1.0) })
}

fn stroke(input: Option<&ct::StrokeAttributes>) -> Stroke {
    let input = input.cloned().unwrap_or_default();
    Stroke { width: distance(input.width.as_ref()), style: enums::to_line_style(input.style), color: color(input.color.as_ref()) }
}

fn fill(input: Option<&ct::GraphicFillAttributes>) -> Fill {
    input.map_or_else(Fill::default, |input| Fill { kind: enums::to_fill_type(input.fill_type), color: color(input.color.as_ref()) })
}

fn text_attributes(text: &mut EdaText, input: &ct::TextAttributes) {
    text.bold = input.bold;
    text.italic = input.italic;
    text.mirrored = input.mirrored;
    text.multiline = input.multiline;
    text.size = vector(input.size.as_ref());
    if !input.font_name.is_empty() {
        text.font = if input.font_name == STROKE_FONT { String::new() } else { input.font_name.clone() };
    }
    text.angle = input.angle.as_ref().map_or(0.0, |angle| angle.value_degrees);
    text.line_spacing = if input.line_spacing == 0.0 { 1.0 } else { input.line_spacing };
    text.thickness = distance(input.stroke_width.as_ref());
    text.h_align = enums::to_h_align(input.horizontal_alignment);
    text.v_align = enums::to_v_align(input.vertical_alignment);
    text.color = color(input.color.as_ref());
}

fn place_text(text: &mut EdaText, input: &ct::Text) {
    text.hyperlink = input.hyperlink.clone();
    text.pos = vector(input.position.as_ref());
    if let Some(attributes) = &input.attributes {
        text_attributes(text, attributes);
    }
}

fn eda_text(text: &mut EdaText, input: Option<&ct::Text>) {
    let input = input.cloned().unwrap_or_default();
    text.text = input.text.clone();
    place_text(text, &input);
}

pub(super) fn field(field: &mut Field, input: Option<&st::SchematicField>) {
    let input = input.cloned().unwrap_or_default();
    if !field.id.is_mandatory() {
        field.set_name(&input.name);
    }
    field.text.visible = input.visible;
    field.show_name = input.show_name;
    field.can_autoplace = input.allow_auto_place;
    field.private = input.is_private;
    let text = input.text.unwrap_or_default();
    field.set_text(&text.text);
    place_text(&mut field.text, &text);
}

pub(super) fn new_field(id: FieldId, input: &st::SchematicField, ordinal: i32) -> Field {
    let mut made = Field::new(id, &input.name, ordinal);
    field(&mut made, Some(input));
    made
}

fn line(input: &st::SchematicLine) -> Line {
    let layer = match input.r#type() {
        st::SchematicLineType::SltWire => LineLayer::Wire,
        st::SchematicLineType::SltBus => LineLayer::Bus,
        _ => LineLayer::Notes,
    };
    let (start, end) = (vector(input.start.as_ref()), vector(input.end.as_ref()));
    Line { layer, start, end, stroke: stroke(input.stroke.as_ref()), uuid: kiid_or_random(input.id.as_ref()), endings: NO_ENDINGS }
}

fn bus_entry(input: &st::BusEntry) -> Option<BusEntry> {
    let known = input.r#type() == st::BusEntryType::BetWireToBus;
    known.then(|| BusEntry {
        position: vector(input.position.as_ref()),
        size: vector(input.size.as_ref()),
        stroke: stroke(input.stroke.as_ref()),
        uuid: kiid_or_random(input.id.as_ref()),
    })
}

struct LabelParts<'a> {
    id: Option<&'a ct::Kiid>,
    position: Option<&'a ct::Vector2>,
    text: Option<&'a ct::Text>,
    spin_style: i32,
    fields: &'a [st::SchematicField],
    fields_autoplaced: bool,
}

macro_rules! label_parts {
    ($input:expr) => {
        LabelParts {
            id: $input.id.as_ref(),
            position: $input.position.as_ref(),
            text: $input.text.as_ref(),
            spin_style: $input.spin_style,
            fields: &$input.fields,
            fields_autoplaced: $input.fields_autoplaced,
        }
    };
}

fn label(kind: LabelKind, parts: &LabelParts) -> Label {
    let mut label = Label::new(kind);
    label.uuid = kiid_or_random(parts.id);
    eda_text(&mut label.text, parts.text);
    let centered = label.centers_vertically();
    set_spin_style(&mut label.text, enums::to_spin_style(parts.spin_style), centered);
    label.text.pos = vector(parts.position);
    label.fields_autoplaced = parts.fields_autoplaced;
    label.fields.clear();
    if kind == LabelKind::Global {
        label.fields.push(Field::new(FieldId::IntersheetRefs, "Intersheetrefs", 0));
    }
    for input in parts.fields.iter().filter(|field| kind != LabelKind::Global || field.name != "Sheet References") {
        let ordinal = label.next_field_ordinal();
        label.fields.push(new_field(FieldId::User, input, ordinal));
    }
    label
}

fn global_label(input: &st::GlobalLabel) -> Label {
    let mut made = label(LabelKind::Global, &label_parts!(input));
    made.shape = enums::to_label_shape(input.shape);
    if let Some(refs) = &input.intersheet_refs_field {
        field(&mut made.fields[0], Some(refs));
    }
    made
}

fn directive_label(input: &st::DirectiveLabel) -> Label {
    let mut made = label(LabelKind::Directive, &label_parts!(input));
    made.shape = enums::to_label_shape(input.shape);
    if input.pin_length.is_some() {
        made.pin_length = distance(input.pin_length.as_ref());
    }
    made
}

pub(super) fn shape(input: &st::SchematicGraphicShape) -> Option<Shape> {
    use ct::graphic_shape::Geometry;
    let graphic = input.shape.as_ref()?;
    let uuid = kiid_or_random(input.id.as_ref());
    let v = |v: &Option<ct::Vector2>| vector(v.as_ref());
    let mut shape = match graphic.geometry.as_ref()? {
        Geometry::Rectangle(given) => {
            let mut shape = Shape::new(ShapeKind::Rectangle, uuid);
            (shape.start, shape.end) = (v(&given.top_left), v(&given.bottom_right));
            shape.set_corner_radius(distance(given.corner_radius.as_ref()));
            shape
        }
        Geometry::Arc(given) => {
            let mut shape = Shape::new(ShapeKind::Arc, uuid);
            shape.set_arc_geometry(v(&given.start), v(&given.mid), v(&given.end));
            shape
        }
        Geometry::Circle(given) => {
            let mut shape = Shape::new(ShapeKind::Circle, uuid);
            (shape.start, shape.end) = (v(&given.center), v(&given.radius_point));
            shape
        }
        Geometry::Polygon(given) => {
            let mut shape = Shape::new(ShapeKind::Poly, uuid);
            let nodes = given.polygons.first().and_then(|polygon| polygon.outline.as_ref()).map(|outline| outline.nodes.as_slice()).unwrap_or_default();
            shape.points = nodes
                .iter()
                .map(|node| match &node.geometry {
                    Some(ct::poly_line_node::Geometry::Point(point)) => Some(vector(Some(point))),
                    _ => None,
                })
                .collect::<Option<Vec<V2>>>()
                .filter(|points| !points.is_empty())?;
            shape
        }
        Geometry::Bezier(given) => {
            let mut shape = Shape::new(ShapeKind::Bezier, uuid);
            (shape.start, shape.end) = (v(&given.start), v(&given.end));
            (shape.bezier_c1, shape.bezier_c2) = (v(&given.control1), v(&given.control2));
            shape
        }
        _ => return None,
    };
    let attributes = graphic.attributes.clone().unwrap_or_default();
    shape.stroke = stroke(attributes.stroke.as_ref());
    shape.fill = fill(attributes.fill.as_ref());
    Some(shape)
}

pub(super) fn text(input: &st::SchematicText) -> Text {
    let mut text = Text::new(kiid_or_random(input.id.as_ref()));
    text.excluded_from_sim = input.exclude_from_sim;
    eda_text(&mut text.text, input.text.as_ref());
    text
}

pub(super) fn text_box(input: &st::SchematicTextBox, layer: TextBoxLayer) -> TextBox {
    let mut made = TextBox::new(layer, kiid_or_random(input.id.as_ref()));
    let given = input.textbox.clone().unwrap_or_default();
    made.excluded_from_sim = input.exclude_from_sim;
    (made.start, made.end) = (vector(given.top_left.as_ref()), vector(given.bottom_right.as_ref()));
    made.text.text = given.text;
    let margins = [&input.margin_left, &input.margin_top, &input.margin_right, &input.margin_bottom];
    for (margin, given) in made.margins.iter_mut().zip(margins) {
        if given.is_some() {
            *margin = distance(given.as_ref());
        }
    }
    if let Some(attributes) = &given.attributes {
        text_attributes(&mut made.text, attributes);
    }
    if let Some(attributes) = &input.graphic_attributes {
        made.stroke = stroke(attributes.stroke.as_ref());
        made.stroke.width = if given.border_enabled { made.stroke.width.max(0) } else { -1 };
        made.fill = fill(attributes.fill.as_ref());
    }
    made
}

fn sheet_pin(sheet: &Sheet, input: &st::SheetPin) -> SheetPin {
    let mut pin = sheet.new_pin("");
    pin.uuid = kiid_or_random(input.id.as_ref());
    eda_text(&mut pin.text, input.text.as_ref());
    pin.text.pos = vector(input.position.as_ref());
    if input.side() != st::SheetSide::ShsUnknown {
        sheet.set_side(&mut pin, enums::to_sheet_side(input.side));
    }
    set_spin_style(&mut pin.text, enums::to_spin_style(input.spin_style), true);
    pin.shape = enums::to_label_shape(input.shape);
    pin
}

pub(super) fn sheet(input: &st::SheetSymbol) -> Sheet {
    let mut sheet = Sheet::new();
    sheet.uuid = kiid_or_random(input.id.as_ref());
    sheet.position = vector(input.position.as_ref());
    sheet.size = vector(input.size.as_ref());
    sheet.fields_autoplaced = input.fields_autoplaced;
    sheet.excluded_from_sim = input.exclude_from_sim;
    sheet.excluded_from_bom = input.exclude_from_bom;
    sheet.excluded_from_board = input.exclude_from_board;
    sheet.dnp = input.dnp;
    let border = stroke(input.border_stroke.as_ref());
    (sheet.border_width, sheet.border_color) = (border.width, border.color);
    let background = fill(input.fill.as_ref());
    sheet.background_color = if background.kind == FillType::None { Color::UNSPECIFIED } else { background.color };
    let mut fields = std::mem::take(&mut sheet.fields);
    for made in &mut fields {
        field(made, if made.id == FieldId::SheetName { input.name_field.as_ref() } else { input.filename_field.as_ref() });
    }
    fields.extend(input.user_fields.iter().map(|given| new_field(FieldId::SheetUser, given, 0)));
    sheet.set_fields(fields);
    sheet.pins = input.pins.iter().map(|pin| sheet_pin(&sheet, pin)).collect();
    sheet
}

pub(super) enum Unpacked {
    Item(SchItem),
    Symbol(Box<st::SchematicSymbolInstance>),
    Sheet(Box<st::SheetSymbol>),
}

pub(super) fn item(any: &Any) -> Option<Result<Unpacked, &'static str>> {
    macro_rules! message {
        ($kind:ty, $class:literal) => {
            unpack_any::<$kind>(any).ok_or($class)
        };
    }
    let item = |item: SchItem| Unpacked::Item(item);
    let name = any.type_url.rsplit_once('/').map_or(any.type_url.as_str(), |(_, name)| name);
    Some(match name.strip_prefix("kiapi.schematic.types.")? {
        "SchematicSymbolInstance" => message!(st::SchematicSymbolInstance, "SCH_SYMBOL").map(|input| Unpacked::Symbol(Box::new(input))),
        "SheetSymbol" => message!(st::SheetSymbol, "SCH_SHEET").map(|input| Unpacked::Sheet(Box::new(input))),
        "SchematicLine" => message!(st::SchematicLine, "SCH_LINE").map(|input| item(SchItem::Line(line(&input)))),
        "Junction" => message!(st::Junction, "SCH_JUNCTION").map(|input| {
            item(SchItem::Junction(Junction {
                position: vector(input.position.as_ref()),
                diameter: distance(input.diameter.as_ref()),
                color: color(input.color.as_ref()),
                uuid: kiid_or_random(input.id.as_ref()),
            }))
        }),
        "NoConnectMarker" => message!(st::NoConnectMarker, "SCH_NO_CONNECT")
            .map(|input| item(SchItem::NoConnect(NoConnect { position: vector(input.position.as_ref()), uuid: kiid_or_random(input.id.as_ref()) }))),
        "BusEntry" => message!(st::BusEntry, "SCH_BUS_WIRE_ENTRY")
            .and_then(|input| bus_entry(&input).ok_or("SCH_BUS_WIRE_ENTRY"))
            .map(|entry| item(SchItem::BusEntry(entry))),
        "LocalLabel" => message!(st::LocalLabel, "SCH_LABEL").map(|input| item(SchItem::Label(label(LabelKind::Local, &label_parts!(input))))),
        "GlobalLabel" => message!(st::GlobalLabel, "SCH_GLOBALLABEL").map(|input| item(SchItem::Label(global_label(&input)))),
        "HierarchicalLabel" => message!(st::HierarchicalLabel, "SCH_HIERLABEL").map(|input| {
            let mut made = label(LabelKind::Hierarchical, &label_parts!(input));
            made.shape = enums::to_label_shape(input.shape);
            item(SchItem::Label(made))
        }),
        "DirectiveLabel" => message!(st::DirectiveLabel, "SCH_DIRECTIVE_LABEL").map(|input| item(SchItem::Label(directive_label(&input)))),
        "SchematicGraphicShape" => message!(st::SchematicGraphicShape, "SCH_SHAPE")
            .and_then(|input| shape(&input).ok_or("SCH_SHAPE"))
            .map(|shape| item(SchItem::Shape(shape))),
        "SchematicText" => message!(st::SchematicText, "SCH_TEXT").map(|input| item(SchItem::Text(text(&input)))),
        "SchematicTextBox" => message!(st::SchematicTextBox, "SCH_TEXTBOX").map(|input| item(SchItem::TextBox(text_box(&input, TextBoxLayer::Notes)))),
        _ => return None,
    })
}
