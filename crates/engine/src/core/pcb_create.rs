// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (PlaceFootprint), pcbnew/load_select_footprint.cpp
// (loadFootprint) and pcbnew/footprint_library_adapter.cpp (LoadFootprint, LoadFootprintWithOptionalNickname).

use crate::kicad11::unplaceable;
use serde_json::json;

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::library::footprint::FOOTPRINT_EXTENSION;
use crate::library::{LibraryError, LibraryKind};
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, Footprint, LibId};
use crate::pcb::text::FieldId;
use crate::pcb::trigo::ANGLE_0;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_edit::reset_uuids;
use super::pcb_item::{BoardItem, move_item};
use super::pcb_place_near;
use super::pcb_style::{apply_default_settings, style_flags};
use super::pcb_transform::{FlipContext, flip_item, set_footprint_orientation};
use super::CommandError;

pub(super) const PLACE_FOOTPRINT: CommandDef = CommandDef {
    name: "board.place_footprint",
    effects: &[],
    title: "Place a footprint",
    description: "Places a footprint from a library of the footprint library tables, as KiCad's Place Footprint does: \
                  new ids for the footprint and everything in it, no nets, on the front side, at orientation 0, at the \
                  given position. With `near` in place of `at`, Kelvin first picks the free position nearest to a pad, a \
                  part or a point on a 0.25 mm grid: no courtyard overlap, pads clear of other nets, inside the board \
                  outline when the outline is closed. The footprint is named Nickname:Name; a name without a nickname takes the first \
                  library, in nickname order, that holds it. The reference stays as the library has it, such as REF**, \
                  unless given. Reference, value, pad nets, orientation and side are then set as the footprint's and \
                  pads' properties panels set them, in the same undo step.",
    args: &[
        ArgDef::new("footprint", ArgKind::Text, "The library footprint, as Nickname:Name.").required(),
        ArgDef::new("at", ArgKind::Point, "The position of the footprint's anchor, [x, y] in nanometres. Give exactly one of at and near: omit at when giving near."),
        ArgDef::new("near", ArgKind::Json, "Instead of `at` (give exactly one): a pad such as \"U7:3\", a part such as \"U7\", or [x, y] in nanometres or with units such as [\"50mm\",\"20mm\"]. The footprint goes to the nearest free spot there, on that part's side unless `side` is given; without `orientation`, a footprint that shares two nets with that part is also turned to face them. Omit when giving at."),
        ArgDef::new("reference", ArgKind::Text, "The reference designator, such as C12; one already on the board that ends in a digit is refused. Omit to keep the library's, such as REF**."),
        ArgDef::new("value", ArgKind::Text, "The value, such as 100nF. Omit to keep the library footprint's value."),
        ArgDef::new("nets", ArgKind::Json, "Pad nets as {\"pad number\": \"net name\"}, such as {\"1\":\"VCC\",\"2\":\"GND\"}; every net must be on the board already unless new_nets is true. Omit to leave all pads without a net."),
        ArgDef::new("new_nets", ArgKind::Bool, "True to add the nets of `nets` that the board lacks, with exactly the names given."),
        ArgDef::new("orientation", ArgKind::Number, "The orientation in degrees, counterclockwise. Omit for 0, or with near to let Kelvin turn a part that shares two nets."),
        ArgDef::new("side", ArgKind::Text, "The side of the board. Omit for front, or with near for the side of the target part.").values(&["front", "back"]),
        ArgDef::new("board_only", ArgKind::Bool, "True for a part that has no symbol, such as a fiducial, logo or tooling hole: the checks then expect none, and the BOM and placement files leave it out."),
    ],
    kicad_actions: &["pcbnew.EditorControl.placeFootprint"],
    run: place_footprint,
};

fn read_footprint(design: &Design, nickname: &str, name: &str) -> Result<Option<Footprint>, CommandError> {
    let library = design.library_manager.footprint_library(nickname).map_err(crate::core::refused)?;
    match library.footprint(name) {
        Ok(footprint) => Ok(Some(footprint)),
        Err(LibraryError::NoSuchItem { .. }) => Ok(None),
        Err(error) => Err(CommandError::Refused(error.to_string())),
    }
}

pub(super) fn load_footprint(design: &Design, id: &LibId) -> Result<Footprint, CommandError> {
    let found = if id.library.is_empty() {
        let file = format!("{}.{FOOTPRINT_EXTENSION}", id.item);
        let mut nicknames: Vec<&str> = design
            .library_manager
            .rows(LibraryKind::Footprint)
            .iter()
            .filter(|row| !row.disabled && row.path.join(&file).is_file())
            .map(|row| row.nickname.as_str())
            .collect();
        nicknames.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
        let mut found = None;
        for nickname in nicknames {
            if let Some(footprint) = read_footprint(design, nickname, &id.item)? {
                found = Some(footprint);
                break;
            }
        }
        found
    } else {
        read_footprint(design, &id.library, &id.item)?
    };
    found.ok_or_else(|| CommandError::argument("footprint", format!("No footprint library holds '{}'.", id.format())))
}

