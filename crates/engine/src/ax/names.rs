use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use crate::core::{Design, Engine};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::footprint_bbox::{BoardVisibility, footprint_bbox as shown_footprint_bbox};
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox, text_bbox, track_bbox};
use crate::pcb::layer::{EDGE_CUTS, MARGIN, PcbLayerId};
use crate::pcb::track::BoardTrack;
use crate::project::project_file::NetSettings;
use crate::sch::Schematic;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::netclass::NetClasses;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::Hint;
use super::error::{AxError, Fault};

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolAt {
    pub uuid: Kiid,
    pub sheet: usize,
    pub screen: usize,
    pub item: usize,
}

#[derive(Debug, Default)]
pub struct Names {
    parts: HashMap<String, Vec<u32>>,
    part_ids: HashMap<Kiid, u32>,
    placed: Vec<(Kiid, V2, String)>,
    symbols: HashMap<String, Vec<SymbolAt>>,
    doubled_symbols: HashSet<String>,
    nets: HashMap<String, i32>,
    net_aliases: HashMap<String, Option<i32>>,
    net_classes: OnceLock<(NetSettings, Arc<NetClasses>)>,
    sheets: Vec<String>,
    part_boxes: OnceLock<Vec<Box2I>>,
    whole_boxes: OnceLock<Vec<Box2I>>,
    track_boxes: OnceLock<Vec<Box2I>>,
}

#[derive(Debug, Clone)]
pub(super) struct Boxes {
    pub(super) parts: Vec<Box2I>,
    pub(super) wholes: Vec<Box2I>,
    pub(super) tracks: Vec<Box2I>,
}

pub(super) fn lone_box(board: &Board, item: ItemId) -> Option<Box2I> {
    let max_error = board.design.max_error;
    let outline = |drawing: &Drawing| drawing.layer() == EDGE_CUTS || drawing.layer() == MARGIN;
    match item {
        ItemId::Footprint(index) => Some(part_box(board, &board.footprints[index as usize])),
        ItemId::Pad { footprint, pad } => Some(pad_bbox(&board.footprints[footprint as usize].pads[pad as usize], max_error)),
        ItemId::Field { footprint, field } => {
            let footprint = &board.footprints[footprint as usize];
            Some(text_bbox(board, Some(footprint), &footprint.fields[field as usize].text))
        }
        ItemId::FpDrawing { footprint, drawing } => {
            let footprint = &board.footprints[footprint as usize];
            let drawing = &footprint.drawings[drawing as usize];
            if outline(drawing) { None } else { drawing_bbox(board, Some(footprint), drawing) }
        }
        ItemId::Track(index) => Some(track_bbox(board, &board.tracks[index as usize])),
        ItemId::Drawing(index) => {
            let drawing = &board.drawings[index as usize];
            if outline(drawing) { None } else { drawing_bbox(board, None, drawing) }
        }
        _ => None,
    }
}

pub(super) fn part_box(board: &Board, footprint: &Footprint) -> Box2I {
    footprint_bbox(board, footprint, false).unwrap_or_else(|| Box2I::by_corners(footprint.pos, footprint.pos))
}

pub(super) fn whole_box(board: &Board, footprint: &Footprint) -> Box2I {
    shown_footprint_bbox(board, &BoardVisibility::default(), footprint, true)
}

impl Boxes {
    pub(super) fn of(board: &Board) -> Boxes {
        Boxes {
            parts: board.footprints.iter().map(|footprint| part_box(board, footprint)).collect(),
            wholes: board.footprints.iter().map(|footprint| whole_box(board, footprint)).collect(),
            tracks: board.tracks.iter().map(|track| track_bbox(board, track)).collect(),
        }
    }

    pub(super) fn patched(&self, board: &Board, footprints: &[usize], tracks: &[usize]) -> Boxes {
        let mut boxes = self.clone();
        for &index in footprints {
            boxes.parts[index] = part_box(board, &board.footprints[index]);
            boxes.wholes[index] = whole_box(board, &board.footprints[index]);
        }
        for &index in tracks {
            boxes.tracks[index] = track_bbox(board, &board.tracks[index]);
        }
        boxes
    }
}

