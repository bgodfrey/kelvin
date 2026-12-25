// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::ChangeTextType).

use crate::font::strings::{EscapeContext, escape_string};
use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::sch::bounding_box::label_box_expansion;
use crate::sch::common::{EdaText, HAlign, unescape_string};
use crate::sch::connectivity::connection::parse_bus_group;
use crate::sch::field::{Field, FieldId};
use crate::sch::format::ki_round;
use crate::sch::label::{Label, LabelKind, LabelShape, SpinStyle, set_spin_style, spin_style};
use crate::sch::screen::SchItem;
use crate::sch::text::{Text, TextBox, TextBoxLayer};
use crate::sch::transform::label_mirror;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_edit::{Work, autoplace_placed_label};
use super::sch_grid::{Grid, GridSizes, align};
use super::CommandError;

const KINDS: &[&str] = &["label", "global_label", "hierarchical_label", "netclass_flag", "text", "text_box"];

pub(super) const LABEL_CONVERT: CommandDef = CommandDef {
    name: "label.convert",
    effects: &[],
    title: "Change the kind of labels and texts",
    description: "Replaces each label, text, or text box with an item of another kind at the same place, as KiCad's \
                  change-to commands do. The new item has a new identifier and takes the text (as a valid net name \
                  for a label), the text attributes, and the hyperlink. A label keeps the shape and orientation of a \
                  label; a local label made from a global or hierarchical label, or the reverse, is mirrored as in \
                  KiCad. A label made from a text box sits at the box's text edge on the grid. A netclass flag made \
                  from a text or text box gets a Netclass field with the text. A text box made from a label or text \
                  covers the source's box with the default margins. Fields move between labels only. An item of the \
                  new kind stays as it is.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The labels, texts, and text boxes.").required(),
        ArgDef::new("kind", ArgKind::Text, "The new kind.").values(KINDS).required(),
        ArgDef::new("grid_current", ArgKind::Length, "The size of the current grid in nanometres; by default 50 mils."),
        ArgDef::new("grid_connectable", ArgKind::Length, "The size of the grid of connectable items in nanometres; by default 50 mils."),
        ArgDef::new("grid_wires", ArgKind::Length, "The size of the grid of wires in nanometres; by default 50 mils."),
        ArgDef::new("grid_text", ArgKind::Length, "The size of the grid of text in nanometres; by default 10 mils."),
        ArgDef::new("grid_graphics", ArgKind::Length, "The size of the grid of graphics in nanometres; by default the current grid."),
    ],
    kicad_actions: &[
        "eeschema.InteractiveEdit.toLabel",
        "eeschema.InteractiveEdit.toCLabel",
        "eeschema.InteractiveEdit.toHLabel",
        "eeschema.InteractiveEdit.toGLabel",
        "eeschema.InteractiveEdit.toText",
        "eeschema.InteractiveEdit.toTextBox",
    ],
    run: label_convert,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextType {
    Label(LabelKind),
    Text,
    TextBox,
}

fn text_type(item: &SchItem) -> Option<TextType> {
    match item {
        SchItem::Label(label) => Some(TextType::Label(label.kind)),
        SchItem::Text(_) => Some(TextType::Text),
        SchItem::TextBox(_) => Some(TextType::TextBox),
        _ => None,
    }
}

fn eda_text(item: &SchItem) -> &EdaText {
    match item {
        SchItem::Label(label) => &label.text,
        SchItem::Text(text) => &text.text,
        SchItem::TextBox(text_box) => &text_box.text,
        _ => unreachable!("a converted item has a text"),
    }
}

fn valid_netname(text: &str) -> String {
    let mut local = text.replace(['\n', '\r', '\t'], "_");
    if parse_bus_group(text).is_none() {
        local = local.replace(' ', "_");
    }
    let local = escape_string(&local, EscapeContext::NetName);
    if local.is_empty() { "<empty>".to_string() } else { local }
}

fn text_box_anchor(design: &Design, doc: DocId, item: &SchItem, text_box: &TextBox, convert_to: TextType, grid: i32) -> (V2, SpinStyle) {
    let [margin_left, margin_top, margin_right, margin_bottom] = text_box.margins;
    let mut bbox = Work::new(design, doc).bbox(item);
    bbox.set_origin(V2::new(bbox.left() + margin_left, bbox.top() + margin_top));
    bbox.set_end(V2::new(bbox.right() - margin_right, bbox.bottom() - margin_bottom));
    if matches!(convert_to, TextType::Label(LabelKind::Local | LabelKind::Hierarchical | LabelKind::Global)) {
        let expansion = ki_round(design.drawing.label_size_ratio * f64::from(text_box.text.size.y));
        bbox.inflate(expansion, expansion);
    }
    let right = text_box.text.h_align == HAlign::Right;
    let (spin, position) = match (EdaAngle::degrees(text_box.text.angle).is_vertical(), right) {
        (true, true) => (SpinStyle::Bottom, V2::new(bbox.centre().x, bbox.origin().y)),
        (true, false) => (SpinStyle::Up, V2::new(bbox.centre().x, bbox.end().y)),
        (false, true) => (SpinStyle::Left, V2::new(bbox.end().x, bbox.centre().y)),
        (false, false) => (SpinStyle::Right, V2::new(bbox.origin().x, bbox.centre().y)),
    };
    (align(position, grid, true), spin)
}

