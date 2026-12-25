// Port of KiCad 10.0.8 pcbnew/tools/zone_create_helper.cpp (createNewZone, setUniquePriority, OnComplete and
// commitZone for ZONE_MODE::ADD and ZONE_MODE::GRAPHIC_POLYGON), pcbnew/zone_settings.cpp (ZONE_SETTINGS() and
// ExportSetting), pcbnew/zone.cpp (ZONE( aParent ), SetBorderDisplayStyle) and pcbnew/board_design_settings.cpp
// (the `defaults.zones` parameters).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CRTYD, EDGE_CUTS, F_CRTYD, Lset, PcbLayerId};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, LineStyle, ShapeType};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{CornerSmoothing, HatchStyle, IslandRemovalMode, TeardropType, Zone, ZoneConnection, ZoneFillMode};
use crate::project::{Project, json};
use crate::settings::params::{Param, ParamEnum, ParamScaled, Spec};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_draw::{DOCUMENT, add_drawing, checked_point, drawing_layer, new_shape};
use super::pcb_item::BoardItem;
use super::pcb_zone_edit::{EDIT_ZONE, edit_zones};
use super::{CommandError, Engine};

pub(super) const ADD_POLYGON: CommandDef = CommandDef {
    name: "board.add_polygon",
    effects: &[],
    title: "Draw a graphic polygon",
    description: "Draws a graphic polygon through the corners, as KiCad's Draw Polygon tool commits it: the outline \
                  is closed and simplified (repeated corners and corners on a straight line between their neighbours \
                  go), the stroke is solid with the line width of the layer class in the board setup or the given \
                  width, and the polygon is filled except on Edge.Cuts and the courtyards. Fewer than three corners \
                  draw nothing and are refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "The layer of the polygon: a layer name of the board, such as F.SilkS.")
            .required(),
        ArgDef::new("points", ArgKind::Points, "The corners in order, [[x, y], ...] in nanometres.").required(),
        ArgDef::new("width", ArgKind::Integer, "The line width in nanometres; without it, the board setup's width."),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.graphicPolygon"],
    run: add_polygon,
};

pub(super) fn outline(args: &Args, name: &str) -> Result<LineChain, CommandError> {
    let points: Vec<V2> = args.points(name).iter().map(|&point| checked_point(name, point)).collect::<Result<_, _>>()?;
    if points.len() < 3 {
        return Err(CommandError::bad_argument(name, "a polygon needs three corners"));
    }
    let mut chain = ShapeLineChain::new();
    for point in points {
        chain.append(point, false);
    }
    chain.set_closed(true);
    chain.simplify(1);
    if chain.point_count() >= 3 {
        let seg = Seg::new(chain.clast_point(), chain.cpoint(1));
        if seg.line_distance(chain.cpoint(0), false) <= 1 {
            chain.remove_one(0);
        }
    }
    if chain.point_count() < 3 {
        return Err(CommandError::bad_argument(name, "the corners make a line or a point; a polygon needs three corners that are not in one line"));
    }
    let mut area: i128 = 0;
    for index in 0..chain.point_count() {
        let from = chain.cpoint(index);
        let to = chain.cpoint((index + 1) % chain.point_count());
        area += i128::from(from.x) * i128::from(to.y) - i128::from(to.x) * i128::from(from.y);
    }
    if area == 0 {
        return Err(CommandError::bad_argument(name, "the corners make a line or a point; a polygon needs three corners that are not in one line"));
    }
    let points = chain.cpoints().to_vec();
    let mut outline = LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, ..LineChain::default() };
    outline.set_closed(true);
    Ok(outline)
}

fn add_polygon(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let outline = outline(args, "points")?;
    let mut poly = new_shape(commit, args, ShapeType::Poly)?;
    let layer = poly.layer;
    poly.base.fill = if layer != EDGE_CUTS && layer != F_CRTYD && layer != B_CRTYD {
        FillType::FilledShape
    } else {
        FillType::NoFill
    };
    poly.base.stroke.style = LineStyle::Solid;
    poly.base.poly = vec![vec![outline]];
    add_drawing(commit, args, Drawing::Shape(poly))
}

const ZONE_LAYER_DOC: &str = "The layer of the zone, KiCad's active layer: a layer name of the board, such as F.Cu.";
const SETTINGS_DOC: &str = "The properties that the dialog of the tool sets, as an object with the arguments of board.edit_zone except selection: layers, name, net, locked, the fill, clearance, pad connection, island, outline and keepout values. They apply to the new zone in the same step.";
const CORNERS_DOC: &str = "The corners of the outline in order, [[x, y], ...] in nanometres.";

