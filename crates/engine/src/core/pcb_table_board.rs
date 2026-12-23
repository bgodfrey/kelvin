// Port of KiCad 10.0.8 pcbnew/board_tables/board_characteristics_table.cpp (Build_Board_Characteristics_Table),
// pcbnew/board_tables/board_stackup_table.cpp (Build_Board_Stackup_Table), pcbnew/pcb_table.cpp (Autosize) and
// pcbnew/tools/pcb_control.cpp (PlaceCharacteristics and PlaceStackup, with the table's top left corner at the point).

use crate::kicad11::{Output, refusal};
use crate::geom::V2;
use crate::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE};
use crate::pcb::board::Board;
use crate::pcb::board_stackup::synchronize_with_board;
use crate::pcb::export::board_statistics_report::{BoardStatisticsOptions, compute_board_statistics};
use crate::pcb::item::Drawing;
use crate::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::PadProp;
use crate::pcb::plot::brditems_textbox::textbox_text_to_poly_set;
use crate::pcb::setup::StackupItemType;
use crate::pcb::table::{Table, TableCell};
use crate::pcb::text::HAlign;
use crate::pcb::textbox::TextBox;
use crate::pcb::units::mm_to_iu;
use crate::project::Project;
use crate::properties::units::{message_text_from_value, string_from_value};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_draw::{drawing_layer_of, line_thickness, point};
use super::pcb_item::BoardItem;
use super::pcb_table_create::empty_table;
use super::pcb_text::is_back_layer;
use super::CommandError;

const UNITY_SCALE: IuScale = IuScale::new(1.0);
const NOT_SPECIFIED: &str = "<Not specified>";

const LAYER_DOC: &str = "The layer of the table: a layer name of the board, such as Cmts.User.";
const AT_DOC: &str = "The top left corner of the table, [x, y] in nanometres.";
const UNITS_DOC: &str = "The units of the lengths in the table: mm, inch or mils.";

pub(super) const ADD_BOARD_CHARACTERISTICS: CommandDef = CommandDef {
    name: "board.add_board_characteristics",
    effects: &[],
    title: "Place board characteristics",
    description: "Places a table of the board characteristics, as KiCad's Add Board Characteristics does: the copper \
                  layer count, the board thickness and overall dimensions, the smallest track, spacing and hole, the \
                  copper finish, impedance control, castellated and press-fit pads, edge plating and edge card \
                  connectors, in four columns without lines, sized to its text, with its top left corner at the point.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("at", ArgKind::Point, AT_DOC).required(),
        ArgDef::new("units", ArgKind::Text, UNITS_DOC).default("\"mm\"").values(&["mm", "inch", "mils"]),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.placeCharacteristics"],
    run: add_board_characteristics,
};

pub(super) const ADD_STACKUP_TABLE: CommandDef = CommandDef {
    name: "board.add_stackup_table",
    effects: &[],
    title: "Place a board stackup table",
    description: "Places a table of the board stackup, as KiCad's Add Stackup Table does: a row of headers and one row \
                  for each layer and sublayer of the stackup with its name, type, material, thickness, color, epsilon \
                  R and loss tangent, with lines, sized to its text, with its top left corner at the point.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, LAYER_DOC).required(),
        ArgDef::new("at", ArgKind::Point, AT_DOC).required(),
        ArgDef::new("units", ArgKind::Text, UNITS_DOC).default("\"mm\"").values(&["mm", "inch", "mils"]),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.placeStackup"],
    run: add_stackup_table,
};

struct Builder<'a> {
    table: Table,
    layer: PcbLayerId,
    mirrored: bool,
    units: EdaUnits,
    board: &'a Board,
}