fn new_label(design: &Design, doc: DocId, item: &SchItem, kind: LabelKind, text: &str, position: V2, spin: SpinStyle, shape: LabelShape) -> Label {
    let mut label = Label::new(kind);
    if kind == LabelKind::Directive && !matches!(item, SchItem::Label(_)) {
        let mut netclass = Field::new(FieldId::User, "Netclass", label.next_field_ordinal());
        netclass.set_text(text);
        netclass.text.pos = position;
        label.fields.push(netclass);
    }
    let mut attributes = eda_text(item).clone();
    attributes.text = if kind == LabelKind::Directive { String::new() } else { valid_netname(text) };
    attributes.pos = position;
    label.text = attributes;
    label.shape = if kind == LabelKind::Directive { LabelShape::Round } else { shape };
    let centers = label.centers_vertically();
    set_spin_style(&mut label.text, spin, centers);
    if let SchItem::Label(source) = item {
        let local_and_global = |kind: LabelKind| matches!(kind, LabelKind::Global | LabelKind::Hierarchical);
        if (kind == LabelKind::Local && local_and_global(source.kind)) || (source.kind == LabelKind::Local && local_and_global(kind)) {
            match spin {
                SpinStyle::Up | SpinStyle::Bottom => label_mirror(&mut label, position.y, FlipDirection::TopBottom),
                SpinStyle::Left | SpinStyle::Right => label_mirror(&mut label, position.x, FlipDirection::LeftRight),
            }
        }
    }
    autoplace_placed_label(design, doc, &mut label);
    if let SchItem::Label(source) = item {
        label.fields.extend(source.fields.iter().cloned());
        if kind != LabelKind::Global {
            label.fields.retain(|field| field.id != FieldId::IntersheetRefs);
        }
    }
    label
}

fn new_text_box(design: &Design, doc: DocId, item: &SchItem, text: &str) -> TextBox {
    let mut text_box = TextBox::new(TextBoxLayer::Notes, Kiid::random());
    let mut bbox = Work::new(design, doc).bbox(item);
    if let SchItem::Label(label) = item {
        let expansion = label_box_expansion(&label.text, &design.drawing);
        bbox.inflate(-expansion, -expansion);
    }
    let source = eda_text(item);
    let mut attributes = source.clone();
    attributes.text = text.to_string();
    attributes.pos = text_box.text.pos;
    text_box.text = attributes;
    let [margin_left, margin_top, margin_right, margin_bottom] = text_box.margins;
    bbox.set_origin(V2::new(bbox.left() - margin_left, bbox.top() - margin_top));
    bbox.set_end(V2::new(bbox.right() + margin_right, bbox.bottom() + margin_bottom));
    let mut top_left = bbox.position();
    let mut bot_right = bbox.end();
    let slop = text_box.legacy_text_margin() / 20;
    let right = source.h_align == HAlign::Right;
    match (source.angle == 90.0, right) {
        (true, true) => bot_right.y += slop,
        (true, false) => top_left.y -= slop,
        (false, true) => top_left.x -= slop,
        (false, false) => bot_right.x += slop,
    }
    text_box.start = top_left;
    text_box.end = bot_right;
    text_box
}

fn change_text_type(design: &Design, doc: DocId, item: &SchItem, convert_to: TextType, grid: i32) -> SchItem {
    let mut position = eda_text(item).pos;
    let mut spin = SpinStyle::Right;
    let mut shape = LabelShape::Unspecified;
    let text = match item {
        SchItem::Label(label) if label.kind == LabelKind::Directive => {
            spin = spin_style(&label.text);
            "<empty>".to_string()
        }
        SchItem::Label(label) => {
            spin = spin_style(&label.text);
            shape = label.shape;
            unescape_string(&label.text.text)
        }
        SchItem::Text(text) => text.text.text.clone(),
        SchItem::TextBox(text_box) => {
            (position, spin) = text_box_anchor(design, doc, item, text_box, convert_to, grid);
            text_box.text.text.clone()
        }
        _ => unreachable!("a converted item has a text"),
    };
    match convert_to {
        TextType::Label(kind) => SchItem::Label(new_label(design, doc, item, kind, &text, position, spin, shape)),
        TextType::Text => {
            let mut new_text = Text::new(Kiid::random());
            let mut attributes = eda_text(item).clone();
            attributes.text = text;
            attributes.pos = position;
            new_text.text = attributes;
            SchItem::Text(new_text)
        }
        TextType::TextBox => SchItem::TextBox(new_text_box(design, doc, item, &text)),
    }
}

fn label_convert(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let convert_to = match args.text("kind") {
        "global_label" => TextType::Label(LabelKind::Global),
        "hierarchical_label" => TextType::Label(LabelKind::Hierarchical),
        "netclass_flag" => TextType::Label(LabelKind::Directive),
        "text" => TextType::Text,
        "text_box" => TextType::TextBox,
        _ => TextType::Label(LabelKind::Local),
    };
    let grid = GridSizes::of(args).of_kind(Grid::Current);
    for &id in args.ids("ids") {
        let doc = commit.find(id)?;
        let found = commit.design().sch_item(doc, id);
        let Some(item) = found.filter(|item| text_type(item).is_some()) else {
            return Err(CommandError::argument("ids", format!("{id} is not a schematic label, text, or text box")));
        };
        if text_type(item) == Some(convert_to) {
            continue;
        }
        let new_item = change_text_type(commit.design(), doc, item, convert_to, grid);
        commit.remove(doc, id)?;
        commit.add(doc, Item::Sch(new_item))?;
    }
    Ok(())
}