impl super::Engine {
    pub fn library_footprint(&self, id: &LibId) -> Result<Footprint, CommandError> {
        let footprint = load_footprint(&self.design, id)?;
        let mut item = BoardItem::Footprint(footprint);
        reset_uuids(&mut item);
        let BoardItem::Footprint(mut footprint) = item else { unreachable!("the item is a footprint") };
        for pad in &mut footprint.pads {
            pad.net = 0;
        }
        apply_default_settings(&mut footprint, self.design.pcb(), self.project.as_ref(), style_flags(self.project.as_ref()));
        Ok(footprint)
    }

    pub fn reload_library_tables(&mut self) {
        self.design.library_manager.reload_tables();
    }

    pub fn forget_libraries(&mut self, nicknames: &[String]) {
        for nickname in nicknames {
            self.design.library_manager.forget(nickname);
        }
    }
}

pub(super) fn coordinate(value: i64) -> Result<i32, CommandError> {
    i32::try_from(value).map_err(|_| CommandError::argument("at", format!("{value} is outside the board's coordinate range")))
}

pub(super) fn footprint_of<'a>(commit: &'a Commit<'_>, id: Kiid) -> Result<&'a Footprint, CommandError> {
    commit.design().pcb().footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| &**footprint).ok_or(CommandError::UnknownItem(id))
}

fn turn_to(commit: &mut Commit, id: Kiid, angle: f64) -> Result<(), CommandError> {
    let flipped = footprint_of(commit, id)?.is_flipped();
    if flipped {
        set_item_property(commit, id, None, "Layer", &json!("F.Cu"))?;
    }
    set_item_property(commit, id, None, "Orientation", &json!(angle))?;
    if flipped {
        set_item_property(commit, id, None, "Layer", &json!("B.Cu"))?;
    }
    Ok(())
}

fn move_near(commit: &mut Commit, id: Kiid, target: &pcb_place_near::Target, turn: bool) -> Result<(), CommandError> {
    let found = pcb_place_near::layout::settle(commit, id, target, turn.then_some(turn_to as pcb_place_near::layout::Turn))?;
    let placed = footprint_of(commit, id)?;
    let side = if placed.is_flipped() { "back" } else { "front" };
    let mut output = json!({ "placed": placed.reference(), "at_mm": [f64::from(placed.pos.x) / 1e6, f64::from(placed.pos.y) / 1e6], "orientation": placed.orient.degrees(), "side": side, "edge_checked": found.edge_checked });
    if !found.edge_checked {
        let (_, outline) = crate::pcb::board_outline::board_polygon_outlines(commit.design().pcb(), false);
        let warning = if outline.outline_count() == 0 {
            "the board has no outline, so the placement did not check the board edge"
        } else {
            "the board outline is not a closed loop, so the placement did not check the board edge"
        };
        output["warning"] = json!(warning);
    }
    let far = f64::from((placed.pos - found.ideal).euclidean_norm()) / 1e6;
    let beside = target.name.split(['.', ':']).next().unwrap_or_default();
    if found.silk || found.blockers.iter().any(|name| name != beside) {
        let mut why = if far > 0.0 {
            format!("nearest free spot is {far:.1} mm from beside {}", target.name)
        } else {
            format!("the ideal spot beside {} puts its silk text over copper", target.name)
        };
        if !found.blockers.is_empty() {
            why.push_str(&format!("; blocked by {}", found.blockers.join(", ")));
        }
        if found.silk && far > 0.0 {
            why.push_str("; silk text overlaps copper at that spot");
        }
        let (x, y) = (crate::ax::mm(i64::from(placed.pos.x)), crate::ax::mm(i64::from(placed.pos.y)));
        output["left"] = json!([{ "what": format!("free spot beside {}", target.name), "why": why, "at": [x, y], "fix": format!("pass at: [{x}, {y}] to place it there directly") }]);
    }
    commit.output(output);
    Ok(())
}

