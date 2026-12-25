// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (itemIsIncludedByFilter and filterSelection) with the options of pcbnew/dialogs/dialog_filter_selection.h.

use crate::core::ReadScope;
use serde_json::{Value as Json, json};

use crate::pcb::item::Drawing;
use crate::pcb::layer::EDGE_CUTS;
use crate::pcb::track::BoardTrack;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_item::BoardRef;
use super::pcb_select::{Candidate, Scope, SelectionFilter};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const FLAG_DOC: &str = "Keep this kind of item; true by default.";

pub(super) const FILTER_SELECTION: QueryDef = QueryDef {
    name: "board.filter_selection",
    effects: &[],
    scope: ReadScope::Board,
    title: "Filter selected items",
    description: "Returns the ids of the given selection that pass the filter of KiCad's Filter Selected Items dialog, \
                  in the order given. The filter is inclusive: an item of a kind that no option names, such as a pad, \
                  a group or a point, is left out. Shapes, targets and dimensions count as board outline on Edge.Cuts \
                  and as items on technical layers elsewhere; fields, texts, text boxes and tables are texts.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selection to filter.").required(),
        ArgDef::new("footprints", ArgKind::Bool, FLAG_DOC).default("true"),
        ArgDef::new("locked_footprints", ArgKind::Bool, "Keep locked footprints; true by default. Used when footprints are kept.").default("true"),
        ArgDef::new("tracks", ArgKind::Bool, FLAG_DOC).default("true"),
        ArgDef::new("vias", ArgKind::Bool, FLAG_DOC).default("true"),
        ArgDef::new("zones", ArgKind::Bool, FLAG_DOC).default("true"),
        ArgDef::new("tech_layer_items", ArgKind::Bool, "Keep drawings on technical layers; true by default.").default("true"),
        ArgDef::new("board_outline", ArgKind::Bool, "Keep drawings on the board outline layer; true by default.").default("true"),
        ArgDef::new("texts", ArgKind::Bool, FLAG_DOC).default("true"),
    ],
    run: filter_selection,
};

fn drawing_included(args: &Args, drawing: &Drawing) -> bool {
    match drawing {
        Drawing::Shape(_) | Drawing::Target(_) | Drawing::Dimension(_) => args.bool(if drawing.layer() == EDGE_CUTS { "board_outline" } else { "tech_layer_items" }),
        Drawing::Text(_) | Drawing::TextBox(_) | Drawing::Table(_) => args.bool("texts"),
        Drawing::ReferenceImage(_) | Drawing::Barcode(_) => false,
    }
}

fn included(args: &Args, candidate: Candidate) -> bool {
    match candidate {
        Candidate::Item(BoardRef::Footprint(footprint)) => args.bool("footprints") && (args.bool("locked_footprints") || !footprint.locked),
        Candidate::Item(BoardRef::Track(BoardTrack::Track(_))) => args.bool("tracks"),
        Candidate::Item(BoardRef::Track(BoardTrack::Via(_))) => args.bool("vias"),
        Candidate::Item(BoardRef::Zone(_)) => args.bool("zones"),
        Candidate::Item(BoardRef::Drawing(drawing)) | Candidate::FpDrawing(_, drawing) => drawing_included(args, drawing),
        Candidate::Field(..) => args.bool("texts"),
        Candidate::Item(BoardRef::Point(_) | BoardRef::Group(_) | BoardRef::Generator(_)) | Candidate::Pad(..) => false,
    }
}

fn filter_selection(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::with_filter(engine, SelectionFilter::ALL, None)?;
    let kept: Vec<_> = args.ids("ids").iter().filter(|id| scope.find(**id).is_some_and(|candidate| included(args, candidate))).collect();
    Ok(json!({ "ids": kept }))
}
