// Port of KiCad 10.0.8 eeschema/dialogs/dialog_global_edit_text_and_graphics.cpp (visitItem, processItem and TransferDataFromWindow of the schematic editor).

use std::collections::{BTreeMap, HashSet};

use crate::kiid::Kiid;
use crate::libeval::units::wild_compare_string;
use crate::sch::common::{Color, EdaText, FillType, HAlign, LineStyle, Stroke, VAlign, unescape_string};
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::graph::ConnectionGraph;
use crate::sch::connectivity::items::ItemType;
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::label::{LabelKind, SpinStyle, set_spin_style};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_connection::recalculate;
use super::sch_create::to_iu;
use super::sch_draw::{h_align, line_style, v_align};
use super::CommandError;

const SCOPE: &str = "Visit these items, as the Scope check boxes of the dialog.";
pub(super) const MIN_TEXT_SIZE: i64 = 25_400;
pub(super) const MAX_TEXT_SIZE: i64 = 254_000_000;

pub(super) const SCH_EDIT_TEXT_AND_GRAPHICS: CommandDef = CommandDef {
    name: "schematic.edit_text_and_graphics",
    effects: &[],
    title: "Edit text and graphic properties",
    description: "Edits the text and graphic items of every sheet of the schematic in one step, as KiCad's Edit Text and Graphic \
                  Properties dialog of the schematic editor does. The scope arguments choose the kinds of item, the filter arguments \
                  narrow them (a wildcard pattern for the field name, for the reference designator, for the symbol library id, for the \
                  net, the type of the parent symbol, a list of selected items). Each argument of the Set To group that is given is \
                  applied to every visited item that has the property: text size in nanometres, text color, horizontal and \
                  vertical alignment, italic, bold, font, orientation of labels, visibility and name display of fields, line width, \
                  style and color, fill color, junction size and color. A color is #rrggbb, #rrggbbaa or default. The orientation list \
                  is the dialog's: its index becomes the spin style, so right gives the spin style Left, up Up, left Right, down Bottom. \
                  Wire labels and bus labels follow the items they connect to.",
    args: &[
        ArgDef::new("references", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("values", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("other_fields", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("wires", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("buses", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("global_labels", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("hier_labels", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("label_fields", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("sheet_titles", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("sheet_fields", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("sheet_pins", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("sheet_borders", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("schematic_graphics", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("filter_field_name", ArgKind::Text, "Among fields other than references, values and sheet names, edit only those whose name matches this * and ? pattern, in any case. Omitted or empty: no name filter."),
        ArgDef::new("filter_reference", ArgKind::Text, "Among symbols, edit only those whose reference matches this * and ? pattern, in any case; other item kinds are still edited. Omitted or empty: no filter."),
        ArgDef::new("filter_symbol", ArgKind::Text, "Among symbols, edit only those whose library id matches this * and ? pattern, e.g. \"Device:R*\"; other item kinds are still edited. Omitted or empty: no filter."),
        ArgDef::new("filter_net", ArgKind::Text, "Edit only wires, buses, labels, junctions and bus entries on a net whose name matches this * and ? pattern; every other kind is skipped. Omitted or empty: no filter."),
        ArgDef::new("filter_symbol_type", ArgKind::Text, "power edits only power symbols, non_power only the others; other item kinds are still edited. Omitted: both.").values(&["non_power", "power"]),
        ArgDef::new("selection", ArgKind::Ids, "Uuids that limit the edit to these items and sheet pins, and to the fields, borders and pins of these symbols, sheets and labels. Omitted: every item."),
        ArgDef::new("text_size", ArgKind::Integer, "Text height and width in nanometres, a multiple of 100, from 1 mil to 10 inches. Omitted: unchanged."),
        ArgDef::new("text_color", ArgKind::Text, "Text color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("h_align", ArgKind::Text, "Horizontal justification as seen on the sheet. Omitted: unchanged.").values(&["left", "center", "right"]),
        ArgDef::new("v_align", ArgKind::Text, "Vertical justification as seen on the sheet. Omitted: unchanged.").values(&["top", "center", "bottom"]),
        ArgDef::new("italic", ArgKind::Bool, "Italic text. Omitted: unchanged."),
        ArgDef::new("bold", ArgKind::Bool, "Bold text. Omitted: unchanged."),
        ArgDef::new("font", ArgKind::Text, "Font name. Omitted: unchanged."),
        ArgDef::new("orientation", ArgKind::Text, "Orientation of labels and sheet pins, with KiCad's inverted horizontal names: right makes the text extend left, left makes it extend right, up extends up, down extends down (label.add orientation is not inverted). Omitted: unchanged.").values(&["right", "up", "left", "down"]),
        ArgDef::new("visible", ArgKind::Bool, "true shows visited fields, false hides them. Omitted: unchanged."),
        ArgDef::new("show_field_names", ArgKind::Bool, "true shows field names before their texts, false hides the names. Omitted: unchanged."),
        ArgDef::new("line_width", ArgKind::Integer, "Line width in nanometres, a multiple of 100, of wires, buses, graphic lines, shapes, text box borders and sheet borders. Omitted: unchanged."),
        ArgDef::new("line_style", ArgKind::Text, "Line style; sheet borders take none. Omitted: unchanged.").values(&["solid", "dash", "dot", "dash_dot", "dash_dot_dot"]),
        ArgDef::new("line_color", ArgKind::Text, "Line color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("fill_color", ArgKind::Text, "Fill color of shapes and text boxes, and background of sheets, as #rrggbb, #rrggbbaa or default (removes the fill). Omitted: unchanged."),
        ArgDef::new("junction_size", ArgKind::Integer, "Junction diameter in nanometres, a multiple of 100. Omitted: unchanged."),
        ArgDef::new("junction_color", ArgKind::Text, "Junction color as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.editTextAndGraphics"],
    run: edit_text_and_graphics,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    Whole,
    Field(usize),
    Pin(usize),
    Border,
}

type Targets = Vec<((usize, Kiid), Part)>;

pub(super) fn parse_color(args: &Args, name: &str) -> Result<Option<Color>, CommandError> {
    let Some(text) = args.opt_text(name) else { return Ok(None) };
    let text = text.trim();
    if text.eq_ignore_ascii_case("default") || text.is_empty() {
        return Ok(Some(Color::UNSPECIFIED));
    }
    let digits = text.strip_prefix('#').unwrap_or(text);
    let bad = || CommandError::argument(name, format!("{text:?} is not #rrggbb, #rrggbbaa or default"));
    if !matches!(digits.len(), 6 | 8) || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).map(|value| f64::from(value) / 255.0).map_err(|_| bad());
    Ok(Some(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: if digits.len() == 8 { byte(6)? } else { 1.0 } }))
}

struct Settings {
    text_size: Option<i32>,
    text_color: Option<Color>,
    h_align: Option<HAlign>,
    v_align: Option<VAlign>,
    italic: Option<bool>,
    bold: Option<bool>,
    font: Option<String>,
    spin: Option<SpinStyle>,
    visible: Option<bool>,
    show_names: Option<bool>,
    line_width: Option<i32>,
    line_style: Option<LineStyle>,
    line_color: Option<Color>,
    fill_color: Option<Color>,
    junction_size: Option<i32>,
    junction_color: Option<Color>,
}

impl Settings {
    fn from_args(args: &Args) -> Result<Settings, CommandError> {
        let size = |name: &str| -> Result<Option<i32>, CommandError> { args.opt_int(name).map(|nm| to_iu(name, nm)).transpose() };
        if let Some(nm) = args.opt_int("text_size")
            && !(MIN_TEXT_SIZE..=MAX_TEXT_SIZE).contains(&nm)
        {
            return Err(CommandError::argument("text_size", "must be from 1 mil to 10 inches".to_string()));
        }
        let text_size = size("text_size")?;
        Ok(Settings {
            text_size,
            text_color: parse_color(args, "text_color")?,
            h_align: args.opt_text("h_align").map(h_align),
            v_align: args.opt_text("v_align").map(v_align),
            italic: args.opt_bool("italic"),
            bold: args.opt_bool("bold"),
            font: args.opt_text("font").map(str::to_owned),
            spin: args.opt_text("orientation").map(|name| match name {
                "right" => SpinStyle::Left,
                "up" => SpinStyle::Up,
                "left" => SpinStyle::Right,
                _ => SpinStyle::Bottom,
            }),
            visible: args.opt_bool("visible"),
            show_names: args.opt_bool("show_field_names"),
            line_width: size("line_width")?,
            line_style: args.opt_text("line_style").map(line_style),
            line_color: parse_color(args, "line_color")?,
            fill_color: parse_color(args, "fill_color")?,
            junction_size: size("junction_size")?,
            junction_color: parse_color(args, "junction_color")?,
        })
    }

    fn text(&self, text: &mut EdaText, mirrored: Option<(bool, bool)>) {
        if let Some(size) = self.text_size {
            text.set_text_size(crate::geom::V2::new(size, size), false);
        }
        set_if_given(&mut text.color, self.text_color);
        let (flip_x, flip_y) = mirrored.unwrap_or((false, false));
        set_if_given(&mut text.h_align, self.h_align.map(|align| if flip_x { align.flipped() } else { align }));
        set_if_given(&mut text.v_align, self.v_align.map(|align| if flip_y { align.flipped() } else { align }));
        set_if_given(&mut text.italic, self.italic);
        set_if_given(&mut text.bold, self.bold);
        if let Some(font) = &self.font {
            text.font.clear();
            text.resolve_font(font);
        }
    }

    fn stroke(&self, stroke: &mut Stroke) {
        set_if_given(&mut stroke.width, self.line_width);
        set_if_given(&mut stroke.style, self.line_style);
        set_if_given(&mut stroke.color, self.line_color);
    }

    fn fill(&self, fill: &mut crate::sch::common::Fill) {
        if let Some(color) = self.fill_color {
            fill.color = color;
            fill.kind = if color == Color::UNSPECIFIED { FillType::None } else { FillType::Color };
        }
    }
}

struct Filters {
    field_name: String,
    reference: String,
    symbol: String,
    net: String,
    power: Option<bool>,
    selection: Option<HashSet<Kiid>>,
}

impl Filters {
    fn field_name_passes(&self, name: &str) -> bool {
        self.field_name.is_empty() || wild_compare_string(&self.field_name, name, false)
    }

    fn selected(&self, owner: Kiid, item: Kiid) -> bool {
        self.selection.as_ref().is_none_or(|ids| ids.contains(&item) || ids.contains(&owner))
    }
}

fn collect(commit: &Commit, args: &Args, filters: &Filters) -> Targets {
    let design = commit.design();
    let schematic = design.schematic();
    let wires_or_buses = args.bool("wires") || args.bool("buses");
    let needs_graph = wires_or_buses || !filters.net.is_empty();
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let graph: Option<ConnectionGraph> = needs_graph.then(|| recalculate(design, &resolver));
    let mut seen: HashSet<(usize, Kiid, Part)> = HashSet::new();
    let mut targets: Targets = Vec::new();
    let mut add = |screen: usize, owner: Kiid, part: Part| {
        if seen.insert((screen, owner, part)) {
            targets.push(((screen, owner), part));
        }
    };
    for (sheet_index, sheet) in schematic.hierarchy.iter().enumerate() {
        let screen = &schematic.screens[sheet.screen].screen;
        for (index, item) in screen.items.iter().enumerate() {
            let graph_id = graph.as_ref().and_then(|graph| graph.table.first[sheet.screen][index]);
            let connection = |graph: &ConnectionGraph| graph_id.and_then(|id| graph.connection(id, sheet_index));
            if !filters.net.is_empty() {
                let name = graph.as_ref().and_then(|graph| connection(graph).map(|conn| graph.conns.name(conn, false)));
                if !matches!(item, SchItem::Line(_) | SchItem::Label(_) | SchItem::Junction(_) | SchItem::BusEntry(_)) || !name.is_some_and(|name| wild_compare_string(&filters.net, name, false)) {
                    continue;
                }
            }
            let owner = item.uuid();
            match item {
                SchItem::Symbol(symbol) => {
                    if !filters.reference.is_empty() && !wild_compare_string(&filters.reference, &crate::sch::annotate::symbol_ref(symbol, &sheet.path), false) {
                        continue;
                    }
                    if !filters.symbol.is_empty() && !wild_compare_string(&filters.symbol, &unescape_string(&symbol.lib_id.format()), false) {
                        continue;
                    }
                    if let Some(want_power) = filters.power {
                        let is_power = screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.power != crate::sch::lib_symbol::PowerKind::Normal);
                        if is_power != want_power {
                            continue;
                        }
                    }
                    for (at, field) in symbol.fields.iter().enumerate() {
                        let wanted = match field.id {
                            FieldId::Reference => args.bool("references"),
                            FieldId::Value => args.bool("values"),
                            _ => args.bool("other_fields") && filters.field_name_passes(&field.name),
                        };
                        if wanted && filters.selected(owner, owner) {
                            add(sheet.screen, owner, Part::Field(at));
                        }
                    }
                }
                SchItem::Sheet(sheet_item) => {
                    for (at, field) in sheet_item.fields.iter().enumerate() {
                        let wanted = if field.id == FieldId::SheetName { args.bool("sheet_titles") } else { args.bool("sheet_fields") && filters.field_name_passes(&field.name) };
                        if wanted && filters.selected(owner, owner) {
                            add(sheet.screen, owner, Part::Field(at));
                        }
                    }
                    if args.bool("sheet_borders") && filters.selected(owner, owner) {
                        add(sheet.screen, owner, Part::Border);
                    }
                    if args.bool("sheet_pins") {
                        for (at, pin) in sheet_item.pins.iter().enumerate() {
                            if filters.selected(owner, pin.uuid) {
                                add(sheet.screen, owner, Part::Pin(at));
                            }
                        }
                    }
                }
                SchItem::Line(line) => {
                    let wanted = match line.layer {
                        LineLayer::Notes => args.bool("schematic_graphics"),
                        LineLayer::Wire => args.bool("wires"),
                        LineLayer::Bus => args.bool("buses"),
                    };
                    if wanted && filters.selected(owner, owner) {
                        add(sheet.screen, owner, Part::Whole);
                    }
                }
                SchItem::Label(label) => {
                    let touching = |ty: fn(&ItemType) -> bool| {
                        graph_id.zip(graph.as_ref()).is_some_and(|(id, graph)| graph.connected_items(id, sheet_index).iter().any(|other| ty(&graph.table.items[*other].ty)))
                    };
                    let on_wire = touching(|ty| matches!(ty, ItemType::Wire | ItemType::Pin));
                    let on_bus = touching(|ty| matches!(ty, ItemType::Bus));
                    let wanted = (args.bool("wires") && on_wire)
                        || (args.bool("buses") && on_bus)
                        || (args.bool("global_labels") && label.kind == LabelKind::Global)
                        || (args.bool("hier_labels") && label.kind == LabelKind::Hierarchical);
                    if wanted && filters.selected(owner, owner) {
                        add(sheet.screen, owner, Part::Whole);
                    }
                    if args.bool("label_fields") {
                        for (at, field) in label.fields.iter().enumerate() {
                            if filters.field_name_passes(&field.name) && filters.selected(owner, owner) {
                                add(sheet.screen, owner, Part::Field(at));
                            }
                        }
                    }
                }
                SchItem::Junction(_) => {
                    let touching = graph_id.zip(graph.as_ref()).is_some_and(|(id, graph)| {
                        graph.connected_items(id, sheet_index).iter().any(|other| match graph.table.items[*other].ty {
                            ItemType::Bus => args.bool("buses"),
                            ItemType::Wire => args.bool("wires"),
                            _ => false,
                        })
                    });
                    if touching && filters.selected(owner, owner) {
                        add(sheet.screen, owner, Part::Whole);
                    }
                }
                SchItem::Text(_) | SchItem::TextBox(_) | SchItem::Shape(_) => {
                    if args.bool("schematic_graphics") && filters.selected(owner, owner) {
                        add(sheet.screen, owner, Part::Whole);
                    }
                }
                _ => {}
            }
        }
    }
    targets
}

fn process(item: &mut SchItem, part: Part, set: &Settings) {
    match (item, part) {
        (SchItem::Symbol(symbol), Part::Field(at)) => {
            let mirrored = (symbol.transform.x1 < 0, symbol.transform.y1 < 0);
            let field = &mut symbol.fields[at];
            set.text(&mut field.text, Some(mirrored));
            set_field(field, set);
        }
        (SchItem::Sheet(sheet), Part::Field(at)) => {
            let field = &mut sheet.fields[at];
            set.text(&mut field.text, None);
            set_field(field, set);
        }
        (SchItem::Label(label), Part::Field(at)) => {
            let field = &mut label.fields[at];
            set.text(&mut field.text, None);
            set_field(field, set);
        }
        (SchItem::Sheet(sheet), Part::Pin(at)) => {
            set.text(&mut sheet.pins[at].text, None);
            if let Some(spin) = set.spin {
                set_spin_style(&mut sheet.pins[at].text, spin, true);
            }
        }
        (SchItem::Sheet(sheet), Part::Border) => {
            set_if_given(&mut sheet.border_width, set.line_width);
            set_if_given(&mut sheet.border_color, set.line_color);
            set_if_given(&mut sheet.background_color, set.fill_color);
        }
        (SchItem::Line(line), Part::Whole) => set.stroke(&mut line.stroke),
        (SchItem::Label(label), Part::Whole) => {
            set.text(&mut label.text, None);
            if let Some(spin) = set.spin {
                let centers = label.centers_vertically();
                set_spin_style(&mut label.text, spin, centers);
            }
        }
        (SchItem::Text(text), Part::Whole) => set.text(&mut text.text, None),
        (SchItem::TextBox(text_box), Part::Whole) => {
            set.text(&mut text_box.text, None);
            set.stroke(&mut text_box.stroke);
            set.fill(&mut text_box.fill);
        }
        (SchItem::Shape(shape), Part::Whole) => {
            set.stroke(&mut shape.stroke);
            set.fill(&mut shape.fill);
        }
        (SchItem::Junction(junction), Part::Whole) => {
            set_if_given(&mut junction.diameter, set.junction_size);
            set_if_given(&mut junction.color, set.junction_color);
        }
        _ => {}
    }
}

fn set_field(field: &mut crate::sch::field::Field, set: &Settings) {
    set_if_given(&mut field.text.visible, set.visible);
    set_if_given(&mut field.show_name, set.show_names);
}

fn edit_text_and_graphics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let set = Settings::from_args(args)?;
    let filters = Filters {
        field_name: args.opt_text("filter_field_name").unwrap_or_default().to_owned(),
        reference: args.opt_text("filter_reference").unwrap_or_default().to_owned(),
        symbol: args.opt_text("filter_symbol").unwrap_or_default().to_owned(),
        net: args.opt_text("filter_net").unwrap_or_default().to_owned(),
        power: args.opt_text("filter_symbol_type").map(|kind| kind == "power"),
        selection: args.opt_ids("selection").map(|ids| ids.iter().copied().collect()),
    };
    let mut grouped: BTreeMap<(usize, Kiid), Vec<Part>> = BTreeMap::new();
    for (owner, part) in collect(commit, args, &filters) {
        grouped.entry(owner).or_default().push(part);
    }
    for ((screen, id), parts) in grouped {
        let doc = DocId::Screen(screen);
        let Some(mut item) = commit.design().sch_item(doc, id).cloned() else { continue };
        for part in parts {
            process(&mut item, part, &set);
        }
        commit.modify(doc, id, |slot| *slot = Item::Sch(item))?;
    }
    Ok(())
}
