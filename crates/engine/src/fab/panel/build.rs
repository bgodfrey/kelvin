use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::{Value, json};

use crate::core::pcb_edit::reset_uuids;
use crate::core::pcb_item::{self, BoardItem, BoardRef};
use crate::core::pcb_transform::rotate_item;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::geometry::{zone_bbox, zone_outline_poly_set};
use crate::pcb::footprint::Footprint;
use crate::pcb::text::FieldId;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, track_bbox};
use crate::pcb::layer::{B_SILKS, CMTS_USER, EDGE_CUTS, F_SILKS};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::DEFAULT;
use crate::pcb::polyline::file_poly;
use crate::pcb::shared::Shared;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{Zone, ZoneFill};
use crate::project::project_file::ProjectFile;

use super::super::FabError;
use super::{Placement, Plan, Separation, Source, Spec, features, invalid};

const SMALLEST_PIECE: f64 = 1e8;

pub struct Panel {
    pub board: Board,
    pub project: ProjectFile,
    pub rules: Option<String>,
    pub dropped: Vec<String>,
    pub notes: Vec<String>,
}

pub(super) fn renamed(net: &str, number: usize) -> String {
    if net.is_empty() {
        String::new()
    } else if let Some(rest) = net.strip_prefix("unconnected-(") {
        format!("unconnected-(B{number}-{rest}")
    } else {
        format!("B{number}-{net}")
    }
}

fn blank(source: &Board) -> Board {
    let mut board = source.clone();
    board.nets = vec![String::new()];
    board.footprints.clear();
    board.drawings = Shared::new(Vec::new());
    board.tracks = Shared::new(Vec::new());
    board.zones = Vec::new();
    board.points.clear();
    board.groups.clear();
    board.generators.clear();
    board.markers.clear();
    board.zone_triangulations = Default::default();
    board.enabled_layers.set(CMTS_USER);
    board
}

fn kept<'a>(board: &'a Board, area: &Box2I, dropped: &mut Vec<String>) -> Vec<BoardRef<'a>> {
    let reach = area.inflated_by(mm_to_iu(1.0));
    let mut items = Vec::new();
    let mut strays = 0;
    for footprint in &board.footprints {
        if footprint_bbox(board, footprint, false).is_none_or(|found| found.intersects(&reach)) {
            items.push(BoardRef::Footprint(footprint));
        } else {
            dropped.push(footprint.reference().to_string());
        }
    }
    let mut keep = |item: BoardRef<'a>, found: Option<Box2I>| {
        if found.is_none_or(|found| found.intersects(&reach)) {
            items.push(item);
        } else {
            strays += 1;
        }
    };
    for drawing in board.drawings.iter().filter(|drawing| drawing.layer() != EDGE_CUTS) {
        keep(BoardRef::Drawing(drawing), drawing_bbox(board, None, drawing));
    }
    for track in board.tracks.iter() {
        keep(BoardRef::Track(track), Some(track_bbox(board, track)));
    }
    for zone in board.zones.iter() {
        keep(BoardRef::Zone(zone), Some(zone_bbox(zone)));
    }
    for point in &board.points {
        keep(BoardRef::Point(point), None);
    }
    for group in &board.groups {
        keep(BoardRef::Group(group), None);
    }
    for generator in &board.generators {
        keep(BoardRef::Generator(generator), None);
    }
    if strays > 0 {
        dropped.push(format!("{strays} tracks, zones or drawings"));
    }
    items
}

fn own_footprint(footprint: &mut Footprint, number: usize) {
    footprint.drawings.retain(|drawing: &Drawing| drawing.layer() != EDGE_CUTS);
    let Some(field) = footprint.fields.iter_mut().find(|field| field.id == FieldId::Reference) else { return };
    let original = field.text.base.text.clone();
    let printed = field.text.base.visible && matches!(field.text.layer, F_SILKS | B_SILKS);
    let silk = printed.then(|| field.text.clone());
    field.text.base.text = format!("{original}_{number}");
    field.text.base.render_cache = None;
    field.text.base.visible &= !printed;
    for drawing in &mut footprint.drawings {
        if let Drawing::Text(text) = drawing
            && matches!(text.layer, F_SILKS | B_SILKS)
            && text.base.text.contains("${REFERENCE}")
        {
            text.base.text = text.base.text.replace("${REFERENCE}", &original);
            text.base.render_cache = None;
        }
    }
    footprint.drawings.extend(silk.map(|text| Drawing::Text(Box::new(text))));
}

