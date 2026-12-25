// Port of KiCad 10.0.8 eeschema/dialogs/dialog_table_properties.cpp (TransferDataFromWindow).

use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::items::Table;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Item;
use super::sch_global_edit::parse_color;
use super::sch_properties::convert_refs_to_kiids;
use super::sch_table_cells::selected_table;
use super::CommandError;

const STYLES: [&str; 5] = ["solid", "dash", "dot", "dash_dot", "dash_dot_dot"];

pub(super) const EDIT_TABLE: CommandDef = CommandDef {
    name: "table.edit",
    effects: &[],
    title: "Edit Table",
    description: "Sets the cell texts and the table properties as KiCad's Table Properties dialog does when it closes with \
                  OK. `cells` holds one text for each cell, row by row. A cell that another cell covers keeps no text. A \
                  cross-reference such as ${R1:VALUE} is stored with the symbol's id. The border width is -1 (none) when \
                  neither the external border nor the header border is on; the separator width is -1 when neither row \
                  lines nor column lines are on; a style that is not set becomes solid. An argument that is not given \
                  keeps the value of the table.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selected table cells; they must belong to one table.").required(),
        ArgDef::new("external_border", ArgKind::Bool, "Draw the border around the table. Omitted: unchanged."),
        ArgDef::new("header_border", ArgKind::Bool, "Draw the line under the first row. Omitted: unchanged."),
        ArgDef::new("border_width", ArgKind::Integer, "Border line width in schematic units (100 nm). A negative value becomes 0. Ignored when external_border and header_border are both off. Omitted: the current width, or the project's default line width for a table that had no border."),
        ArgDef::new("border_style", ArgKind::Text, "Line style of the border. Omitted: unchanged, except that a default style becomes solid.").values(&STYLES),
        ArgDef::new("border_color", ArgKind::Text, "Color of the border lines as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("row_lines", ArgKind::Bool, "Draw the lines between rows. Omitted: unchanged."),
        ArgDef::new("column_lines", ArgKind::Bool, "Draw the lines between columns. Omitted: unchanged."),
        ArgDef::new("separators_width", ArgKind::Integer, "Width of the lines between cells in schematic units (100 nm). A negative value becomes 0. Ignored when row_lines and column_lines are both off. Omitted: the current width, or the project's default line width for a table that had no such lines."),
        ArgDef::new("separators_style", ArgKind::Text, "Line style of the lines between cells. Omitted: unchanged, except that a default style becomes solid.").values(&STYLES),
        ArgDef::new("separators_color", ArgKind::Text, "Color of the lines between cells as #rrggbb, #rrggbbaa or default. Omitted: unchanged."),
        ArgDef::new("cells", ArgKind::Texts, "One text for each cell, row by row (rows x columns entries), e.g. [\"Ref\",\"Value\",\"R1\",\"10k\"] for a 2 x 2 table; covered cells are stored empty. Omitted: cell texts unchanged."),
    ],
    kicad_actions: &["pcbnew.TableEditor.editTable"],
    run: edit_table,
};

fn stroke_of(on: bool, width: Option<i64>, style: Option<&str>, color: Option<Color>, current: &Stroke, default_width: i32) -> Result<Stroke, CommandError> {
    let mut stroke = *current;
    stroke.width = if on {
        let wanted = width.unwrap_or(if current.width < 0 { i64::from(default_width) } else { i64::from(current.width) });
        i32::try_from(wanted.max(0)).map_err(|_| CommandError::argument("border_width", format!("{wanted} is not a line width")))?
    } else {
        -1
    };
    stroke.style = style.and_then(LineStyle::from_token).unwrap_or(current.style).or_solid();
    set_if_given(&mut stroke.color, color);
    Ok(stroke)
}

fn edit_table(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, current, _) = selected_table(commit, args)?;
    let columns = usize::try_from(current.column_count).unwrap_or(0);
    let rows = usize::try_from(current.row_count()).unwrap_or(0);
    let texts = match args.opt_texts("cells") {
        Some(cells) if cells.len() != rows * columns => {
            return Err(CommandError::argument("cells", format!("the table has {rows} rows and {columns} columns, so {} texts are needed, not {}", rows * columns, cells.len())));
        }
        Some(cells) => Some(
            current
                .cells
                .iter()
                .zip(cells)
                .map(|(cell, text)| if cell.span.is_some_and(|(column_span, row_span)| column_span == 0 || row_span == 0) { String::new() } else { convert_refs_to_kiids(commit.design(), &text.replace('\r', "")) })
                .collect::<Vec<_>>(),
        ),
        None => None,
    };
    let external = args.opt_bool("external_border").unwrap_or(current.stroke_external);
    let header = args.opt_bool("header_border").unwrap_or(current.stroke_header_separator);
    let row_lines = args.opt_bool("row_lines").unwrap_or(current.stroke_rows);
    let column_lines = args.opt_bool("column_lines").unwrap_or(current.stroke_columns);
    let default_width = commit.design().drawing.default_line_width;
    let border = stroke_of(external || header, args.opt_int("border_width"), args.opt_text("border_style"), parse_color(args, "border_color")?, &current.border_stroke, default_width)?;
    let separators = stroke_of(row_lines || column_lines, args.opt_int("separators_width"), args.opt_text("separators_style"), parse_color(args, "separators_color")?, &current.separators_stroke, default_width)?;
    commit.modify(doc, current.uuid, |item| {
        let Item::Sch(SchItem::Table(table)) = item else { return };
        apply(table, texts.as_deref(), (external, header, row_lines, column_lines), (border, separators));
    })
}

fn apply(table: &mut Table, texts: Option<&[String]>, lines: (bool, bool, bool, bool), strokes: (Stroke, Stroke)) {
    if let Some(texts) = texts {
        for (cell, text) in table.cells.iter_mut().zip(texts) {
            cell.text.text.clone_from(text);
        }
    }
    (table.stroke_external, table.stroke_header_separator, table.stroke_rows, table.stroke_columns) = lines;
    (table.border_stroke, table.separators_stroke) = strokes;
}