impl Builder<'_> {
    fn cell(&mut self, text: &str, size_mm: f64, thickness_mm: f64, h_align: HAlign) -> usize {
        let mut textbox = TextBox::default();
        textbox.layer = self.layer;
        textbox.text.mirrored = self.mirrored;
        textbox.text.size = V2::new(mm_to_iu(size_mm), mm_to_iu(size_mm));
        textbox.text.stroke_width = mm_to_iu(thickness_mm);
        textbox.text.h_align = h_align;
        textbox.text.text = text.to_string();
        self.table.cells.push(TableCell { textbox, col_span: 1, row_span: 1 });
        self.table.cells.len() - 1
    }

    fn data(&mut self, label: &str, value: &str) {
        self.cell(label, 1.5, 0.2, HAlign::Left);
        self.cell(value, 1.5, 0.2, HAlign::Left);
    }

    fn distance(&self, value: i64) -> String {
        message_text_from_value(&PCB_IU_SCALE, self.units, value as f64, true, EdaDataType::Distance)
    }

    fn autosize(&mut self) {
        let columns = self.table.col_count as usize;
        let max_error = self.board.design.max_error;
        let extents: Vec<(i64, i64)> = self
            .table
            .cells
            .iter()
            .map(|cell| {
                let bbox = textbox_text_to_poly_set(self.board, &cell.textbox, &cell.textbox.text.text, max_error).bbox(0);
                (bbox.width(), bbox.height())
            })
            .collect();
        let margins: Vec<i32> = self.table.cells.iter().map(|cell| cell.textbox.margin_left + cell.textbox.margin_right).collect();
        for column in 0..columns {
            let mut width = 0;
            for row in 0..self.table.row_count() {
                let index = row * columns + column;
                width = width.max((extents[index].0 as f64 + f64::from(margins[index]) * 1.5) as i32);
            }
            self.table.set_col_width(column, width);
        }
        for row in 0..self.table.row_count() {
            let mut height = 0;
            for column in 0..columns {
                let index = row * columns + column;
                height = height.max(extents[index].1 as i32 + margins[index]);
            }
            self.table.set_row_height(row, height);
        }
        self.table.normalize();
    }

    fn place(mut self, at: V2) -> Table {
        let shift = at - self.table.cells[0].textbox.shape.start;
        for cell in &mut self.table.cells {
            cell.textbox.shape.start = cell.textbox.shape.start + shift;
            cell.textbox.shape.end = cell.textbox.shape.end + shift;
            cell.textbox.text.render_cache = None;
        }
        self.table
    }
}

fn units_of(args: &Args) -> EdaUnits {
    match args.text("units") {
        "inch" => EdaUnits::Inch,
        "mils" => EdaUnits::Mils,
        _ => EdaUnits::Mm,
    }
}

fn builder<'a>(design: &'a Design, project: Option<&Project>, args: &Args, col_count: i32) -> Result<Builder<'a>, CommandError> {
    let layer = drawing_layer_of(design, args)?;
    let table = empty_table(col_count, line_thickness(project, layer), layer);
    Ok(Builder { table, layer, mirrored: is_back_layer(design.pcb(), layer), units: units_of(args), board: design.pcb() })
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

fn unitless(value: f64) -> String {
    string_from_value(&UNITY_SCALE, EdaUnits::Unscaled, value, false, EdaDataType::Unitless)
}

pub(super) fn build_board_characteristics(design: &Design, project: Option<&Project>, args: &Args) -> Result<Table, CommandError> {
    let mut b = builder(design, project, args, 4)?;
    let board = b.board;
    let mut stackup = synchronize_with_board(board);
    stackup.finish_type.clone_from(&board.design.stackup.finish_type);
    let default_clearance = project
        .and_then(|project| project.file.net_settings().classes.into_iter().find(|class| class.name == "Default"))
        .and_then(|class| class.clearance)
        .unwrap_or(0.2);
    if let Some(message) = refusal(&board.unread(), Output::Statistics) {
        return Err(CommandError::Refused(message));
    }
    let stats = compute_board_statistics(board, &BoardStatisticsOptions::default(), mm_to_iu(default_clearance));
    let first = b.cell("BOARD CHARACTERISTICS", 2.0, 0.4, HAlign::Left);
    b.table.cells[first].col_span = 4;
    for _ in 1..4 {
        let index = b.cell("", 2.0, 0.4, HAlign::Left);
        b.table.cells[index].col_span = 0;
    }
    b.data("Copper layer count: ", &unitless(f64::from(board.copper_layer_count)));
    let thickness = b.distance(i64::from(stats.board_thickness));
    b.data("Board thickness: ", &thickness);
    let size = crate::pcb::board_outline::board_polygon_outlines(board, false).1.bbox(0);
    let dimensions = format!("{} x {}", b.distance(size.width()), b.distance(size.height()));
    b.data("Board overall dimensions: ", &dimensions);
    b.data("", "");
    let tracks = format!("{} / {}", b.distance(i64::from(stats.min_track_width)), b.distance(i64::from(stats.min_clearance_track_to_track)));
    b.data("Min track/spacing: ", &tracks);
    let hole = b.distance(i64::from(stats.min_drill_size));
    b.data("Min hole diameter: ", &hole);
    b.data("Copper finish: ", &stackup.finish_type);
    b.data("Impedance control: ", yes_no(stackup.has_dielectric_constrains));
    let pads = || board.footprints.iter().flat_map(|footprint| &footprint.pads);
    b.data("Castellated pads: ", yes_no(pads().any(|pad| pad.property == PadProp::Castellated)));
    b.data("Press-fit pads: ", yes_no(pads().any(|pad| pad.property == PadProp::Pressfit)));
    b.data("Plated board edge: ", yes_no(stackup.edge_plating));
    let connectors = match stackup.edge_connector_constraints {
        0 => "No",
        1 => "Yes",
        _ => "Yes, Bevelled",
    };
    b.data("Edge card connectors: ", connectors);
    for _ in 0..b.table.cells.len() % 4 {
        b.cell("", 1.5, 0.2, HAlign::Left);
    }
    b.table.stroke_external = false;
    b.table.stroke_header_separator = false;
    b.table.stroke_columns = false;
    b.table.stroke_rows = false;
    b.autosize();
    Ok(b.place(point(args, "at")?))
}