fn clipped(zone: Zone, area: &ShapePolySet) -> Vec<Zone> {
    let mut outline = zone_outline_poly_set(&zone);
    let mut outside = outline.clone();
    outside.boolean_subtract(area);
    if outside.area() <= SMALLEST_PIECE {
        return vec![zone];
    }
    outline.boolean_intersection(area);
    file_poly(&outline)
        .into_iter()
        .enumerate()
        .map(|(index, polygon)| {
            let mut piece = zone.clone();
            if index > 0 {
                piece.uuid = Kiid::random();
            }
            let mut shape = ShapePolySet::new();
            for (ring, chain) in polygon.iter().enumerate() {
                let chain = crate::pcb::shape_geom::geom_chain(chain);
                if ring == 0 {
                    shape.add_outline(&chain);
                } else {
                    shape.add_hole(&chain, 0);
                }
            }
            piece.outline = polygon;
            for fill in piece.fills.values_mut() {
                let mut own = ZoneFill::default();
                for (at, chain) in fill.outlines.iter().enumerate() {
                    if chain.points.first().is_some_and(|&point| shape.collide_point(point, mm_to_iu(0.01), None, None)) {
                        if fill.islands.contains(&at) {
                            own.islands.insert(own.outlines.len());
                        }
                        own.outlines.push(chain.clone());
                    }
                }
                *fill = own;
            }
            piece
        })
        .collect()
}

fn push(board: &mut Board, item: BoardItem) {
    match item {
        BoardItem::Footprint(footprint) => board.footprints.push(Shared::new(footprint)),
        BoardItem::Drawing(drawing) => board.drawings.push(drawing),
        BoardItem::Track(track) => board.tracks.push(track),
        BoardItem::Zone(zone) => board.zones.push(zone.into()),
        BoardItem::Point(point) => board.points.push(point),
        BoardItem::Group(group) => board.groups.push(group),
        BoardItem::Generator(generator) => board.generators.push(generator),
    }
}

fn parsed(board: &mut Board, text: &str) -> Result<Vec<BoardItem>, FabError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let (items, nets) = pcb_item::parse_text(board, text).map_err(|error| FabError::Invalid(format!("a copied item cannot be read back: {error}")))?;
    board.nets = nets;
    Ok(items)
}

fn instance(target: &mut Board, source: &Source, placement: &Placement, number: usize, clearance: i32, dropped: &mut Vec<String>) -> Result<(), FabError> {
    let board = source.board;
    let nets: Vec<String> = board.nets.iter().map(|net| renamed(net, number)).collect();
    let area = placement.turn.back_rect(&placement.bbox);
    let mut lost = Vec::new();
    let text: String = kept(board, &area, &mut lost).into_iter().map(|item| pcb_item::write_item_with_nets(board, &nets, item)).collect();
    if number == 1 || !dropped.iter().any(|known| known.starts_with(&format!("{}:", source.name))) {
        dropped.extend(lost.into_iter().map(|what| format!("{}: {what}", source.name)));
    }
    let mut items = parsed(target, &text)?;
    let mut ids: HashMap<Kiid, Kiid> = HashMap::new();
    for item in &mut items {
        let old = item.as_ref().uuid();
        if let BoardItem::Footprint(footprint) = item {
            own_footprint(footprint, number);
        }
        reset_uuids(item);
        ids.insert(old, item.as_ref().uuid());
    }
    let mut copper = placement.outline.clone();
    copper.deflate(clearance, CornerStrategy::RoundAllCorners, target.design.max_error);
    let max_error = target.design.max_error;
    for mut item in items {
        if let Some(members) = item.members_mut() {
            *members = members.iter().filter_map(|member| ids.get(member).copied()).collect();
        }
        if placement.turn.quarters % 4 != 0 {
            rotate_item(&mut item, V2::ZERO, EdaAngle(placement.turn.degrees()), max_error);
        }
        pcb_item::move_item(&mut item, placement.turn.delta);
        match item {
            BoardItem::Zone(zone) if !zone.is_teardrop_area() => {
                let area = if zone.is_rule_area { &placement.outline } else { &copper };
                for piece in clipped(zone, area) {
                    push(target, BoardItem::Zone(piece));
                }
            }
            other => push(target, other),
        }
    }
    Ok(())
}

