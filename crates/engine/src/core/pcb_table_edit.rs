// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_table_properties.cpp (TransferDataFromWindow).

use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::shape::{LineStyle, Stroke};
use crate::pcb::table::Table;
use crate::pcb::text_cross_refs::convert_cross_references_to_kiids;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::footprint_edit::{child_document, modify_footprint};
use super::pcb_draw::{board_holding, line_thickness};
use super::pcb_item::BoardItem;
use super::pcb_property::layer_by_name;
use super::pcb_text::is_back_layer;
use super::CommandError;

const STYLES: [&str; 5] = ["solid", "dash", "dot", "dash_dot", "dash_dot_dot"];

pub(super) const EDIT_TABLE: CommandDef = CommandDef {
    name: "board.edit_table",
    effects: &[],
    title: "Edit Table",
    description: "Sets the cell texts and the table properties as KiCad's Table Properties dialog does when it closes with \
                  OK. `cells` holds one text for each cell, row by row, in the order that the dialog shows: on a back \
                  layer the columns run in the opposite order. A cell that another cell covers keeps no text. A \
                  cross-reference such as ${R1:VALUE} is stored with the footprint's id. The layer of the table and of \
                  each cell is set to `layer`. The border width is -1 (none) when neither the external border nor the \
                  header border is on; the separator width is -1 when neither row lines nor column lines are on; a style \
                  that is not set becomes solid. An argument that is not given keeps the value of the table.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The id of the table.").required(),
        ArgDef::new("layer", ArgKind::Text, "The layer for the table and its cells: an enabled layer name of the board. Omit to keep the present layer."),
        ArgDef::new("locked", ArgKind::Bool, "Lock or unlock the table. Omit to keep the present value."),
        ArgDef::new("external_border", ArgKind::Bool, "Draw the border around the table. Omit to keep the present value."),
        ArgDef::new("header_border", ArgKind::Bool, "Draw the line under the first row. Omit to keep the present value."),
        ArgDef::new("border_width", ArgKind::Integer, "The width of the border lines in nanometres; used while either border is on. Omit to keep the present value."),
        ArgDef::new("border_style", ArgKind::Text, "The line style of the border. Omit to keep the present value.").values(&STYLES),
        ArgDef::new("row_lines", ArgKind::Bool, "Draw the lines between rows. Omit to keep the present value."),
        ArgDef::new("column_lines", ArgKind::Bool, "Draw the lines between columns. Omit to keep the present value."),
        ArgDef::new("separators_width", ArgKind::Integer, "The width of the lines between cells in nanometres; used while row or column lines are on. Omit to keep the present value."),
        ArgDef::new("separators_style", ArgKind::Text, "The line style of the lines between cells. Omit to keep the present value.").values(&STYLES),
        ArgDef::new("cells", ArgKind::Texts, "The text of every cell, rows times columns entries, row by row, such as [\"Ref\",\"Value\",\"R1\",\"10k\"]. Omit to keep all texts."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.properties", "pcbnew.TableEditor.editTable"],
    run: edit_table,
};

fn stroke_of(on: bool, width: Option<i64>, style: Option<&str>, current: &Stroke, default_width: i32) -> Result<Stroke, CommandError> {
    let mut stroke = current.clone();
    stroke.width = if on {
        let wanted = width.unwrap_or(if current.width < 0 { i64::from(default_width) } else { i64::from(current.width) });
        i32::try_from(wanted.max(0)).map_err(|_| CommandError::argument("border_width", format!("{wanted} is not a line width")))?
    } else {
        -1
    };
    stroke.style = style.and_then(LineStyle::from_token).unwrap_or(current.style).or_solid();
    Ok(stroke)
}

fn table_in(drawings: &[Drawing], id: Kiid) -> Option<&Table> {
    drawings.iter().find_map(|drawing| match drawing {
        Drawing::Table(table) if table.uuid == id => Some(&**table),
        _ => None,
    })
}

fn table_of(design: &Design, id: Kiid) -> Result<(Option<DocId>, &Table), CommandError> {
    if let Some(table) = design.board.as_ref().and_then(|_| table_in(&design.pcb().drawings, id)) {
        return Ok((None, table));
    }
    let not_found = || CommandError::argument("id", format!("{id} is not a table of the board or of an open footprint"));
    let doc = child_document(design, id).map_err(|_| not_found())?;
    table_in(&design.footprint(doc).drawings, id).map(|table| (Some(doc), table)).ok_or_else(not_found)
}

fn edit_table(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let design = commit.design();
    let (holder_doc, current) = table_of(design, id)?;
    let current = current.clone();
    let board = &*board_holding(design, holder_doc);
    let layer = match args.opt_text("layer") {
        Some(name) => layer_by_name(board, name).filter(|&layer| board.enabled_layers.contains(layer)).ok_or_else(|| CommandError::argument("layer", format!("{name:?} is not an enabled layer of the board")))?,
        None => current.layer,
    };
    let columns = usize::try_from(current.col_count).unwrap_or(0);
    let rows = current.row_count();
    let texts = match args.opt_texts("cells") {
        Some(cells) if cells.len() != rows * columns => {
            return Err(CommandError::argument("cells", format!("the table has {rows} rows and {columns} columns, so {} texts are needed, not {}", rows * columns, cells.len())));
        }
        Some(cells) => {
            let back = is_back_layer(board, current.layer);
            let mut texts = vec![String::new(); cells.len()];
            for row in 0..rows {
                for column in 0..columns {
                    let target = row * columns + if back { columns - 1 - column } else { column };
                    let cell = &current.cells[target];
                    texts[target] = if cell.col_span == 0 || cell.row_span == 0 { String::new() } else { convert_cross_references_to_kiids(board, &cells[row * columns + column].replace('\r', "")) };
                }
            }
            Some(texts)
        }
        None => None,
    };
    let external = args.opt_bool("external_border").unwrap_or(current.stroke_external);
    let header = args.opt_bool("header_border").unwrap_or(current.stroke_header_separator);
    let row_lines = args.opt_bool("row_lines").unwrap_or(current.stroke_rows);
    let column_lines = args.opt_bool("column_lines").unwrap_or(current.stroke_columns);
    let default_width = line_thickness(commit.project(), layer);
    let border = stroke_of(external || header, args.opt_int("border_width"), args.opt_text("border_style"), &current.border_stroke, default_width)?;
    let separators = stroke_of(row_lines || column_lines, args.opt_int("separators_width"), args.opt_text("separators_style"), &current.separators_stroke, default_width)?;
    let locked = args.opt_bool("locked").unwrap_or(current.locked);
    let apply = move |table: &mut Table| {
        for (at, cell) in table.cells.iter_mut().enumerate() {
            if let Some(texts) = &texts {
                cell.textbox.text.text.clone_from(&texts[at]);
                cell.textbox.text.render_cache = None;
            }
            cell.textbox.layer = layer;
        }
        table.layer = layer;
        table.locked = locked;
        table.stroke_external = external;
        table.stroke_header_separator = header;
        table.border_stroke = border;
        table.stroke_rows = row_lines;
        table.stroke_columns = column_lines;
        table.separators_stroke = separators;
    };
    match holder_doc {
        None => commit.modify(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Drawing(Drawing::Table(table))) = item {
                apply(table);
            }
        }),
        Some(doc) => modify_footprint(commit, doc, |footprint| {
            for drawing in &mut footprint.drawings {
                if let Drawing::Table(table) = drawing
                    && table.uuid == id
                {
                    apply(table);
                }
            }
            Ok(())
        }),
    }
}