pub fn id_of(text: &str) -> Option<Kiid> {
    match text.strip_prefix("id:") {
        Some(id) => Kiid::parse(id.trim()),
        None => Some(text).filter(|text| text.len() == 36 && text.matches('-').count() == 4).and_then(Kiid::parse),
    }
}

impl Names {
    pub(super) fn net_classes(&self, settings: &NetSettings) -> Arc<NetClasses> {
        let build = || Arc::new(NetClasses::new(settings, Default::default()));
        if settings.netclass_patterns.is_empty() {
            return build();
        }
        let (cached, classes) = self.net_classes.get_or_init(|| (settings.clone(), build()));
        if cached == settings { Arc::clone(classes) } else { build() }
    }

    pub fn build(engine: &Engine) -> Names {
        Self::for_design(engine.design())
    }

    pub(crate) fn for_design(design: &Design) -> Names {
        let mut names = Names::default();
        if let Some((_, board)) = &design.board {
            for (index, footprint) in board.footprints.iter().enumerate() {
                names.parts.entry(footprint.reference().to_owned()).or_default().push(index as u32);
                names.part_ids.insert(footprint.uuid, index as u32);
                names.placed.push((footprint.uuid, footprint.pos, footprint.sheetname.clone()));
            }
            for (code, net) in board.nets.iter().enumerate().skip(1) {
                names.nets.entry(net.clone()).or_insert(code as i32);
            }
            for (code, net) in board.nets.iter().enumerate().skip(1) {
                let shown = unescape_string(net);
                if shown != *net && !names.nets.contains_key(&shown) {
                    names.net_aliases.entry(shown).and_modify(|held| *held = None).or_insert(Some(code as i32));
                }
            }
        }
        if let Some(schematic) = &design.schematic {
            names.sheets = sheet_names(schematic);
            let mut units = HashSet::new();
            for (sheet, path) in schematic.hierarchy.iter().enumerate() {
                for (item, entry) in schematic.screens[path.screen].screen.items.iter().enumerate() {
                    let SchItem::Symbol(symbol) = entry else { continue };
                    let reference = match symbol.instance(&path.path) {
                        Some(instance) => instance.reference.clone(),
                        None => symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or_else(String::new, |field| field.text.text.clone()),
                    };
                    if !units.insert((reference.clone(), symbol.unit)) {
                        names.doubled_symbols.insert(reference.clone());
                    }
                    names.symbols.entry(reference).or_default().push(SymbolAt { uuid: symbol.uuid, sheet, screen: path.screen, item });
                }
            }
        }
        names
    }

    pub fn dotted<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, str> {
        if ["id:", "pcb:", "sch:", "#"].iter().any(|prefix| text.starts_with(prefix)) || self.is_part(text) || self.is_symbol(text) {
            return std::borrow::Cow::Borrowed(text);
        }
        match text.rsplit_once(':') {
            Some((reference, pin)) if !pin.is_empty() && (self.is_part(reference) || self.is_symbol(reference)) => std::borrow::Cow::Owned(format!("{reference}.{pin}")),
            _ => std::borrow::Cow::Borrowed(text),
        }
    }

    pub fn part_count(&self) -> usize {
        self.parts.values().map(Vec::len).sum()
    }

    pub fn sheet(&self, index: usize) -> &str {
        &self.sheets[index]
    }

    pub fn sheet_called(&self, name: &str) -> Option<usize> {
        let wanted = format!("/{}/", name.trim_matches('/')).replace("//", "/").to_lowercase();
        let known = |fits: &dyn Fn(&str) -> bool| self.sheets.iter().position(|sheet| fits(&sheet.to_lowercase()));
        known(&|sheet| sheet == wanted).or_else(|| known(&|sheet| sheet.ends_with(&wanted)))
    }

    pub fn sheets(&self) -> &[String] {
        &self.sheets
    }