fn classes(project: &ProjectFile) -> Vec<Value> {
    project.get("net_settings.classes").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn named(class: &Value) -> &str {
    class.get("name").and_then(Value::as_str).unwrap_or_default()
}

fn alike(a: &Value, b: &Value) -> bool {
    let bare = |class: &Value| {
        let mut class = class.clone();
        if let Some(members) = class.as_object_mut() {
            members.remove("name");
            members.remove("priority");
        }
        class
    };
    bare(a) == bare(b)
}

fn merged(sources: &[Source], plan: &Plan, notes: &mut Vec<String>) -> Result<ProjectFile, FabError> {
    let empty = || ProjectFile::parse("{}").map_err(|error| FabError::Invalid(error.to_string()));
    let mut project = match sources[0].project {
        Some(project) => project.clone(),
        None => empty()?,
    };
    let mut table = classes(&project);
    let mut aliases: Vec<BTreeMap<String, String>> = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let mut names = BTreeMap::new();
        let Some(own) = source.project.filter(|_| index > 0) else {
            aliases.push(names);
            continue;
        };
        for class in classes(own) {
            let name = named(&class).to_string();
            let present = table.iter().find(|known| named(known) == name);
            match present {
                Some(known) if alike(known, &class) => {}
                None if name != DEFAULT => table.push(class),
                None => {}
                Some(_) => {
                    let alias = format!("{name}_{}", source.name);
                    let mut copy = class.clone();
                    copy["name"] = json!(alias);
                    notes.push(format!("net class {name} of {} differs from the panel's; it is kept as {alias}", source.name));
                    table.push(copy);
                    names.insert(name, alias);
                }
            }
        }
        aliases.push(names);
    }
    let mut assignments = project.get("net_settings.netclass_assignments").and_then(Value::as_object).cloned().unwrap_or_default();
    let settings: Vec<NetSettings> = sources.iter().map(|source| NetSettings::load(source.project, &source.board.legacy)).collect();
    for (index, placement) in plan.placements.iter().enumerate() {
        let source = &sources[placement.source];
        let alias = &aliases[placement.source];
        for net in source.board.nets.iter().filter(|net| !net.is_empty()) {
            let effective = settings[placement.source].effective_net_class(net);
            let mut wanted: Vec<String> = effective.constituent_names().iter().filter(|name| name.as_str() != DEFAULT).map(|name| alias.get(name).unwrap_or(name).clone()).collect();
            if wanted.is_empty() {
                wanted.extend(alias.get(DEFAULT).cloned());
            }
            if !wanted.is_empty() {
                assignments.insert(renamed(net, index + 1), json!(wanted));
            }
        }
    }
    if !table.is_empty() {
        project.set("net_settings.classes", Value::Array(table));
    }
    project.set("net_settings.netclass_patterns", json!([]));
    if !assignments.is_empty() {
        project.set("net_settings.netclass_assignments", Value::Object(assignments));
    }
    project.set("board.design_settings.drc_exclusions", json!([]));
    Ok(project)
}

pub fn build(sources: &[Source], spec: &Spec, plan: &Plan, beside: &Path) -> Result<Panel, FabError> {
    if plan.placements.iter().any(|placement| placement.source >= sources.len()) {
        return invalid("the plan belongs to other boards");
    }
    let mut notes = Vec::new();
    let mut dropped = Vec::new();
    let mut project = merged(sources, plan, &mut notes)?;
    let mut board = blank(sources[0].board);
    for source in &sources[1..] {
        board.enabled_layers = board.enabled_layers.or(source.board.enabled_layers);
        for (name, file) in &source.board.embedded_files {
            board.embedded_files.entry(name.clone()).or_insert_with(|| file.clone());
        }
        for (name, value) in &source.board.properties {
            board.properties.entry(name.clone()).or_insert_with(|| value.clone());
        }
        if source.board.design.board_thickness != board.design.board_thickness {
            notes.push(format!("{} is {} mm thick and the panel is {} mm", source.name, f64::from(source.board.design.board_thickness) / 1e6, f64::from(board.design.board_thickness) / 1e6));
        }
    }
    board.properties.insert("KELVIN_PANEL".to_string(), format!("{} boards", plan.placements.len()));
    board.design.aux_origin = V2::new(plan.panel.left(), plan.panel.bottom());
    for (index, placement) in plan.placements.iter().enumerate() {
        instance(&mut board, &sources[placement.source], placement, index + 1, plan.clearance, &mut dropped)?;
    }
    let text = [features::edges(&plan.material), features::footprints(plan, spec), features::scores(&plan.scores)].concat();
    for item in parsed(&mut board, &text)? {
        push(&mut board, item);
    }
    if spec.separation == Separation::Tabs && !plan.tabs.is_empty() && !board.zones.is_empty() {
        let report = crate::pcb::zone_fill::fill_zones_with_project(&mut board, beside, &project);
        if let Some(message) = report.rules_refusal("the zones around the mouse bite holes were not refilled") {
            return Err(FabError::Invalid(message));
        }
        notes.push("copper zones are refilled around the mouse bite holes".to_string());
        notes.extend(report.refused.into_iter().map(crate::pcb::zone_fill::refused_zone_warning));
    }
    if !plan.scores.is_empty() {
        notes.push("V-score lines are drawn on User.Comments: send that layer to the fab with the Gerbers".to_string());
    }
    let rules = super::rules::carry(sources, plan, &board, &mut project, beside, &mut notes)?;
    Ok(Panel { board, project, rules, dropped, notes })
}