fn initial_caps(text: &str) -> String {
    let mut out = String::new();
    for (i, word) in text.split(' ').enumerate() {
        if i == 0 {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(&chars.as_str().to_lowercase());
            }
        } else {
            out.push(' ');
            out.push_str(&word.to_lowercase());
        }
    }
    out
}

pub(super) fn build_stackup_table(design: &Design, project: Option<&Project>, args: &Args) -> Result<Table, CommandError> {
    let mut b = builder(design, project, args, 7)?;
    let board = b.board;
    let stackup = synchronize_with_board(board);
    for header in ["Layer Name", "Type", "Material", "Thickness", "Color", "Epsilon R", "Loss Tangent"] {
        b.cell(header, 1.5, 0.3, HAlign::Left);
    }
    for item in &stackup.items {
        for (sublayer, prms) in item.sublayers.iter().enumerate() {
            let mut name = if item.layer == UNDEFINED_LAYER { String::new() } else { board.layer_name(item.layer) };
            if item.item_type == StackupItemType::Dielectric {
                name = if item.sublayers.len() < 2 {
                    format!("Dielectric {}", item.dielectric_layer_id)
                } else {
                    format!("Dielectric {} ({}/{})", item.dielectric_layer_id, sublayer + 1, item.sublayers.len())
                };
            }
            let thickness = if item.is_thickness_editable() { b.distance(i64::from(prms.thickness)) } else { NOT_SPECIFIED.to_string() };
            b.cell(&name, 1.5, 0.2, HAlign::Left);
            b.cell(&initial_caps(&item.type_name), 1.5, 0.2, HAlign::Left);
            b.cell(&prms.material, 1.5, 0.2, HAlign::Left);
            b.cell(&thickness, 1.5, 0.2, HAlign::Right);
            b.cell(&prms.color, 1.5, 0.2, HAlign::Left);
            b.cell(&unitless(prms.epsilon_r), 1.5, 0.2, HAlign::Right);
            b.cell(&unitless(prms.loss_tangent), 1.5, 0.2, HAlign::Right);
        }
    }
    b.autosize();
    Ok(b.place(point(args, "at")?))
}

pub fn board_table_preview(design: &Design, project: Option<&Project>, command: &str, json: &serde_json::Value) -> Result<Table, CommandError> {
    match command {
        "board.add_board_characteristics" => build_board_characteristics(design, project, &Args::parse(ADD_BOARD_CHARACTERISTICS.args, json)?),
        "board.add_stackup_table" => build_stackup_table(design, project, &Args::parse(ADD_STACKUP_TABLE.args, json)?),
        _ => Err(CommandError::Refused(format!("{command} does not place a board table"))),
    }
}

fn add_board_characteristics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let table = build_board_characteristics(commit.design(), commit.project(), args)?;
    commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Table(Box::new(table)))))
}

fn add_stackup_table(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let table = build_stackup_table(commit.design(), commit.project(), args)?;
    commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Table(Box::new(table)))))
}
