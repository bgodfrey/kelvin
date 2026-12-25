// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawBarcode) and pcbnew/dialogs/dialog_barcode_properties.cpp
// (transferDataToBarcode, TransferDataFromWindow, OnUpdateUI), with pcbnew/pcb_barcode.cpp (SetKind, SetErrorCorrection,
// SetTextSize, AssembleBarcode).

use crate::kiid::Kiid;
use crate::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::trigo::EdaAngle;

use crate::core::pcb_edit::set_given;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_draw::{drawing_layer, point};
use super::pcb_item::BoardItem;
use super::pcb_text::text_defaults;
use super::CommandError;

const KINDS: &[&str] = &["code_39", "code_128", "data_matrix", "qr_code", "micro_qr_code"];
const LEVELS: &[&str] = &["l", "m", "q", "h"];

macro_rules! dialog_args {
    ($($lead:expr),* $(,)?) => {
        &[
            $($lead,)*
            ArgDef::new("locked", ArgKind::Bool, "The Locked box."),
            ArgDef::new("width", ArgKind::Integer, "Size X in nanometres."),
            ArgDef::new("height", ArgKind::Integer, "Size Y in nanometres."),
            ArgDef::new("text_size", ArgKind::Integer, "Text size in nanometres."),
            ArgDef::new("orientation", ArgKind::Number, "Orientation in degrees."),
            ArgDef::new("show_text", ArgKind::Bool, "The Show text box."),
            ArgDef::new("knockout", ArgKind::Bool, "The Knockout box."),
            ArgDef::new("margin_x", ArgKind::Integer, "Min margin X in nanometres."),
            ArgDef::new("margin_y", ArgKind::Integer, "Min margin Y in nanometres."),
            ArgDef::new("kind", ArgKind::Text, "The barcode type.").values(KINDS),
            ArgDef::new("error_correction", ArgKind::Text, "The error correction level: L, M, Q or H.").values(LEVELS),
        ]
    };
}

pub(super) const ADD_BARCODE: CommandDef = CommandDef {
    name: "board.add_barcode",
    effects: &[],
    title: "Place a barcode",
    description: "Places a barcode as KiCad's Draw Barcode tool does when its dialog closes with OK: a 40 mm QR code \
                  with error correction level L and the text size of the layer's class in the board setup, then the \
                  fields of the Barcode Properties dialog that the arguments name. A micro QR code takes level Q for \
                  level H. KiCad refuses a text that the barcode type cannot encode, with the error of the encoder.",
    args: dialog_args![
        ArgDef::new("layer", ArgKind::Text, "The layer of the barcode: a layer name of the board, such as F.SilkS.").required(),
        ArgDef::new("at", ArgKind::Point, "The position, [x, y] in nanometres.").required(),
        ArgDef::new("text", ArgKind::Text, "The text to encode; it may hold text variables.").required(),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.barcode"],
    run: add_barcode,
};

pub(super) const EDIT_BARCODE: CommandDef = CommandDef {
    name: "board.edit_barcode",
    effects: &[],
    title: "Edit a barcode",
    description: "Sets the fields of the Barcode Properties dialog that the arguments name, as KiCad does when the \
                  dialog closes with OK. A field that is not named keeps its value. KiCad refuses a text that the \
                  barcode type cannot encode, with the error of the encoder, and changes nothing.",
    args: dialog_args![
        ArgDef::new("id", ArgKind::Id, "The barcode on the board.").required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the barcode."),
        ArgDef::new("at", ArgKind::Point, "The position, [x, y] in nanometres."),
        ArgDef::new("text", ArgKind::Text, "The text to encode."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: edit_barcode,
};

fn size(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name)
        .map(|value| i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is outside the board's coordinate range"))))
        .transpose()
}

fn transfer_data_to_barcode(commit: &Commit, args: &Args, barcode: &mut Barcode) -> Result<(), CommandError> {
    if let Some(text) = args.opt_text("text") {
        barcode.text = text.to_string();
    }
    set_given(&mut barcode.locked, args.opt_bool("locked"));
    if args.opt_text("layer").is_some() {
        barcode.layer = drawing_layer(commit, args)?;
    }
    if args.opt_point("at").is_some() {
        barcode.pos = point(args, "at")?;
    }
    set_given(&mut barcode.width, size(args, "width")?);
    set_given(&mut barcode.height, size(args, "height")?);
    if let Some(text_size) = size(args, "text_size")? {
        barcode.text_size = text_size.max(1);
    }
    if let Some(degrees) = args.opt_number("orientation") {
        let new_angle = EdaAngle(degrees);
        if new_angle != barcode.angle {
            barcode.rotate(barcode.pos, new_angle - barcode.angle);
        }
    }
    set_given(&mut barcode.knockout, args.opt_bool("knockout"));
    set_given(&mut barcode.margin.x, size(args, "margin_x")?);
    set_given(&mut barcode.margin.y, size(args, "margin_y")?);
    set_given(&mut barcode.show_text, args.opt_bool("show_text"));
    if let Some(kind) = args.opt_text("kind") {
        barcode.kind = match kind {
            "code_39" => BarcodeKind::Code39,
            "code_128" => BarcodeKind::Code128,
            "data_matrix" => BarcodeKind::DataMatrix,
            "qr_code" => BarcodeKind::QrCode,
            _ => BarcodeKind::MicroQrCode,
        };
        if barcode.kind == BarcodeKind::MicroQrCode && barcode.error_correction == BarcodeEcc::H {
            barcode.error_correction = BarcodeEcc::Q;
        }
    }
    if let Some(level) = args.opt_text("error_correction") {
        barcode.error_correction = match level {
            "l" => BarcodeEcc::L,
            "m" => BarcodeEcc::M,
            "q" => BarcodeEcc::Q,
            _ => BarcodeEcc::H,
        };
        if barcode.kind == BarcodeKind::MicroQrCode && barcode.error_correction == BarcodeEcc::H {
            barcode.error_correction = BarcodeEcc::Q;
        }
    }
    Ok(())
}

fn confirmed(board: &Board, mut barcode: Barcode) -> Result<Barcode, CommandError> {
    let shape = barcode.assemble(board, None);
    if !barcode.text.is_empty() && shape.symbol_poly.outline_count() == 0 {
        return Err(CommandError::Refused(shape.last_error));
    }
    barcode.normalize_size();
    Ok(barcode)
}

fn add_barcode(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layer = drawing_layer(commit, args)?;
    let mut barcode = Barcode { layer, pos: point(args, "at")?, text_size: text_defaults(commit.project(), layer).size.y, ..Barcode::default() };
    transfer_data_to_barcode(commit, args, &mut barcode)?;
    let barcode = confirmed(commit.design().pcb(), barcode)?;
    commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Barcode(barcode))))
}

fn edit_barcode(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id: Kiid = args.id("id");
    let board = commit.design().pcb();
    let current = board
        .drawings
        .iter()
        .find_map(|drawing| match drawing {
            Drawing::Barcode(barcode) if barcode.uuid == id => Some(barcode.clone()),
            _ => None,
        })
        .ok_or_else(|| CommandError::argument("id", format!("{id} is not a barcode on the board")))?;
    let mut barcode = current;
    transfer_data_to_barcode(commit, args, &mut barcode)?;
    let barcode = confirmed(commit.design().pcb(), barcode)?;
    commit.modify(DocId::Board, id, |item| {
        if let Item::Board(BoardItem::Drawing(Drawing::Barcode(target))) = item {
            *target = barcode;
        }
    })
}