fn place_footprint(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    commit.design().open_board()?;
    if args.opt_bool("new_nets") == Some(true)
        && let Some(asked) = args.opt_json("nets").and_then(|nets| nets.as_object())
    {
        commit.design().loaded_board()?;
        let mut nets = commit.design().pcb().nets.clone();
        let known = nets.len();
        for name in asked.values().filter_map(|name| name.as_str()).filter(|name| !name.is_empty()) {
            if super::pcb_net_query::named_net(commit.design().pcb(), name).is_none() && !nets[known..].iter().any(|new| new == name) {
                nets.push(name.to_owned());
            }
        }
        if nets.len() > known {
            commit.set_nets(nets);
        }
    }
    let design = commit.design();
    let (at, near) = match (args.opt_point("at"), args.opt_json("near").filter(|near| !near.is_null())) {
        (Some([x, y]), None) => (V2::new(coordinate(x)?, coordinate(y)?), None),
        (None, Some(near)) => {
            let target = pcb_place_near::target(design.pcb(), near)?;
            (V2::ZERO, Some((target.on_back(design.pcb()), target)))
        }
        _ => return Err(CommandError::bad_argument("at", "give one of `at` and `near`")),
    };
    let footprint = load_footprint(design, &LibId::parse(args.text("footprint")))?;
    if let Some(message) = unplaceable(&footprint.unread(), args.text("footprint")) {
        return Err(CommandError::Refused(message));
    }
    let context = FlipContext::new(design.pcb());
    let mut item = BoardItem::Footprint(footprint);
    reset_uuids(&mut item);
    let BoardItem::Footprint(footprint) = &mut item else { unreachable!("the item is a footprint") };
    for pad in &mut footprint.pads {
        pad.net = 0;
    }
    if args.opt_bool("board_only") == Some(true) {
        footprint.attributes |= FP_BOARD_ONLY | FP_EXCLUDE_FROM_BOM | FP_EXCLUDE_FROM_POS_FILES;
    }
    for (id, name) in [(FieldId::Reference, "reference"), (FieldId::Value, "value")] {
        if let (Some(text), Some(field)) = (args.opt_text(name), footprint.fields.iter_mut().find(|field| field.id == id)) {
            field.text.base.text = text.to_string();
        }
    }
    let reference = footprint.reference().to_owned();
    if reference.ends_with(|last: char| last.is_ascii_digit()) && let Some(existing) = design.pcb().footprints.iter().find(|existing| existing.reference() == reference) {
        let (x, y) = (crate::ax::mm(i64::from(existing.pos.x)), crate::ax::mm(i64::from(existing.pos.y)));
        return Err(CommandError::argument("reference", format!("{reference} is already on the board at ({x}, {y}) mm; item.move moves it, or give another reference")));
    }
    if let Some(nets) = args.opt_json("nets") {
        let nets = nets.as_object().ok_or_else(|| CommandError::argument("nets", format!("expected {{\"pad number\": \"net name\"}}, found {nets}")))?;
        for (number, net) in nets {
            let net = net.as_str().ok_or_else(|| CommandError::argument("nets", format!("the net of pad {number} is {net}, not a net name")))?;
            let code = super::pcb_net_query::named_net(design.pcb(), net).ok_or_else(|| CommandError::argument("nets", format!("the board has no net {net:?}")))?;
            let mut pads = footprint.pads.iter_mut().filter(|pad| pad.number == *number).peekable();
            if pads.peek().is_none() {
                return Err(CommandError::argument("nets", format!("{} has no pad {number}", args.text("footprint"))));
            }
            pads.for_each(|pad| pad.net = code);
        }
    }
    apply_default_settings(footprint, design.pcb(), commit.project(), style_flags(commit.project()));
    if footprint.is_flipped() {
        let position = footprint.pos;
        flip_item(&mut item, position, FlipDirection::LeftRight, &context);
    }
    let BoardItem::Footprint(footprint) = &mut item else { unreachable!("the item is a footprint") };
    set_footprint_orientation(footprint, ANGLE_0, context.max_error);
    let id = footprint.uuid;
    let nets: Vec<i32> = footprint.pads.iter().map(|pad| pad.net).collect();
    let delta = at - footprint.pos;
    move_item(&mut item, delta);
    commit.add(DocId::Board, Item::Board(item))?;
    if let Some(angle) = args.opt_number("orientation") {
        set_item_property(commit, id, None, "Orientation", &json!(angle))?;
    }
    let back = args.opt_text("side").map_or_else(|| near.as_ref().is_some_and(|(back, _)| *back), |side| side == "back");
    if back {
        set_item_property(commit, id, None, "Layer", &json!("B.Cu"))?;
    }
    if let Some((_, target)) = near {
        let turn = args.opt_number("orientation").is_none() && target.turns(commit.design().pcb(), &nets);
        move_near(commit, id, &target, turn)?;
    }
    Ok(())
}
