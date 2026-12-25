use crate::core::ReadScope;
use serde_json::{Value, json};

use super::args::{ArgDef, ArgKind, Args};
use super::checks::DrcInput;
use super::queries::QueryDef;
use super::{CommandError, Engine};
use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::inspection::{InspectError, Inspector, ReportPage};
use crate::pcb::expr::item::{find_by_uuid, ItemId};

const UNITS: ArgDef = ArgDef::new("units", ArgKind::Text, "The units of the values in the report.").values(&["mm", "mils", "in"]).default(r#""mm""#);
const LAYER: ArgDef = ArgDef::new("layer", ArgKind::Text, "The active layer of the board, by name; the report starts with it.").default(r#""F.Cu""#);
const FIRST: ArgDef = ArgDef::new("a", ArgKind::Text, "The uuid of the first item.").required();
const SECOND: ArgDef = ArgDef::new("b", ArgKind::Text, "The uuid of the second item.").required();
const ITEM: ArgDef = ArgDef::new("item", ArgKind::Text, "The uuid of the item.").required();
const CODE: ArgDef = ArgDef::new("code", ArgKind::Text, "The test of the violation, by its key in the report, such as clearance.").required();
const ITEMS: ArgDef = ArgDef::new("items", ArgKind::Texts, "The uuids of the items of the violation, the main item first.").required();

pub(super) const INSPECT_CLEARANCE: QueryDef = QueryDef {
    name: "board.inspect_clearance",
    effects: &[],
    scope: ReadScope::Board,
    title: "Clearance resolution",
    description: "Reports how the clearance between two items of the board resolves, as Clearance Resolution of the \
                  Inspect menu does: for each layer, zone connection, silkscreen, courtyard, hole, edge and physical \
                  constraint that applies, the rules that were checked and the resolved value. Returns the pages of \
                  the report; a page holds the HTML lines of KiCad's report box, or one list of lines for each layer.",
    args: &[FIRST, SECOND, LAYER, UNITS],
    run: inspect_clearance,
};

pub(super) const INSPECT_CONSTRAINTS: QueryDef = QueryDef {
    name: "board.inspect_constraints",
    effects: &[],
    scope: ReadScope::Board,
    title: "Constraints resolution",
    description: "Reports how the constraints of one item of the board resolve, as Constraints Resolution of the \
                  Inspect menu does: track width, via, hole size, solder mask and paste, text, keepouts and assertions, \
                  each with the rules that were checked and the resolved value.",
    args: &[ITEM, UNITS],
    run: inspect_constraints,
};

pub(super) const INSPECT_VIOLATION: QueryDef = QueryDef {
    name: "board.inspect_violation",
    effects: &[],
    scope: ReadScope::Board,
    title: "Inspect violation",
    description: "Reports how the rule behind a DRC violation resolves for the items of the violation, as Inspect \
                  violation of the DRC window does. Only violations of the tests that have a resolution report \
                  (clearances, hole and edge clearances, track, via and text constraints, assertions) have one.",
    args: &[CODE, ITEMS, LAYER, UNITS],
    run: inspect_violation,
};

fn units_arg(args: &Args) -> EdaUnits {
    match args.text("units") {
        "mils" => EdaUnits::Mils,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    }
}

fn item_of(inspector: &Inspector, text: &str, name: &str) -> Result<ItemId, CommandError> {
    let id = Kiid::parse(text).ok_or_else(|| CommandError::argument(name, format!("{text} is not a uuid")))?;
    find_by_uuid(inspector.board.board, &id).ok_or(CommandError::UnknownItem(id))
}

fn page_json(page: &ReportPage) -> Value {
    let mut entry = json!({ "title": page.title, "lines": page.lines });
    if !page.per_layer.is_empty() {
        entry["layers"] = Value::Array(page.per_layer.iter().map(|(name, lines)| json!({ "name": name, "lines": lines })).collect());
    }
    entry
}

fn pages_json(pages: &[ReportPage]) -> Value {
    json!({ "pages": pages.iter().map(page_json).collect::<Vec<_>>() })
}

fn inspect_error(error: InspectError) -> CommandError {
    match error {
        InspectError::EmptyGroup => CommandError::Refused("Cannot generate clearance report on empty group.".to_string()),
        InspectError::NoReport => CommandError::Refused("This violation has no resolution report.".to_string()),
    }
}

fn inspect_clearance(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    DrcInput::new(engine)?.inspect(units_arg(args), args.text("layer"), |inspector| {
        let a = item_of(inspector, args.text("a"), "a")?;
        let b = item_of(inspector, args.text("b"), "b")?;
        if a == b {
            return Err(CommandError::Refused("Select two different items for clearance resolution.".to_string()));
        }
        inspector.inspect_clearance(a, b).map(|pages| pages_json(&pages)).map_err(inspect_error)
    })
}

fn inspect_constraints(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    DrcInput::new(engine)?.inspect(units_arg(args), "F.Cu", |inspector| {
        let item = item_of(inspector, args.text("item"), "item")?;
        Ok(pages_json(&inspector.inspect_constraints(item)))
    })
}

fn inspect_violation(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let code = DrcCode::from_settings_key(args.text("code"))
        .ok_or_else(|| CommandError::argument("code", format!("{} is not a design rules test", args.text("code"))))?;
    DrcInput::new(engine)?.inspect(units_arg(args), args.text("layer"), |inspector| {
        let items = args.texts("items").iter().map(|text| item_of(inspector, text, "items")).collect::<Result<Vec<_>, _>>()?;
        let pages = inspector.inspect_drc_error(code, items.first().copied(), items.get(1).copied(), &items).map_err(inspect_error)?;
        Ok(pages_json(&pages))
    })
}

pub(super) const DIFF_FOOTPRINT: QueryDef = QueryDef {
    name: "board.diff_footprint",
    effects: &[],
    scope: ReadScope::Board,
    title: "Compare footprint with library",
    description: "Reports how a footprint of the board differs from its library item, as Compare Footprint with Library \
                  of the Inspect menu does: each property that differs, or that the library setting does not hold, and \
                  the library that cannot be read. Returns the Summary page of the report.",
    args: &[ITEM, UNITS],
    run: diff_footprint,
};

impl Engine {
    pub fn footprint_diff_pair(&self, id: Kiid) -> Option<(crate::pcb::footprint::Footprint, crate::pcb::footprint::Footprint)> {
        use super::pcb_item::{move_item, BoardItem};
        use super::pcb_transform::{flip_item, set_footprint_orientation, FlipContext};
        use crate::geom::shape::FlipDirection;
        use crate::geom::V2;
        use crate::pcb::layer::F_CU;
        use crate::pcb::trigo::ANGLE_0;

        let board = self.design.board.as_ref().map(|(_, board)| board)?;
        let source = board.footprints.iter().find(|footprint| footprint.uuid == id)?;
        let library = self.design.library_manager.footprint(&format!("{}:{}", source.fpid.library, source.fpid.item)).ok()?;
        let context = FlipContext::new(board);
        let mut item = BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(source));
        let delta = -source.pos;
        move_item(&mut item, delta);
        if source.layer != F_CU {
            flip_item(&mut item, V2::ZERO, FlipDirection::TopBottom, &context);
        }
        let BoardItem::Footprint(mut copy) = item else { unreachable!("the item is a footprint") };
        set_footprint_orientation(&mut copy, ANGLE_0, context.max_error);
        Some((copy, library))
    }
}

fn diff_footprint(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    DrcInput::new(engine)?.inspect(units_arg(args), "F.Cu", |inspector| {
        let item = item_of(inspector, args.text("item"), "item")?;
        if !matches!(item, ItemId::Footprint(_)) {
            return Err(CommandError::Refused("Select a footprint to diff with its library equivalent.".to_string()));
        }
        inspector.diff_footprint(item).map(|pages| pages_json(&pages)).map_err(inspect_error)
    })
}
