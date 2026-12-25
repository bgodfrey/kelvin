use std::sync::Arc;

use serde::Serialize;

use crate::core::Engine;
use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::drc::describe::track_length;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::drawing_bbox;
use crate::pcb::layer::{B_CU, EDGE_CUTS, F_CU, Lset};
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::Shape;
use crate::pcb::track::BoardTrack;
use crate::sch::connectivity::netclass::NetClasses;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::check::Totals;
use super::error::{AxError, Fault};
use super::find::{Cell, copper_layers, hull};
use super::names::{Names, id_of, item_name, pad_label, shown_net};
use super::{Hint, mm, sch_mm};

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub project: String,
    pub revision: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unsaved: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checked_library_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardFacts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schematic: Option<SchematicFacts>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub load_errors: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_shown: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub created: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent: Option<Intent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent_problem: Option<String>,
    #[serde(skip)]
    pub next: Vec<Hint>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Intent {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fab: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rails: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub critical_nets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub high_speed_nets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locked_parts: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardFacts {
    pub file: String,
    pub outline_mm: Option<[f64; 4]>,
    pub size_mm: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_cm2: Option<f64>,
    pub thickness_mm: f64,
    pub copper: Vec<String>,
    pub parts: usize,
    pub front: usize,
    pub back: usize,
    pub nets: usize,
    pub tracks: usize,
    pub vias: usize,
    pub zones: usize,
    pub refs: String,
    pub unrouted: usize,
    pub drc: Status,
    pub pours: Vec<PourRow>,
    pub classes: Vec<ClassRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PourRow {
    pub net: String,
    pub layers: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClassRow {
    pub name: String,
    pub track: f64,
    pub clearance: f64,
    pub via: String,
    pub pair: String,
}

fn pours(board: &Board) -> Vec<PourRow> {
    let mut rows: Vec<PourRow> = Vec::new();
    for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && !zone.is_teardrop_area() && zone.is_on_copper_layer()) {
        let layers = copper_layers(board, zone.layers.seq()).join("+");
        let net = shown_net(board.net_name(zone.net)).into_owned();
        match rows.iter_mut().find(|row| row.net == net && row.layers == layers) {
            Some(row) => row.count += 1,
            None => rows.push(PourRow { net, layers, count: 1 }),
        }
    }
    rows
}

fn classes(engine: &Engine, board: &Board) -> Vec<ClassRow> {
    let settings = crate::pcb::net_settings::NetSettings::load(engine.project.as_ref().map(|project| &project.file), &board.legacy);
    let row = |class: &crate::pcb::netclass::NetClass| {
        let size = |value: i32| mm(value.into());
        let mut class = class.clone();
        class.add_missing_defaults(&settings.default_net_class);
        ClassRow {
            name: class.name(),
            track: size(class.track_width.get()),
            clearance: size(class.clearance.get()),
            via: format!("{}/{}", size(class.via_diameter.get()), size(class.via_drill.get())),
            pair: if class.diff_pair_width.get() > 0 && class.diff_pair_gap.get() > 0 { format!("{}/{}", size(class.diff_pair_width.get()), size(class.diff_pair_gap.get())) } else { String::new() },
        }
    };
    std::iter::once(&settings.default_net_class).chain(settings.net_classes.values()).map(row).collect()
}

fn reference_ranges(board: &Board) -> String {
    let mut ranges: std::collections::BTreeMap<String, (u64, u64)> = std::collections::BTreeMap::new();
    for footprint in &board.footprints {
        let reference = footprint.reference();
        let digits = reference.len() - reference.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (prefix, number) = reference.split_at(reference.len() - digits);
        if let (false, Ok(number)) = (prefix.is_empty() || prefix.starts_with('#'), number.parse::<u64>()) {
            let range = ranges.entry(prefix.to_owned()).or_insert((number, number));
            range.0 = range.0.min(number);
            range.1 = range.1.max(number);
        }
    }
    ranges.into_iter().map(|(prefix, (low, high))| if low == high { format!("{prefix}{low}") } else { format!("{prefix}{low}-{high}") }).collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Serialize)]
pub struct SchematicFacts {
    pub symbols: usize,
    pub erc: Status,
    pub sheets: Vec<SheetRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SheetRow {
    pub page: String,
    pub path: String,
    pub symbols: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Status {
    Known(Totals),
    Unknown(String),
}

fn status(totals: Option<std::sync::Arc<Totals>>, revision: u64) -> Status {
    match totals {
        Some(totals) => Status::Known((*totals).clone()),
        None => Status::Unknown(format!("not run at revision {revision}")),
    }
}

pub fn summary(engine: &Engine, names: &Names) -> Summary {
    let design = engine.design();
    let revision = engine.revision();
    let cache = engine.ax_cache();
    let board = design.board.as_ref().map(|(path, board)| {
        let copper = board.enabled_layers.and(Lset::all_cu()).cu_stack();
        let outline = drawn_outline(board);
        let (mut tracks, mut vias) = (0, 0);
        for track in &board.tracks {
            match track {
                BoardTrack::Track(_) => tracks += 1,
                BoardTrack::Via(_) => vias += 1,
            }
        }
        BoardFacts {
            file: path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            outline_mm: outline.map(|o| [mm(o.left().into()), mm(o.top().into()), mm(o.right().into()), mm(o.bottom().into())]),
            size_mm: outline.map(|o| [mm(o.width()), mm(o.height())]),
            area_cm2: drawn_area_cm2(board),
            thickness_mm: mm(board.design.board_thickness.into()),
            copper: copper.into_iter().map(|layer| layer.standard_name()).collect(),
            parts: board.footprints.len(),
            front: board.footprints.iter().filter(|footprint| footprint.layer == F_CU).count(),
            back: board.footprints.iter().filter(|footprint| footprint.layer == B_CU).count(),
            nets: board.nets.iter().skip(1).filter(|name| !name.is_empty()).count(),
            tracks,
            vias,
            zones: board.zones.len(),
            pours: pours(board),
            classes: classes(engine, board),
            refs: reference_ranges(board),
            unrouted: design.connectivity().map_or(0, |connectivity| connectivity.unconnected_count(false)),
            drc: status(cache.held(engine.drafting(), |verdicts| verdicts.drc.peek(revision)), revision),
        }
    });
    let schematic = design.schematic.as_ref().map(|schematic| {
        let sheets: Vec<SheetRow> = schematic
            .hierarchy
            .iter()
            .enumerate()
            .map(|(index, path)| SheetRow {
                page: path.page_number.clone(),
                path: names.sheet(index).to_owned(),
                symbols: schematic.screens[path.screen].screen.items.iter().filter(|item| matches!(item, SchItem::Symbol(symbol) if !is_power(symbol))).count(),
            })
            .collect();
        SchematicFacts { symbols: sheets.iter().map(|sheet| sheet.symbols).sum(), sheets, erc: status(cache.held(engine.drafting(), |verdicts| verdicts.erc.peek(revision)), revision) }
    });
    let mut next = Vec::new();
    if let Some(board) = &board {
        if matches!(board.drc, Status::Unknown(_)) {
            next.push(Hint::new("check", "run DRC on the whole board"));
        }
        if board.unrouted > 0 {
            next.push(Hint::new("find", "list the nets with unrouted connections").arg("kind", "net").arg("fields", serde_json::json!(["net", "unrouted"])));
        }
        if schematic.as_ref().is_some_and(|schematic| matches!(schematic.erc, Status::Unknown(_))) {
            next.push(Hint::new("check", "run ERC").arg("erc", true));
        }
        if let Some(largest) = largest_part(engine, names) {
            next.push(Hint::new("summary", "look at one part, pad or net").arg("of", largest));
        }
        next.push(Hint::new("render", "see the board"));
    } else if schematic.is_some() {
        next.push(Hint::new("check", "run ERC").arg("erc", true));
        next.push(Hint::new("find", "list the symbols").arg("kind", "symbol"));
    }
    Summary {
        project: engine.project.as_ref().map_or_else(|| design.dir.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()), |project| project.name.clone()),
        revision,
        unsaved: unsaved(engine),
        checked_library_files: engine.checked_library_files().unwrap_or_default(),
        board,
        schematic,
        load_errors: engine.load_errors(),
        not_shown: engine.unread_notices(),
        created: Vec::new(),
        intent: None,
        intent_problem: None,
        next,
    }
}

fn unsaved(engine: &Engine) -> Vec<String> {
    let design = engine.design();
    let file_name = |path: std::path::PathBuf| path.file_name().map(|name| name.to_string_lossy().into_owned());
    let project = engine.project_modified().then(|| engine.project.as_ref().and_then(|project| file_name(project.path.clone())).unwrap_or_else(|| "project.kicad_pro".to_owned()));
    let rules = engine.drc_rules_modified().then(|| design.drc_rules_file().and_then(file_name).unwrap_or_else(|| "rules.kicad_dru".to_owned()));
    engine.modified().iter().map(|&doc| design.name(doc)).chain(project).chain(rules).collect()
}

fn largest_part(engine: &Engine, names: &Names) -> Option<String> {
    let (_, board) = engine.design().board.as_ref()?;
    let boxes = names.part_boxes(board);
    let index = (0..board.footprints.len()).filter(|&k| !names.is_duplicate(board.footprints[k].reference())).max_by_key(|&k| boxes[k].width() * boxes[k].height())?;
    Some(board.footprints[index].reference().to_owned())
}

fn is_power(symbol: &crate::sch::symbol::Symbol) -> bool {
    symbol.fields.iter().any(|field| field.id == FieldId::Reference && field.text.text.starts_with('#'))
}

pub fn outline(board: &Board) -> Option<Box2I> {
    outline_box(board, |_| 0)
}

fn drawn_area_cm2(board: &Board) -> Option<f64> {
    let (closed, outlines) = board_polygon_outlines(board, false);
    closed.then(|| (outlines.area() / 1e10).round() / 1e4).filter(|area| *area > 0.0)
}

fn drawn_outline(board: &Board) -> Option<Box2I> {
    outline_box(board, |shape| shape.base.width() / 2)
}

fn outline_box(board: &Board, stroke: impl Fn(&Shape) -> i32) -> Option<Box2I> {
    let footprint_edges = board.footprints.iter().flat_map(|footprint| footprint.drawings.iter().map(move |drawing| (Some(&**footprint), drawing)));
    let edges = board.drawings.iter().map(|drawing| (None, drawing)).chain(footprint_edges).filter(|(_, drawing)| drawing.layer() == EDGE_CUTS);
    hull(edges.filter_map(|(footprint, drawing)| match drawing {
        Drawing::Shape(shape) => drawing_bbox(board, footprint, drawing).map(|bbox| bbox.inflated_by(-stroke(shape))),
        _ => None,
    }))
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Inspected {
    Part(PartFacts),
    Pad(PadFacts),
    Net(NetFacts),
    Symbol(SymbolFacts),
    Item(ItemFacts),
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemFacts {
    pub item: String,
    pub id: String,
    pub net: String,
    pub box_mm: [f64; 4],
}

#[derive(Debug, Clone, Serialize)]
pub struct PartFacts {
    pub part: String,
    pub id: String,
    pub value: String,
    pub footprint: String,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub side: String,
    pub dnp: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub pads: Vec<PadRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PadRow {
    pub pad: String,
    pub net: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PadFacts {
    pub pad: String,
    pub net: String,
    pub x: f64,
    pub y: f64,
    pub shape: String,
    pub size_mm: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drill_mm: Option<f64>,
    pub layers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetFacts {
    pub net: String,
    pub class: String,
    pub unrouted: usize,
    pub tracks: usize,
    pub vias: usize,
    pub length_mm: f64,
    pub pads: Vec<PadRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymbolFacts {
    pub symbol: String,
    pub value: String,
    pub lib: String,
    pub sheet: String,
    pub x: f64,
    pub y: f64,
}

pub(super) struct NetStats {
    pads: Vec<usize>,
    tracks: Vec<usize>,
    vias: Vec<usize>,
    length: Vec<f64>,
    unrouted: Vec<usize>,
    classes: Option<Arc<NetClasses>>,
    with_class: bool,
}

impl NetStats {
    pub(super) fn new(engine: &Engine, names: &Names, board: &Board, fields: &[&str]) -> Self {
        let count = board.nets.len();
        let size = |field| if fields.contains(&field) { count } else { 0 };
        let with_class = fields.contains(&"class");
        let classes = engine.project.as_ref().filter(|_| with_class).map(|project| names.net_classes(&project.file.net_settings()));
        let mut stats = Self {
            pads: vec![0; size("pads")],
            tracks: vec![0; size("tracks")],
            vias: vec![0; size("vias")],
            length: vec![0.0; size("length")],
            unrouted: vec![0; size("unrouted")],
            classes,
            with_class,
        };
        if !stats.pads.is_empty() {
            for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
                if let Some(n) = stats.pads.get_mut(pad.net as usize) {
                    *n += 1;
                }
            }
        }
        if !stats.tracks.is_empty() || !stats.vias.is_empty() || !stats.length.is_empty() {
            for track in &board.tracks {
                match track {
                    BoardTrack::Track(segment) => {
                        if let Some(n) = stats.tracks.get_mut(segment.net as usize) {
                            *n += 1;
                        }
                        if let Some(length) = stats.length.get_mut(segment.net as usize) {
                            *length += track_length(segment);
                        }
                    }
                    BoardTrack::Via(via) => {
                        if let Some(n) = stats.vias.get_mut(via.net as usize) {
                            *n += 1;
                        }
                    }
                }
            }
        }
        if !stats.unrouted.is_empty() {
            for edge in engine.design().connectivity().map(|connectivity| connectivity.unconnected_edges()).unwrap_or_default() {
                if let Some(n) = stats.unrouted.get_mut(edge.net as usize) {
                    *n += 1;
                }
            }
        }
        stats
    }

    fn class(&self, name: &str) -> String {
        self.classes.as_ref().map_or_else(|| "Default".to_owned(), |classes| classes.effective_name(name))
    }

    pub(super) fn append(&self, board: &Board, code: usize, row: &mut Vec<(&'static str, Cell)>) {
        for (key, counts) in [("pads", &self.pads), ("unrouted", &self.unrouted), ("tracks", &self.tracks), ("vias", &self.vias)] {
            if let Some(&count) = counts.get(code) {
                row.push((key, Cell::Count(count)));
            }
        }
        if self.with_class {
            row.push(("class", Cell::Text(self.class(board.net_name(code as i32)))));
        }
        if let Some(length) = self.length.get(code) {
            row.push(("length", Cell::Number(mm(length.round() as i64))));
        }
    }
}

pub fn inspect(engine: &Engine, names: &Names, target: &str) -> Result<(Inspected, Vec<Hint>), AxError> {
    let target = &*names.dotted(target);
    let design = engine.design();
    let Some((_, board)) = &design.board else {
        return inspect_symbol(engine, names, target);
    };
    if names.is_part(target) {
        let footprint = &board.footprints[names.part(target)? as usize];
        let reference = footprint.reference();
        let pads = (0..footprint.pads.len())
            .map(|index| {
                let pad = &footprint.pads[index];
                PadRow { pad: pad_label(footprint, index), net: shown_net(board.net_name(pad.net)).into_owned(), x: mm(pad.pos.x.into()), y: mm(pad.pos.y.into()) }
            })
            .collect();
        let sheet = names.symbols(reference).ok().and_then(|symbols| symbols.first()).map(|symbol| names.sheet(symbol.sheet).to_owned());
        let facts = PartFacts {
            part: reference.to_owned(),
            id: footprint.uuid.to_string(),
            value: footprint.value().to_owned(),
            footprint: footprint.fpid.format(),
            x: mm(footprint.pos.x.into()),
            y: mm(footprint.pos.y.into()),
            rot: footprint.orient.degrees(),
            side: if footprint.layer == B_CU { "back" } else { "front" }.to_owned(),
            dnp: footprint.is_dnp(),
            sheet,
            pads,
        };
        let name = if names.is_duplicate(reference) { format!("id:{}", footprint.uuid) } else { reference.to_owned() };
        let next = vec![
            Hint::new("find", "the parts around it").arg("near", name.as_str()).arg("radius", 3),
            Hint::new("check", "DRC around it").arg("parts", serde_json::json!([name])),
            Hint::new("render", "see it").arg("focus", name.as_str()),
        ];
        return Ok((Inspected::Part(facts), next));
    }
    if names.is_net(target) {
        let code = names.net(target)?;
        let stats = NetStats::new(engine, names, board, &["class", "tracks", "vias", "length", "unrouted"]);
        let slot = code as usize;
        let mut pads = Vec::new();
        let net = shown_net(board.net_name(code)).into_owned();
        for footprint in &board.footprints {
            for (index, pad) in footprint.pads.iter().enumerate().filter(|(_, pad)| pad.net == code) {
                pads.push(PadRow { pad: pad_label(footprint, index), net: net.clone(), x: mm(pad.pos.x.into()), y: mm(pad.pos.y.into()) });
            }
        }
        let facts = NetFacts {
            net: net.clone(),
            class: stats.class(board.net_name(code)),
            unrouted: stats.unrouted[slot],
            tracks: stats.tracks[slot],
            vias: stats.vias[slot],
            length_mm: mm(stats.length[slot].round() as i64),
            pads,
        };
        let next = vec![Hint::new("render", "see the net").arg("focus", net.as_str()), Hint::new("find", "its tracks").arg("kind", "track").arg("net", net.as_str())];
        return Ok((Inspected::Net(facts), next));
    }
    if target.contains('.') && names.is_part(target.rsplit_once('.').map_or("", |(reference, _)| reference)) {
        let (footprint, pads) = names.pads(board, target)?;
        return Ok(pad_facts(board, footprint as usize, pads[0] as usize, target));
    }
    if names.is_symbol(target) {
        return inspect_symbol(engine, names, target);
    }
    if let Some(item) = super::handles::lookup(engine, target)?.or_else(|| id_of(target)).and_then(|uuid| engine.board_item(&uuid)) {
        if let crate::pcb::expr::item::ItemId::Pad { footprint, pad } = item {
            let label = pad_label(&board.footprints[footprint as usize], pad as usize);
            let alone = names.pads(board, &label).is_ok_and(|(found, pads)| found == footprint && pads == [pad]);
            return Ok(pad_facts(board, footprint as usize, pad as usize, if alone { &label } else { target }));
        }
        let bbox = engine.ax().item_box(item).unwrap_or_default();
        let net = match item {
            crate::pcb::expr::item::ItemId::Track(index) => shown_net(board.net_name(super::find::net_of(&board.tracks[index as usize]))).into_owned(),
            crate::pcb::expr::item::ItemId::Zone(index) => shown_net(board.net_name(board.zones[index as usize].net)).into_owned(),
            _ => String::new(),
        };
        let facts = ItemFacts { item: item_name(board, item), id: item.uuid(board).to_string(), net, box_mm: [mm(bbox.left().into()), mm(bbox.top().into()), mm(bbox.right().into()), mm(bbox.bottom().into())] };
        let next = vec![Hint::new("find", "what is close to it").arg("near", target).arg("radius", 1), Hint::new("render", "see it").arg("focus", target)];
        return Ok((Inspected::Item(facts), next));
    }
    Err(AxError::new(Fault::NotFound, Some(target), "no part, pad, net, symbol or item id has this name", "find lists the parts and the nets")
        .then(Hint::new("find", "the parts").arg("kind", "part"))
        .then(Hint::new("find", "the nets").arg("kind", "net")))
}

fn pad_facts(board: &Board, footprint: usize, index: usize, near: &str) -> (Inspected, Vec<Hint>) {
    let footprint = &board.footprints[footprint];
    let pad = &footprint.pads[index];
    let layer = pad.padstack.layer_set.seq().find(|layer| layer.is_copper()).unwrap_or(F_CU);
    let size = pad.size(layer);
    let drill = pad.padstack.drill.size.x;
    let facts = PadFacts {
        pad: pad_label(footprint, index),
        net: shown_net(board.net_name(pad.net)).into_owned(),
        x: mm(pad.pos.x.into()),
        y: mm(pad.pos.y.into()),
        shape: shape_name(pad.shape(layer)).to_owned(),
        size_mm: [mm(size.x.into()), mm(size.y.into())],
        drill_mm: (drill > 0).then(|| mm(drill.into())),
        layers: copper_layers(board, pad.padstack.layer_set.seq()),
    };
    let next = vec![Hint::new("find", "what is close to the pad").arg("near", near).arg("radius", 1)];
    (Inspected::Pad(facts), next)
}

fn inspect_symbol(engine: &Engine, names: &Names, target: &str) -> Result<(Inspected, Vec<Hint>), AxError> {
    let schematic = engine.design().schematic.as_ref().ok_or_else(AxError::no_schematic)?;
    let at = &names.symbols(target)?[0];
    let SchItem::Symbol(symbol) = &schematic.screens[at.screen].screen.items[at.item] else { unreachable!("the index names a symbol") };
    let value = symbol.fields.iter().find(|field| field.id == FieldId::Value).map_or_else(String::new, |field| field.text.text.clone());
    let facts = SymbolFacts {
        symbol: target.to_owned(),
        value,
        lib: symbol.lib_id.format(),
        sheet: names.sheet(at.sheet).to_owned(),
        x: sch_mm(symbol.position.x.into()),
        y: sch_mm(symbol.position.y.into()),
    };
    Ok((Inspected::Symbol(facts), vec![Hint::new("check", "run ERC").arg("erc", true)]))
}

fn shape_name(shape: PadShape) -> &'static str {
    match shape {
        PadShape::Circle => "circle",
        PadShape::Rectangle => "rect",
        PadShape::Oval => "oval",
        PadShape::Trapezoid => "trapezoid",
        PadShape::RoundRect => "roundrect",
        PadShape::ChamferedRect => "chamfered rect",
        PadShape::Custom => "custom",
    }
}
