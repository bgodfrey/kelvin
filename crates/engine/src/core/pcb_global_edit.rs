// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_global_edit_text_and_graphics.cpp (visitItem, processItem and TransferDataFromWindow of the board editor), with PCB_TEXT, PCB_SHAPE and PCB_DIMENSION_BASE::StyleFromSettings.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::libeval::units::wild_compare_string;
use crate::pcb::footprint::Footprint;
use crate::pcb::group::chosen_or_in_chosen;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::text::FieldId;
use crate::pcb::units::mm_to_iu;
use crate::kiid::Kiid;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_dimension::measurement_defaults;
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;
use super::pcb_draw::{line_thickness, target_board};
use super::pcb_property::layer_by_name;
use super::pcb_text::{is_back_layer, text_defaults};
use super::CommandError;

const SCOPE: &str = "Include this kind of item in the edit; false leaves it unchanged.";

pub(super) const EDIT_TEXT_AND_GRAPHICS: CommandDef = CommandDef {
    name: "board.edit_text_and_graphics",
    effects: &[],
    title: "Edit text and graphic properties",
    description: "Edits the text and graphic items of the board in one step, as KiCad's Edit Text and Graphic Properties dialog does. \
                  The scope arguments choose the kinds of item, the filter arguments narrow them (a layer, a wildcard pattern for the \
                  reference designator, a wildcard pattern for the library link, a list of selected items). With action specified, \
                  each argument that is set is applied to every visited item that has the property: layer, line width, text width, \
                  text height, thickness (or auto thickness), bold, italic, font, keep upright (footprint text) and visible (fields). \
                  With action defaults, each item takes the text size, thickness, italic, keep upright and line width that the \
                  board setup gives for its layer class. center_on_footprint moves the text of a footprint to the centre of the footprint. Table cells count as text; barcodes take the text height (or width) as their text size. Dimensions also take the units, \
                  precision, zero suppression and text position of the board setup. Example: {\"board_text\":true,\"references\":false,\"values\":false,\"other_fields\":false,\"footprint_graphics\":false,\"footprint_text\":false,\"footprint_dimensions\":false,\"board_graphics\":false,\"board_dimensions\":false,\"text_height\":1500000}.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "A library footprint as Nickname:Name: edit the text and graphics of that footprint document; board items and the footprint filters are then not used. Omit to edit the board."),
        ArgDef::new("references", ArgKind::Bool, "Include Reference properties and every footprint text that is exactly ${REFERENCE}. The other scopes default to true too; to edit only Reference entries, use item.set on their ids from board.footprint_field_table.").default("true"),
        ArgDef::new("values", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("other_fields", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("footprint_graphics", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("footprint_text", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("footprint_dimensions", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("board_graphics", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("board_text", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("board_dimensions", ArgKind::Bool, SCOPE).default("true"),
        ArgDef::new("filter_layer", ArgKind::Text, "Only items on this layer: a layer name of the board. Omit for every layer."),
        ArgDef::new("filter_reference", ArgKind::Text, "Only items of footprints whose reference matches this wildcard pattern such as \"R*\". Omit for every footprint; board items are not filtered."),
        ArgDef::new("filter_footprint", ArgKind::Text, "Only items of footprints whose library link matches this wildcard pattern such as \"Resistor_SMD:*\". Omit for every footprint; board items are not filtered."),
        ArgDef::new("selection", ArgKind::Ids, "Only these items, the items of these footprints and the items of these groups. Omit for no selection filter."),
        ArgDef::new("action", ArgKind::Text, "specified applies the values given here; defaults applies the board setup values of each item's layer class and ignores the value arguments.").values(&["specified", "defaults"]).default("\"specified\""),
        ArgDef::new("layer", ArgKind::Text, "Move the items to this layer: a layer name of the board. Omit to leave unchanged (action specified)."),
        ArgDef::new("line_width", ArgKind::Integer, "The line width of shapes and dimensions, in nanometres. Omit to leave unchanged (action specified)."),
        ArgDef::new("text_width", ArgKind::Integer, "The text width in nanometres, 1000 to 250000000. Omit to leave unchanged (action specified)."),
        ArgDef::new("text_height", ArgKind::Integer, "The text height in nanometres, 1000 to 250000000. Omit to leave unchanged (action specified)."),
        ArgDef::new("thickness", ArgKind::Integer, "The text thickness in nanometres; ignored when auto_thickness is true. Omit to leave unchanged (action specified)."),
        ArgDef::new("auto_thickness", ArgKind::Bool, "Derive the text thickness from the text size.").default("false"),
        ArgDef::new("bold", ArgKind::Bool, "Set or clear bold text. Omit to leave unchanged (action specified)."),
        ArgDef::new("italic", ArgKind::Bool, "Set or clear italic text. Omit to leave unchanged (action specified)."),
        ArgDef::new("keep_upright", ArgKind::Bool, "Keep footprint text upright or not. Omit to leave unchanged (action specified)."),
        ArgDef::new("visible", ArgKind::Bool, "Show or hide footprint fields. Omit to leave unchanged (action specified)."),
        ArgDef::new("font", ArgKind::Text, "The font name. Omit to leave unchanged (action specified)."),
        ArgDef::new("center_on_footprint", ArgKind::Bool, "With action specified, move the text of footprints to the centre of the footprint.").default("false"),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.editTextAndGraphics"],
    run: edit_text_and_graphics,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Field,
    Text,
    TextBox,
    Dimension,
    Shape,
    Barcode,
}

struct Visit {
    id: Kiid,
    kind: Kind,
    layer: PcbLayerId,
    footprint: Option<Kiid>,
}

fn drawing_kind(drawing: &Drawing) -> Option<Kind> {
    match drawing {
        Drawing::Text(_) => Some(Kind::Text),
        Drawing::TextBox(_) => Some(Kind::TextBox),
        Drawing::Dimension(_) => Some(Kind::Dimension),
        Drawing::Shape(_) => Some(Kind::Shape),
        Drawing::Barcode(_) => Some(Kind::Barcode),
        _ => None,
    }
}

fn drawing_text(drawing: &Drawing) -> &str {
    match drawing {
        Drawing::Text(text) => &text.base.text,
        Drawing::TextBox(textbox) => &textbox.text.text,
        _ => "",
    }
}

fn collect(board: &crate::pcb::board::Board, args: &Args) -> Vec<Visit> {
    let mut visits = Vec::new();
    let (references, values) = (args.bool("references"), args.bool("values"));
    for footprint in &board.footprints {
        let owner = Some(footprint.uuid);
        for field in &footprint.fields {
            let wanted = match field.id {
                FieldId::Reference => references,
                FieldId::Value => values,
                _ => args.bool("other_fields") || (references && field.text.base.text == "${REFERENCE}") || (values && field.text.base.text == "${VALUE}"),
            };
            if wanted {
                visits.push(Visit { id: field.text.uuid, kind: Kind::Field, layer: field.text.layer, footprint: owner });
            }
        }
        for drawing in &footprint.drawings {
            if let (Drawing::Table(table), true) = (drawing, args.bool("footprint_text")) {
                visits.extend(table.cells.iter().map(|cell| Visit { id: cell.textbox.uuid, kind: Kind::TextBox, layer: cell.textbox.layer, footprint: owner }));
            }
            let Some(kind) = drawing_kind(drawing) else { continue };
            let text = drawing_text(drawing);
            let wanted = match kind {
                Kind::Text | Kind::TextBox => args.bool("footprint_text") || (references && text == "${REFERENCE}") || (values && text == "${VALUE}"),
                Kind::Dimension => args.bool("footprint_dimensions"),
                _ => args.bool("footprint_graphics"),
            };
            if wanted {
                visits.push(Visit { id: drawing.uuid(), kind, layer: drawing.layer(), footprint: owner });
            }
        }
    }
    for drawing in &board.drawings {
        if let (Drawing::Table(table), true) = (drawing, args.bool("board_text")) {
            visits.extend(table.cells.iter().map(|cell| Visit { id: cell.textbox.uuid, kind: Kind::TextBox, layer: cell.textbox.layer, footprint: None }));
        }
        let Some(kind) = drawing_kind(drawing) else { continue };
        let wanted = match kind {
            Kind::Text | Kind::TextBox => args.bool("board_text"),
            Kind::Dimension => args.bool("board_dimensions"),
            _ => args.bool("board_graphics"),
        };
        if wanted {
            visits.push(Visit { id: drawing.uuid(), kind, layer: drawing.layer(), footprint: None });
        }
    }
    visits
}

fn selected(board: &crate::pcb::board::Board, chosen: &HashSet<Kiid>, visit: &Visit) -> bool {
    let groups = board.groups.iter().chain(board.footprints.iter().flat_map(|footprint| footprint.groups.iter()));
    chosen.contains(&visit.id) || chosen_or_in_chosen(groups, chosen, visit.footprint.unwrap_or(visit.id))
}

fn footprint_of<'a>(board: &'a crate::pcb::board::Board, visit: &Visit) -> Option<&'a Footprint> {
    visit.footprint.and_then(|id| board.footprints.iter().find(|footprint| footprint.uuid == id)).map(|footprint| &**footprint)
}

fn skipped(error: &CommandError) -> bool {
    matches!(error, CommandError::UnknownProperty(_) | CommandError::PropertyNotAvailable(_) | CommandError::ReadOnlyProperty(_))
        || matches!(error, CommandError::Argument { name, .. } if name == "name")
}

fn set(commit: &mut Commit, id: Kiid, property: &str, value: Value) -> Result<(), CommandError> {
    match set_item_property(commit, id, None, property, &value) {
        Err(error) if skipped(&error) => Ok(()),
        other => other,
    }
}

fn text_size_valid(args: &Args, name: &str) -> Result<(), CommandError> {
    let Some(size) = args.opt_int(name) else { return Ok(()) };
    let (min, max) = (i64::from(mm_to_iu(0.001)), i64::from(mm_to_iu(250.0)));
    if size < min || size > max {
        return Err(CommandError::argument(name, format!("{size} is outside the range {min} to {max} nanometres")));
    }
    Ok(())
}

struct Plan {
    visits: Vec<Visit>,
    back: Vec<bool>,
    centres: std::collections::HashMap<Kiid, crate::geom::V2>,
}

fn edit_text_and_graphics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    text_size_valid(args, "text_width")?;
    text_size_valid(args, "text_height")?;
    let board = target_board(commit.design(), args)?;
    let plan = plan(&board, args)?;
    apply(commit, args, plan)
}

fn plan(board: &crate::pcb::board::Board, args: &Args) -> Result<Plan, CommandError> {
    let layer_of = |name: &str, argument: &str| {
        layer_by_name(board, name).filter(|&layer| board.enabled_layers.contains(layer)).ok_or_else(|| CommandError::argument(argument, format!("{name:?} is not an enabled layer of the board")))
    };
    let filter_layer = args.opt_text("filter_layer").map(|name| layer_of(name, "filter_layer")).transpose()?;
    if let Some(name) = args.opt_text("layer") {
        layer_of(name, "layer")?;
    }
    let chosen: Option<HashSet<Kiid>> = args.opt_ids("selection").map(|ids| ids.iter().copied().collect());
    let reference = args.opt_text("filter_reference").filter(|pattern| !pattern.is_empty());
    let library = args.opt_text("filter_footprint").filter(|pattern| !pattern.is_empty());
    let visits: Vec<Visit> = collect(board, args)
        .into_iter()
        .filter(|visit| chosen.as_ref().is_none_or(|chosen| selected(board, chosen, visit)))
        .filter(|visit| filter_layer.is_none_or(|layer| visit.layer == layer))
        .filter(|visit| {
            let Some(footprint) = footprint_of(board, visit) else { return true };
            reference.is_none_or(|pattern| wild_compare_string(pattern, footprint.reference(), false)) && library.is_none_or(|pattern| wild_compare_string(pattern, &footprint.fpid.format(), false))
        })
        .collect();
    let centres = if args.text("action") == "specified" && args.bool("center_on_footprint") {
        board.footprints.iter().filter_map(|footprint| footprint_bbox(board, footprint, false).map(|bbox| (footprint.uuid, bbox.center()))).collect()
    } else {
        std::collections::HashMap::new()
    };
    let back = visits.iter().map(|visit| is_back_layer(board, visit.layer)).collect();
    Ok(Plan { visits, back, centres })
}

fn apply(commit: &mut Commit, args: &Args, plan: Plan) -> Result<(), CommandError> {
    let Plan { visits, back, centres } = plan;
    let specified = args.text("action") == "specified";
    for (visit, back) in visits.iter().zip(back) {
        let text = matches!(visit.kind, Kind::Field | Kind::Text | Kind::TextBox | Kind::Dimension);
        let in_footprint = visit.footprint.is_some();
        if specified {
            if let Some(name) = args.opt_text("layer") {
                set(commit, visit.id, "Layer", json!(name))?;
            }
            if text {
                for (argument, property) in [("text_width", "Width"), ("text_height", "Height")] {
                    if let Some(size) = args.opt_int(argument) {
                        set(commit, visit.id, property, json!(size))?;
                    }
                }
                if args.bool("auto_thickness") {
                    set(commit, visit.id, "Auto Thickness", json!(true))?;
                } else if let Some(thickness) = args.opt_int("thickness") {
                    set(commit, visit.id, "Thickness", json!(thickness))?;
                }
                for (argument, property) in [("bold", "Bold"), ("italic", "Italic")] {
                    if let Some(on) = args.opt_bool(argument) {
                        set(commit, visit.id, property, json!(on))?;
                    }
                }
                if let Some(font) = args.opt_text("font") {
                    set(commit, visit.id, "Font", json!(font))?;
                }
                if let (true, Some(on)) = (in_footprint, args.opt_bool("keep_upright")) {
                    set(commit, visit.id, "Keep Upright", json!(on))?;
                }
                if let Some(centre) = visit.footprint.and_then(|id| centres.get(&id)) {
                    set(commit, visit.id, "Position X", json!(centre.x))?;
                    set(commit, visit.id, "Position Y", json!(centre.y))?;
                }
            }
            if let (Kind::Barcode, Some(size)) = (visit.kind, args.opt_int("text_height").or(args.opt_int("text_width"))) {
                set(commit, visit.id, "Text Size", json!(size))?;
            }
            if let (Kind::Field, Some(on)) = (visit.kind, args.opt_bool("visible")) {
                set(commit, visit.id, "Visible", json!(on))?;
            }
        } else {
            let defaults = text_defaults(commit.project(), visit.layer);
            if text {
                set(commit, visit.id, "Width", json!(defaults.size.x))?;
                set(commit, visit.id, "Height", json!(defaults.size.y))?;
                set(commit, visit.id, "Thickness", json!(defaults.thickness))?;
                set(commit, visit.id, "Italic", json!(defaults.italic))?;
                if in_footprint {
                    set(commit, visit.id, "Keep Upright", json!(defaults.upright))?;
                }
                set(commit, visit.id, "Mirrored", json!(back))?;
            }
            if visit.kind == Kind::Dimension {
                let measurement = measurement_defaults(commit.project());
                set(commit, visit.id, "Units", json!(measurement.units_mode))?;
                set(commit, visit.id, "Units Format", json!(measurement.units_format))?;
                set(commit, visit.id, "Precision", json!(measurement.precision))?;
                set(commit, visit.id, "Suppress Trailing Zeroes", json!(measurement.suppress_zeroes))?;
                set(commit, visit.id, "Text Position", json!(measurement.text_position))?;
                set(commit, visit.id, "Keep Aligned with Dimension", json!(measurement.keep_text_aligned))?;
            }
            if visit.kind == Kind::Barcode {
                set(commit, visit.id, "Text Size", json!(defaults.size.y))?;
            }
        }
        let width = if specified { args.opt_int("line_width") } else { Some(i64::from(line_thickness(commit.project(), visit.layer))) };
        if let Some(width) = width {
            match visit.kind {
                Kind::Shape | Kind::TextBox => set(commit, visit.id, "Line Width", json!(width))?,
                Kind::Dimension => set(commit, visit.id, "Line Thickness", json!(width))?,
                _ => {}
            }
        }
    }
    Ok(())
}