pub(super) const ADD_ZONE: CommandDef = CommandDef {
    name: "board.add_zone",
    effects: &[],
    title: "Draw a zone",
    description: "Draws an unfilled zone with the corners as its outline, as KiCad's Draw Filled Zone tool commits it \
                  after its dialog closes with OK: the zone settings are the board setup's zone defaults, the layer \
                  is the given one, and a copper zone takes the first priority that no other copper zone has. The \
                  outline is closed and simplified as for board.add_polygon. Fewer than three corners are refused.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, ZONE_LAYER_DOC).required(),
        ArgDef::new("points", ArgKind::Points, CORNERS_DOC).required(),
        ArgDef::new("net", ArgKind::Text, "The net of a copper zone; without it, no net."),
        ArgDef::new("name", ArgKind::Text, "The zone name; without it, none."),
        ArgDef::new("settings", ArgKind::Json, SETTINGS_DOC),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.zone"],
    run: |commit, args| place_zone(commit, args, false),
};

pub(super) const ADD_RULE_AREA: CommandDef = CommandDef {
    name: "board.add_rule_area",
    effects: &[],
    title: "Draw a rule area",
    description: "Draws a rule area with the corners as its outline, as KiCad's Draw Rule Areas tool commits it \
                  after its dialog closes with OK: the zone defaults of the board setup and the rule area defaults \
                  (no tracks, no vias, no pads; zone fills and footprints allowed). On a copper layer it takes the \
                  first free copper zone priority.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, ZONE_LAYER_DOC).required(),
        ArgDef::new("points", ArgKind::Points, CORNERS_DOC).required(),
        ArgDef::new("name", ArgKind::Text, "The rule area name; without it, none."),
        ArgDef::new("settings", ArgKind::Json, SETTINGS_DOC),
        super::pcb_draw::DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.ruleArea"],
    run: |commit, args| place_zone(commit, args, true),
};

impl Engine {
    pub fn new_zone(&self) -> Zone {
        default_zone(self.project.as_ref())
    }
}

fn default_zone(project: Option<&Project>) -> Zone {
    let mut zone = Zone::new();
    zone.net = 0;
    let Some(settings) = project.and_then(|project| project.file.get("board.design_settings")) else { return zone };
    let path = |key: &str| format!("defaults.zones.{key}");
    let scaled = |key: &str, default_mm: f64, min_mm: f64, max_mm: f64| {
        let param = ParamScaled::new(path(key), mm_to_iu(default_mm), 1e-6).limits(mm_to_iu(min_mm), mm_to_iu(max_mm));
        let mut value = param.default_value();
        param.load(&mut value, settings, true);
        value
    };
    let enumeration = |key: &str, default: i32, min: i32, max: i32| {
        let param = ParamEnum::new(path(key), default, min, max);
        let mut value = default;
        param.load(&mut value, settings, true);
        value
    };
    let number = |key: &str, default: f64| json::at(settings, &path(key)).and_then(Value::as_f64).unwrap_or(default);
    let limited = |key: &str, default: f64, min: f64, max: f64| {
        let param = Param::new(path(key), default).limits(min, max);
        let mut value = default;
        param.load(&mut value, settings, true);
        value
    };
    zone.fill_mode = if enumeration("fill_mode", 0, 0, 1) == 1 { ZoneFillMode::HatchPattern } else { ZoneFillMode::Polygons };
    zone.clearance = scaled("min_clearance", 0.5, 0.0, 25.0);
    zone.min_thickness = scaled("min_thickness", 0.25, 0.025, 25.0);
    zone.hatch_thickness = scaled("hatch_thickness", 1.0, 0.0, 25.0);
    zone.hatch_gap = scaled("hatch_gap", 1.5, 0.0, 25.0);
    zone.hatch_orientation = number("hatch_orientation", 0.0);
    zone.hatch_smoothing_level = limited("hatch_smoothing_level", 0.0, 0.0, 2.0) as i32;
    zone.hatch_smoothing_value = limited("hatch_smoothing_value", 0.1, 0.0, 1.0);
    zone.thermal_gap = scaled("thermal_relief_gap", 0.5, 0.0, 25.0);
    zone.thermal_spoke_width = scaled("thermal_relief_spoke_width", 0.5, 0.0, 25.0);
    zone.pad_connection = match number("pad_connection", 1.0) as i32 {
        0 => ZoneConnection::None,
        2 => ZoneConnection::Full,
        3 => ZoneConnection::ThtThermal,
        _ => ZoneConnection::Thermal,
    };
    zone.corner_smoothing = match number("corner_smoothing", 0.0) as i32 {
        1 => CornerSmoothing::Chamfer,
        2 => CornerSmoothing::Fillet,
        _ => CornerSmoothing::None,
    };
    zone.corner_radius = mm_to_iu(number("corner_radius", 0.0));
    zone.island_removal_mode = match number("remove_islands", 0.0) as i32 {
        1 => IslandRemovalMode::Never,
        2 => IslandRemovalMode::Area,
        _ => IslandRemovalMode::Always,
    };
    zone.min_island_area = (number("min_island_area", 10.0) * 1e12) as i64;
    zone.hatch_style = match enumeration("border_display_style", 2, 0, 3) {
        1 => HatchStyle::DiagonalFull,
        2 => HatchStyle::DiagonalEdge,
        _ => HatchStyle::NoHatch,
    };
    zone.hatch_pitch = scaled("border_hatch_pitch", 0.5, 0.1, 2.0).clamp(mm_to_iu(0.1), mm_to_iu(2.0));
    zone
}