    pub fn part(&self, reference: &str) -> Result<u32, AxError> {
        if let Some(uuid) = id_of(reference) {
            return self.part_ids.get(&uuid).copied().ok_or_else(|| AxError::new(Fault::NotFound, Some(reference), "no footprint on the board has this id", "find lists the ids of the parts").then(Hint::new("find", "the parts with their ids").arg("kind", "part").arg("fields", serde_json::json!(["ref", "id"]))));
        }
        match self.parts.get(reference).map(Vec::as_slice) {
            Some([index]) => Ok(*index),
            Some(many) => {
                let listed: Vec<String> = many
                    .iter()
                    .map(|&index| &self.placed[index as usize])
                    .map(|(uuid, at, sheet)| {
                        let on = if sheet.is_empty() { String::new() } else { format!(" on sheet {sheet}") };
                        format!("id:{uuid} at {},{}{on}", super::mm(at.x.into()), super::mm(at.y.into()))
                    })
                    .collect();
                Err(AxError::new(
                    Fault::Ambiguous,
                    Some(reference),
                    format!("{} footprints have the reference {reference}: {}", many.len(), listed.join("; ")),
                    format!("pass one of them as id:UUID, such as {:?}, in place of the reference", format!("id:{}", self.placed[many[0] as usize].0)),
                )
                .choices(many.iter().map(|&index| format!("id:{}", self.placed[index as usize].0)).collect()))
            }
            None => Err(close(AxError::new(Fault::NotFound, Some(reference), "no footprint on the board has this reference", ""), "part", reference, self.parts.keys())),
        }
    }

    pub fn is_duplicate(&self, reference: &str) -> bool {
        self.parts.get(reference).is_some_and(|many| many.len() > 1)
    }

    pub fn is_doubled_symbol(&self, reference: &str) -> bool {
        self.doubled_symbols.contains(reference)
    }

    pub fn symbols(&self, reference: &str) -> Result<&[SymbolAt], AxError> {
        self.symbols.get(reference).map(Vec::as_slice).ok_or_else(|| {
            close(AxError::new(Fault::NotFound, Some(reference), "no symbol of the schematic has this reference", ""), "symbol", reference, self.symbols.keys())
        })
    }

    pub fn symbol_names(&self) -> impl Iterator<Item = &str> {
        self.symbols.keys().map(String::as_str)
    }

    pub fn net(&self, name: &str) -> Result<i32, AxError> {
        if let Some(&code) = self.nets.get(name) {
            return Ok(code);
        }
        match self.net_aliases.get(name) {
            Some(Some(code)) => Ok(*code),
            Some(None) => Err(AxError::new(Fault::Ambiguous, Some(name), "several nets show this name", "pass the name as the board writes it, as find lists it").then(Hint::new("find", "the nets as the board writes them").arg("kind", "net"))),
            None => Err(close(AxError::new(Fault::NotFound, Some(name), "the board has no net of this name", ""), "net", name, self.nets.keys())),
        }
    }

    pub fn is_part(&self, reference: &str) -> bool {
        match id_of(reference) {
            Some(uuid) => self.part_ids.contains_key(&uuid),
            None => self.parts.contains_key(reference),
        }
    }

    pub fn is_symbol(&self, reference: &str) -> bool {
        self.symbols.contains_key(reference)
    }

    pub fn is_net(&self, name: &str) -> bool {
        self.nets.contains_key(name) || self.net_aliases.contains_key(name)
    }

    pub fn part_boxes(&self, board: &Board) -> &[Box2I] {
        self.part_boxes.get_or_init(|| board.footprints.iter().map(|footprint| part_box(board, footprint)).collect())
    }

    pub fn track_boxes(&self, board: &Board) -> &[Box2I] {
        self.track_boxes.get_or_init(|| board.tracks.iter().map(|track| track_bbox(board, track)).collect())
    }

    pub fn whole_boxes(&self, board: &Board) -> &[Box2I] {
        self.whole_boxes.get_or_init(|| board.footprints.iter().map(|footprint| whole_box(board, footprint)).collect())
    }

    pub(super) fn seed_boxes(&self, boxes: &Boxes) {
        let _ = self.part_boxes.set(boxes.parts.clone());
        let _ = self.whole_boxes.set(boxes.wholes.clone());
        let _ = self.track_boxes.set(boxes.tracks.clone());
    }

