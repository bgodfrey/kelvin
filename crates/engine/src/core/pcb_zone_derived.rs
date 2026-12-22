// Port of KiCad 10.0.8 pcbnew/tools/zone_create_helper.cpp (createZoneFromExisting, performZoneCutout and commitZone for
// ZONE_MODE::CUTOUT and ZONE_MODE::SIMILAR) and pcbnew/board.cpp (GetUniqueZoneName, MakeUniqueZoneName).

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_zone_create::outline;
use super::CommandError;

pub(super) const ADD_ZONE_CUTOUT: CommandDef = CommandDef {
    name: "board.add_zone_cutout",
    effects: &[],
    title: "Add a zone cutout",
    description: "Cuts the outline of the corners out of a zone or a rule area of the board, as KiCad's Add a Zone \
                  Cutout does: arcs are stripped, the zone is replaced by one zone for each outline that is left, \
                  with the settings of the source and no fill, so that the zone needs a new fill. A cutout that \
                  covers the whole zone removes it.",
    args: &[
        ArgDef::new("zone", ArgKind::Id, "The zone or rule area of the board that gets the cutout.").required(),
        ArgDef::new("points", ArgKind::Points, "The corners of the cutout in order, [[x, y], ...] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.zoneCutout"],
    run: add_zone_cutout,
};

pub(super) const ADD_ZONE_SIMILAR: CommandDef = CommandDef {
    name: "board.add_zone_similar",
    effects: &[],
    title: "Add a similar zone",
    description: "Draws an unfilled zone with the corners as its outline and the settings of an existing zone, as \
                  KiCad's Add a Similar Zone does: its layers, net, priority, clearance, thermal relief, fill mode, \
                  keepout flags and the rest. The name is the source name made unique, as a trailing _<number> \
                  counts up. Fewer than three corners are refused.",
    args: &[
        ArgDef::new("zone", ArgKind::Id, "The zone or rule area of the board that gives the settings.").required(),
        ArgDef::new("points", ArgKind::Points, "The corners of the outline in order, [[x, y], ...] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.similarZone"],
    run: add_zone_similar,
};

fn source_zone(commit: &Commit, args: &Args) -> Result<Zone, CommandError> {
    let id = args.id("zone");
    commit
        .design()
        .pcb()
        .zones
        .iter()
        .find(|zone| zone.uuid == id && zone.teardrop_type == crate::pcb::zone::TeardropType::None)
        .map(|zone| Zone::clone(zone))
        .ok_or_else(|| CommandError::argument("zone", format!("{id} is not a zone of the board")))
}

pub(super) fn contour(chain: &ShapeLineChain) -> LineChain {
    let points = chain.cpoints().to_vec();
    let mut line = LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, ..LineChain::default() };
    line.set_closed(true);
    line
}

pub(super) fn unique_zone_name(board: &Board, base: &str) -> String {
    let in_use = |name: &str| board.zones.iter().any(|zone| zone.name == name);
    if base.is_empty() || !in_use(base) {
        return base.to_string();
    }
    let root = match base.rsplit_once('_') {
        Some((root, suffix)) if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) => root,
        _ => base,
    };
    (1..).map(|i| format!("{root}_{i}")).find(|name| !in_use(name)).expect("a free zone name")
}

fn add_zone_cutout(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let source = source_zone(commit, args)?;
    let cutout = outline(args, "points")?;
    let mut original = ShapePolySet::new();
    original.add_polygon(&source.outline.iter().map(|line| ShapeLineChain::from_points(&line.points, true)).collect::<Vec<_>>());
    original.clear_arcs();
    let mut hole = ShapePolySet::from_outline(&ShapeLineChain::from_points(&cutout.points, true));
    hole.clear_arcs();
    original.boolean_subtract(&hole);
    let mut zones = Vec::new();
    for polygon in original.cpolygons() {
        let mut zone = source.clone();
        zone.uuid = crate::kiid::Kiid::random();
        zone.outline = polygon.iter().map(contour).collect();
        zone.un_fill();
        zones.push(zone);
    }
    commit.remove(DocId::Board, source.uuid)?;
    for zone in zones {
        commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))?;
    }
    Ok(())
}

fn add_zone_similar(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let source = source_zone(commit, args)?;
    let outline = outline(args, "points")?;
    let mut zone = source.clone();
    zone.uuid = crate::kiid::Kiid::random();
    zone.name = unique_zone_name(commit.design().pcb(), &source.name);
    zone.outline = vec![outline];
    zone.un_fill();
    commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))
}