pub(super) fn zone_template(project: Option<&Project>, board: &Board, layer: PcbLayerId, rule_area: bool) -> Zone {
    let mut zone = default_zone(project);
    zone.layers = Lset::of(&[layer]);
    zone.is_rule_area = rule_area;
    if zone.is_on_copper_layer() {
        zone.priority = unique_priority(board);
    }
    zone
}

fn unique_priority(board: &Board) -> u32 {
    let priorities: BTreeSet<u32> = board
        .zones
        .iter()
        .filter(|zone| zone.teardrop_type == TeardropType::None && zone.is_on_copper_layer() && !zone.is_rule_area)
        .map(|zone| zone.priority)
        .collect();
    let mut priority = 0;
    for exist_priority in priorities {
        if priority != exist_priority {
            break;
        }
        priority += 1;
    }
    priority
}

fn settings_object(args: &Args) -> Result<Option<Value>, CommandError> {
    match args.opt_json("settings") {
        None | Some(Value::Null) => Ok(None),
        Some(value @ Value::Object(_)) => Ok(Some(value.clone())),
        Some(_) => Err(CommandError::bad_argument(
            "settings",
            "an object is expected, such as {\"clearance\": 300000}; a string of JSON is not read",
        )),
    }
}

fn place_in_footprint(commit: &mut Commit, args: &Args, document: &str) -> Result<(), CommandError> {
    let settings = settings_object(args)?;
    let doc = super::footprint_edit::footprint_document(commit.design(), document)?;
    let layer = drawing_layer(commit, args)?;
    let outline = outline(args, "points")?;
    let mut zone = {
        let design = commit.design();
        let holder = crate::pcb::footprint_editor::holder_board(design.footprint(doc), None, &design.footprint_editor.settings);
        zone_template(commit.project(), &holder, layer, true)
    };
    zone.name = args.opt_text("name").unwrap_or_default().to_string();
    zone.outline = vec![outline];
    for (key, value) in settings.iter().filter_map(Value::as_object).flatten() {
        let fail = |cause: String| CommandError::argument("settings", cause);
        if key == "layers" {
            let names: Vec<String> = serde_json::from_value(value.clone()).map_err(|e| fail(e.to_string()))?;
            zone.layers = crate::parts::create::copper_layers(&names).map_err(fail)?;
            continue;
        }
        let blocked = match key.as_str() {
            "keepout_tracks" => &mut zone.do_not_allow_tracks,
            "keepout_vias" => &mut zone.do_not_allow_vias,
            "keepout_pads" => &mut zone.do_not_allow_pads,
            "keepout_zone_fills" => &mut zone.do_not_allow_zone_fills,
            "keepout_footprints" => &mut zone.do_not_allow_footprints,
            _ => return Err(fail(format!("{key:?} is not a setting of a rule area in a library footprint: layers, keepout_tracks, keepout_vias, keepout_pads, keepout_zone_fills, keepout_footprints"))),
        };
        *blocked = value.as_bool().ok_or_else(|| fail(format!("{key} is true or false")))?;
    }
    super::footprint_edit::modify_footprint(commit, doc, |footprint| {
        footprint.zones.push(zone);
        Ok(())
    })
}

pub(super) fn name_zone(zone: &mut Zone, board: &Board, args: &Args, rule_area: bool) -> Result<(), CommandError> {
    if !rule_area && let Some(name) = args.opt_text("net") {
        if !zone.is_on_copper_layer() {
            return Err(CommandError::bad_argument("net", "only a copper zone has a net"));
        }
        zone.net = super::pcb_net_query::named_net(board, name).ok_or_else(|| CommandError::argument("net", format!("no net {name:?}")))?;
    }
    zone.name = args.opt_text("name").unwrap_or_default().to_string();
    Ok(())
}

pub(super) fn apply_settings(commit: &mut Commit, id: Kiid, mut settings: serde_json::Map<String, Value>) -> Result<(), CommandError> {
    settings.insert("selection".to_string(), json!([id.to_string()]));
    edit_zones(commit, &Args::parse(EDIT_ZONE.args, &Value::Object(settings))?, vec![id])
}

fn place_zone(commit: &mut Commit, args: &Args, rule_area: bool) -> Result<(), CommandError> {
    if rule_area && args.declares("document") && let Some(document) = args.opt_text("document") {
        return place_in_footprint(commit, args, document);
    }
    let settings = settings_object(args)?;
    let layer = drawing_layer(commit, args)?;
    let outline = outline(args, "points")?;
    let board = commit.design().pcb();
    let mut zone = zone_template(commit.project(), board, layer, rule_area);
    name_zone(&mut zone, board, args, rule_area)?;
    zone.outline = vec![outline];
    let id = zone.uuid;
    commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))?;
    let Some(Value::Object(settings)) = settings else { return Ok(()) };
    apply_settings(commit, id, settings)
}