    pub fn item_box(&self, board: &Board, item: ItemId) -> Option<Box2I> {
        match item {
            ItemId::Footprint(index) => Some(self.part_boxes(board)[index as usize]),
            _ => lone_box(board, item),
        }
    }

    pub fn pads(&self, board: &Board, name: &str) -> Result<(u32, Vec<u32>), AxError> {
        let Some((reference, number)) = name.rsplit_once('.').filter(|(reference, number)| !reference.is_empty() && !number.is_empty()) else {
            return Err(AxError::new(Fault::BadArgument, Some(name), "a pad is written REF.PAD, such as U3.14", "write the reference, a dot, and the pad number"));
        };
        let footprint = self.part(reference)?;
        let fp = &board.footprints[footprint as usize];
        let pads: Vec<u32> = match number.strip_prefix('#').and_then(|nth| nth.parse::<usize>().ok()) {
            Some(nth) => fp.pads.iter().enumerate().filter(|(_, pad)| pad.number.is_empty()).nth(nth.wrapping_sub(1)).map(|(index, _)| index as u32).into_iter().collect(),
            None => fp.pads.iter().enumerate().filter(|(_, pad)| pad.number == number).map(|(index, _)| index as u32).collect(),
        };
        if pads.is_empty() {
            let numbers: Vec<String> = (0..fp.pads.len()).map(|index| pad_label(fp, index)).map(|label| label.rsplit_once('.').map_or(label.clone(), |(_, number)| number.to_owned())).take(12).collect();
            return Err(AxError::new(Fault::NotFound, Some(name), format!("{reference} has no pad {number}"), format!("its pads include {}", numbers.join(", "))));
        }
        Ok((footprint, pads))
    }

    pub fn unknown(&self, name: &str) -> AxError {
        let near: Vec<&String> = similar(name, self.parts.keys()).into_iter().chain(similar(name, self.nets.keys())).collect();
        let error = AxError::new(Fault::NotFound, Some(name), "no part, pad, net or item id has this name", "");
        match near.as_slice() {
            [] => AxError { hint: "a pad is REF.PAD and any item takes id:UUID; find lists the parts and the nets".to_owned(), ..error }
                .then(Hint::new("find", "the parts").arg("kind", "part"))
                .then(Hint::new("find", "the nets").arg("kind", "net")),
            names => AxError { hint: format!("did you mean {}?", names.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")), ..error },
        }
    }
}

fn close<'a>(error: AxError, kind: &'static str, wanted: &str, known: impl Iterator<Item = &'a String>) -> AxError {
    match similar(wanted, known).as_slice() {
        [] => AxError { hint: format!("find lists the {kind}s"), ..error }.then(Hint::new("find", "lists them").arg("kind", kind)),
        names => AxError { hint: format!("did you mean {}?", names.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")), ..error },
    }
}

fn similar<'a>(wanted: &str, known: impl Iterator<Item = &'a String>) -> Vec<&'a String> {
    let lower = wanted.to_lowercase();
    let stem = lower.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut near: Vec<&String> = known
        .filter(|name| {
            let name = name.to_lowercase();
            name.contains(&lower) || (!stem.is_empty() && name.starts_with(stem) && name.len() <= lower.len() + 2) || lower.contains(&name) && name.len() > 2
        })
        .collect();
    near.sort_by_key(|a| natural(a));
    near.truncate(5);
    near
}

pub fn natural(text: &str) -> (String, u64, String) {
    let split = text.find(|c: char| c.is_ascii_digit()).unwrap_or(text.len());
    let (head, rest) = text.split_at(split);
    let digits_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let number = rest[..digits_end].parse().unwrap_or(0);
    (head.to_owned(), number, rest[digits_end..].to_owned())
}

fn sheet_names(schematic: &Schematic) -> Vec<String> {
    let screen_of: HashMap<&[Kiid], usize> = schematic.hierarchy.iter().map(|path| (path.path.0.as_slice(), path.screen)).collect();
    schematic
        .hierarchy
        .iter()
        .map(|path| {
            let steps = &path.path.0;
            let mut name = String::from("/");
            for len in 2..=steps.len() {
                let parent = screen_of.get(&steps[..len - 1]).copied();
                let sheet = parent.and_then(|screen| schematic.screens[screen].screen.sheets().find(|sheet| sheet.uuid == steps[len - 1]).map(|sheet| sheet.name().to_owned()));
                name.push_str(&sheet.unwrap_or_else(|| steps[len - 1].to_string()));
                name.push('/');
            }
            name
        })
        .collect()
}

pub fn layer(board: &Board, name: &str) -> Result<PcbLayerId, AxError> {
    crate::core::layer_by_name(board, name).filter(|layer| board.is_layer_enabled(*layer)).ok_or_else(|| {
        let copper: Vec<String> = board.enabled_layers.seq().filter(|layer| layer.is_copper()).map(|layer| board.layer_name(layer)).collect();
        AxError::new(Fault::NotFound, Some(name), "the board has no enabled layer of this name", format!("its copper layers are {}", copper.join(", ")))
    })
}

pub fn pad_label(footprint: &Footprint, index: usize) -> String {
    let number = &footprint.pads[index].number;
    if number.is_empty() {
        let nth = footprint.pads[..=index].iter().filter(|pad| pad.number.is_empty()).count();
        format!("{}.#{nth}", footprint.reference())
    } else {
        format!("{}.{number}", footprint.reference())
    }
}

pub fn item_name(board: &Board, item: ItemId) -> String {
    let footprint = |index: u32| board.footprints[index as usize].reference().to_owned();
    match item {
        ItemId::Footprint(index) => footprint(index),
        ItemId::Pad { footprint: f, pad } => pad_label(&board.footprints[f as usize], pad as usize),
        ItemId::Field { footprint: f, field } => format!("{} {}", footprint(f), board.footprints[f as usize].fields[field as usize].name().to_lowercase()),
        ItemId::FpDrawing { footprint: f, drawing } => format!("{} {}", footprint(f), drawing_name(board, &board.footprints[f as usize].drawings[drawing as usize])),
        ItemId::FpZone { footprint: f, .. } => format!("{} keepout", footprint(f)),
        ItemId::FpPoint { footprint: f, .. } | ItemId::FpGroup { footprint: f, .. } | ItemId::FpTableCell { footprint: f, .. } => footprint(f),
        ItemId::Track(index) => match &board.tracks[index as usize] {
            BoardTrack::Track(track) => format!("{} {} {}", if track.mid.is_some() { "arc" } else { "track" }, net_label(board, track.net), board.layer_name(track.layer)),
            BoardTrack::Via(via) => format!("via {}", net_label(board, via.net)),
        },
        ItemId::Zone(index) => {
            let zone = &board.zones[index as usize];
            let layers: Vec<String> = zone.layers.seq().take(2).map(|layer| board.layer_name(layer)).collect();
            let kind = if zone.is_rule_area { "rule area" } else { "zone" };
            match zone.name.is_empty() {
                true => format!("{kind} {} {}", net_label(board, zone.net), layers.join("+")),
                false => format!("{kind} {} {}", zone.name, layers.join("+")),
            }
        }
        ItemId::Drawing(index) => drawing_name(board, &board.drawings[index as usize]),
        ItemId::TableCell { .. } => "table cell".to_owned(),
        ItemId::Group(index) => format!("group {}", board.groups[index as usize].name),
        ItemId::Generator(_) => "tuning pattern".to_owned(),
        ItemId::Point(_) => "point".to_owned(),
    }
}

pub fn shown_net(name: &str) -> std::borrow::Cow<'_, str> {
    let shown = unescape_string(name);
    if shown == name { std::borrow::Cow::Borrowed(name) } else { std::borrow::Cow::Owned(shown) }
}

fn net_label(board: &Board, net: i32) -> String {
    match board.net_name(net) {
        "" => "no-net".to_owned(),
        name => shown_net(name).into_owned(),
    }
}

pub(crate) fn drawing_name(board: &Board, drawing: &Drawing) -> String {
    let layer = board.layer_name(drawing.layer());
    match drawing {
        Drawing::Shape(shape) => format!("{layer} {}", shape_name(shape.base.shape)),
        Drawing::Text(text) => format!("{layer} text {:?}", short(&text.base.text)),
        Drawing::TextBox(text_box) => format!("{layer} text box {:?}", short(&text_box.text.text)),
        Drawing::Dimension(_) => format!("{layer} dimension"),
        Drawing::Target(_) => format!("{layer} target"),
        Drawing::ReferenceImage(_) => "image".to_owned(),
        Drawing::Table(_) => format!("{layer} table"),
        Drawing::Barcode(_) => format!("{layer} barcode"),
    }
}

fn shape_name(shape: crate::pcb::shape::ShapeType) -> &'static str {
    use crate::pcb::shape::ShapeType;
    match shape {
        ShapeType::Segment => "line",
        ShapeType::Rectangle => "rectangle",
        ShapeType::Arc => "arc",
        ShapeType::Circle => "circle",
        ShapeType::Poly => "polygon",
        ShapeType::Bezier => "curve",
        ShapeType::Ellipse => "ellipse",
        ShapeType::EllipseArc => "elliptical arc",
    }
}

fn short(text: &str) -> String {
    match text.char_indices().nth(24) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

pub fn uuid_name(engine: &Engine, uuid: Kiid) -> String {
    let design = engine.design();
    match (engine.board_item(&uuid), &design.board) {
        (Some(item), Some((_, board))) => item_name(board, item),
        _ => sch_uuid_name(design, uuid),
    }
}

pub fn design_uuid_name(design: &Design, uuid: Kiid) -> String {
    if let Some((_, board)) = &design.board
        && let Some(item) = crate::pcb::expr::item::all_items(board).into_iter().find(|item| item.uuid(board) == uuid)
    {
        return item_name(board, item);
    }
    sch_uuid_name(design, uuid)
}

fn sch_uuid_name(design: &Design, uuid: Kiid) -> String {
    match &design.schematic {
        Some(schematic) => sch_name(schematic, uuid),
        None => uuid.to_string(),
    }
}

pub fn sch_instance_name(schematic: &Schematic, uuid: Kiid, page: &str) -> Option<String> {
    let path = schematic.hierarchy.iter().find(|path| path.path == crate::sch::common::KiidPath::parse(page))?;
    schematic.screens[path.screen].screen.items.iter().find_map(|item| sch_item_name(item, uuid, path))
}

pub fn sch_name(schematic: &Schematic, uuid: Kiid) -> String {
    for path in &schematic.hierarchy {
        for item in &schematic.screens[path.screen].screen.items {
            if let Some(name) = sch_item_name(item, uuid, path) {
                return name;
            }
        }
    }
    uuid.to_string()
}

pub fn sch_is_part_or_pin(schematic: &Schematic, uuid: Kiid) -> bool {
    schematic.hierarchy.iter().any(|path| {
        schematic.screens[path.screen].screen.items.iter().any(|item| match item {
            SchItem::Symbol(symbol) => symbol.uuid == uuid || symbol.pins.iter().any(|pin| pin.uuid == uuid),
            _ => false,
        })
    })
}

fn sch_item_name(item: &SchItem, uuid: Kiid, path: &crate::sch::hierarchy::SheetPath) -> Option<String> {
    let reference = |symbol: &crate::sch::symbol::Symbol| match symbol.instance(&path.path) {
        Some(instance) => instance.reference.clone(),
        None => symbol.fields.iter().find(|field| field.id == FieldId::Reference).map_or_else(String::new, |field| field.text.text.clone()),
    };
    match item {
        SchItem::Symbol(symbol) if symbol.uuid == uuid => Some(reference(symbol)),
        SchItem::Symbol(symbol) => symbol.pins.iter().find(|pin| pin.uuid == uuid).map(|pin| format!("{}.{}", reference(symbol), pin.number)),
        other if other.uuid() == uuid => Some(match other {
            SchItem::Label(label) => format!("label {}", label.text.text),
            other => crate::core::sch_item::kind(other).replace('_', " "),
        }),
        _ => None,
    }
}
