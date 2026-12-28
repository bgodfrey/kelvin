use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::text_bbox;
use crate::sch::common::{Color, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::items::{Line, LineLayer};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape as Graphic, ShapeKind};
use crate::sch::text::Text;
use crate::font::text::pen_size_for_bold;

use super::layout::{self, Drawing, Given, NetKind, Role, Stop};
use super::nets::{Sheetwork, Turns};
use super::hues::{Hue, color};
use super::sketch;
use super::titles::job;
use super::world::{Pt, Rect};
use super::{GRID, PAPERS, cells_of_mm, point};
use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::core::design::{Design, DocId, Item};

const MARGIN: i32 = 12;
const GAP: i32 = 3;
const SIDE: i32 = 5;
const HEAD: i32 = 8;
const FOOT: i32 = 4;
const TITLE_SIZE: i32 = 20_000;
const NOTE_SIZE: i32 = 12_700;
const NOTE_WIDTH: usize = 58;
const FRAME_WIDTH: i32 = 1_500;
const TITLE_BLOCK: (i32, i32) = (122, 46);
const HEADING: i32 = 15_000;
const KEY_WIDTH: i32 = 5_000;
const KEY_NAMES: usize = 4;
const SMALL_CHIP: usize = 16;
const MOST_SORTED: usize = 16;
const NOTES: &str = "Notes";
const KEY: &str = "Wire colors";
const BUTTONS: &str = "Buttons";
const INDICATORS: &str = "Indicators";
const OTHER: &str = "Other parts";
const MOUNTING: &str = "Mounting";
const HUES: [(u8, u8, u8); 6] = [(178, 92, 24), (164, 62, 56), (38, 98, 146), (26, 122, 112), (104, 72, 148), (72, 118, 50)];
const SLATE: (u8, u8, u8) = (88, 100, 112);

#[derive(Debug, Clone)]
pub(super) struct Seat {
    pub name: String,
    pub at: Pt,
    pub angle: i64,
    pub mirror: String,
}

#[derive(Debug, Clone)]
pub(super) enum Step {
    Pin(String),
    At(Pt),
}

#[derive(Debug, Clone, Default)]
pub(super) struct Asked {
    pub title: String,
    pub refs: Vec<String>,
    pub seats: Vec<Seat>,
    pub wires: Vec<Vec<Step>>,
    pub kept: Vec<Vec<Step>>,
    pub moved: Option<Vec<String>>,
}

impl Asked {
    fn parse(value: &Value) -> Result<Asked, String> {
        let title = value["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).ok_or("a section has no title")?.to_owned();
        let Some(at) = value.get("at") else {
            let refs = strings(&value["refs"]).ok_or_else(|| format!("{title} has neither refs nor at"))?;
            return Ok(Asked { title, refs, ..Asked::default() });
        };
        let seat = |(name, spot): (&String, &Value)| {
            let bad = || format!("{title}: {name} is {spot}; give [x, y] in whole 1.27 mm steps, then degrees (0, 90, 180, 270) and a mirror axis (\"x\" or \"y\") when needed");
            let list = spot.as_array().filter(|list| (2..=4).contains(&list.len())).ok_or_else(bad)?;
            let at = cell(&list[..2]).ok_or_else(bad)?;
            let angle = list.get(2).map_or(Some(0), Value::as_i64).map(|angle| angle.rem_euclid(360)).filter(|angle| angle % 90 == 0).ok_or_else(bad)?;
            let mirror = list.get(3).map_or(Some(""), Value::as_str).filter(|axis| ["", "x", "y"].contains(axis)).ok_or_else(bad)?.to_owned();
            Ok::<Seat, String>(Seat { name: name.clone(), at, angle, mirror })
        };
        let seats = at.as_object().ok_or_else(|| format!("{title}: at is not an object such as {{\"U1\": [0, 0]}}"))?.iter().map(seat).collect::<Result<Vec<Seat>, String>>()?;
        let step = |value: &Value| value.as_str().map(|pin| Step::Pin(pin.to_owned())).or_else(|| value.as_array().filter(|list| list.len() == 2).and_then(|list| cell(list)).map(Step::At));
        let wires = match value.get("wires") {
            None | Some(Value::Null) => Vec::new(),
            Some(wires) => wires
                .as_array()
                .ok_or_else(|| format!("{title}: wires is not a list"))?
                .iter()
                .map(|wire| wire.as_array().and_then(|path| path.iter().map(step).collect::<Option<Vec<Step>>>()).filter(|path| path.len() > 1).ok_or_else(|| format!("{title}: the wire {wire} is not a path of two or more \"REF.PIN\" or [x, y]")))
                .collect::<Result<_, _>>()?,
        };
        Ok(Asked { title, refs: seats.iter().map(|seat| seat.name.clone()).collect(), seats, wires, kept: Vec::new(), moved: None })
    }

    fn given(&self, sheet: &Sheetwork, held: &[usize]) -> Given {
        let mut given = Given::default();
        for seat in &self.seats {
            match (0..sheet.parts.len()).find(|&part| sheet.answers(part, &seat.name)) {
                Some(part) if held.contains(&part) => given.seats.push((part, seat.at)),
                Some(_) => given.faults.push(format!("{} was drawn in another section, beside a net without a name", seat.name)),
                None => given.faults.push(format!("{} is not on the sheet", seat.name)),
            }
        }
        given.kept = self.kept.iter().map(|wire| wire.iter().filter_map(|step| if let Step::At(at) = step { Some(Stop::At(*at)) } else { None }).collect()).collect();
        given.moved = self.moved.as_ref().map(|names| {
            let parts = (0..sheet.parts.len()).filter(|&part| names.iter().any(|name| sheet.answers(part, name)));
            parts.flat_map(|part| sheet.parts[part].nets.iter().flatten().copied()).collect()
        });
        for wire in &self.wires {
            let stops: Result<Vec<Stop>, &str> = wire.iter().map(|step| match step {
                Step::At(at) => Ok(Stop::At(*at)),
                Step::Pin(name) => sheet.find_pin(name).map(|(part, pin)| Stop::Pin(part, pin)).ok_or(name.as_str()),
            }).collect();
            match stops {
                Ok(stops) => given.wires.push(stops),
                Err(name) => given.faults.push(format!("a wire was left out: no pin {name}")),
            }
        }
        given
    }
}

fn cell(list: &[Value]) -> Option<Pt> {
    let whole = |value: &Value| value.as_f64().filter(|number| number.fract() == 0.0 && number.abs() < 1000.0).map(|number| number as i32);
    Some((whole(&list[0])?, whole(&list[1])?))
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array().and_then(|list| list.iter().map(|one| one.as_str().map(str::to_owned)).collect())
}

#[derive(Debug, Clone, Default)]
pub(super) struct Wanted {
    sections: Vec<Asked>,
    pub notes: Vec<String>,
    old: Vec<Kiid>,
}

impl Wanted {
    pub(super) fn parse(sections: Option<&Value>, notes: Option<&Value>) -> Result<Option<Wanted>, CommandError> {
        let bad = |why: String| CommandError::argument("sections", why);
        let notes = match notes {
            None | Some(Value::Null) => Vec::new(),
            Some(value) => strings(value).ok_or_else(|| CommandError::argument("notes", "give a list of short texts".to_owned()))?,
        };
        let sections = match sections {
            None | Some(Value::Null) if notes.is_empty() => return Ok(None),
            None | Some(Value::Null) => Vec::new(),
            Some(value) if value == "auto" => Vec::new(),
            Some(value) => value
                .as_array()
                .ok_or_else(|| bad("give \"auto\" or a list such as [{\"title\": \"3.3 V supply\", \"refs\": [\"U2\", \"C1\"]}]".to_owned()))?
                .iter()
                .map(Asked::parse)
                .collect::<Result<_, _>>()
                .map_err(bad)?,
        };
        Ok(Some(Wanted { sections, notes, old: Vec::new() }))
    }

    pub(super) fn turns(&self) -> Turns {
        self.sections.iter().flat_map(|section| &section.seats).map(|seat| (seat.name.clone(), (seat.angle, seat.mirror.clone()))).collect()
    }

    pub(super) fn with_drawn(mut self, design: &Design, doc: DocId) -> Wanted {
        let (frames, notes) = drawn(design, doc);
        self.old = frames.iter().flat_map(|frame| [frame.shape, frame.text]).chain(notes.iter().map(|(id, _)| *id)).chain(key(design, doc)).collect();
        let given = std::mem::take(&mut self.sections);
        if given.iter().any(|one| !one.seats.is_empty() && frames.iter().any(|frame| frame.title == one.title)) {
            self.sections = sketch::adjusted(design, doc, &frames, given);
        } else {
            self.sections = given;
        }
        if self.sections.is_empty() {
            self.sections = frames.into_iter().map(|frame| Asked { title: frame.title, refs: frame.refs, ..Asked::default() }).collect();
        }
        if self.notes.is_empty() {
            self.notes = notes.into_iter().flat_map(|(_, held)| held).collect();
        }
        self
    }

    pub(super) fn redraw(design: &Design, doc: DocId) -> Option<Wanted> {
        Some(Wanted::default().with_drawn(design, doc)).filter(|wanted| !wanted.sections.is_empty())
    }
}

pub(super) struct Frame {
    shape: Kiid,
    text: Kiid,
    pub low: V2,
    pub high: V2,
    pub title: String,
    refs: Vec<String>,
}

fn drawn(design: &Design, doc: DocId) -> (Vec<Frame>, Vec<(Kiid, Vec<String>)>) {
    let items = &design.screen(doc).items;
    let texts: Vec<&Text> = items.iter().filter_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).collect();
    let frames = items
        .iter()
        .filter_map(|item| {
            let SchItem::Shape(shape) = item else { return None };
            if shape.kind != ShapeKind::Rectangle || shape.stroke.width != FRAME_WIDTH || shape.stroke.style != LineStyle::Dash {
                return None;
            }
            let (low, high) = (V2::new(shape.start.x.min(shape.end.x), shape.start.y.min(shape.end.y)), V2::new(shape.start.x.max(shape.end.x), shape.start.y.max(shape.end.y)));
            let text = texts.iter().find(|text| text.text.bold && text.text.pos == low + V2::new(2 * GRID, 2 * GRID))?;
            let refs = items
                .iter()
                .filter_map(|item| match item {
                    SchItem::Symbol(symbol) if (low.x..=high.x).contains(&symbol.position.x) && (low.y..=high.y).contains(&symbol.position.y) => Some(crate::core::sch_create::shown_reference(design, doc, symbol)),
                    _ => None,
                })
                .filter(|reference| !reference.starts_with('#'))
                .collect();
            Some(Frame { shape: shape.uuid, text: text.uuid, low, high, title: text.text.text.clone(), refs })
        })
        .collect();
    let mut notes = Vec::new();
    for heading in headings(&texts, NOTES) {
        notes.push((heading.uuid, Vec::new()));
        let Some(body) = texts.iter().find(|text| text.text.pos == heading.text.pos + V2::new(0, 3 * GRID)) else { continue };
        let mut lines: Vec<String> = Vec::new();
        for line in body.text.text.lines() {
            match (line.split_once(". ").filter(|(number, _)| number.parse::<u32>().is_ok()), lines.last_mut()) {
                (Some((_, note)), _) => lines.push(note.to_owned()),
                (None, Some(last)) => {
                    last.push(' ');
                    last.push_str(line.trim());
                }
                (None, None) => {}
            }
        }
        notes.push((body.uuid, lines));
    }
    (frames, notes)
}

fn headings<'a>(texts: &[&'a Text], words: &str) -> Vec<&'a Text> {
    texts.iter().copied().filter(|text| text.text.bold && text.text.size.x == HEADING && text.text.text == words).collect()
}

fn key(design: &Design, doc: DocId) -> Vec<Kiid> {
    let items = &design.screen(doc).items;
    let texts: Vec<&Text> = items.iter().filter_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).collect();
    let mut found = Vec::new();
    for heading in headings(&texts, KEY) {
        found.push(heading.uuid);
        for item in items {
            let SchItem::Line(line) = item else { continue };
            if line.layer == LineLayer::Notes && line.stroke.width == KEY_WIDTH && line.start.x == heading.text.pos.x {
                found.push(line.uuid);
                found.extend(texts.iter().filter(|text| text.text.pos == line.end + V2::new(2 * GRID, 0)).map(|text| text.uuid));
            }
        }
    }
    found
}

struct Section {
    title: String,
    parts: Vec<usize>,
    asked: Option<usize>,
}

fn sorted(sheet: &Sheetwork, wanted: &Wanted) -> Option<Vec<Section>> {
    let (parts, nets) = (&sheet.parts, &sheet.nets);
    let mut sections: Vec<Section> = wanted.sections.iter().enumerate().map(|(index, asked)| Section { title: asked.title.clone(), parts: Vec::new(), asked: Some(index) }).collect();
    let mut home: Vec<Option<usize>> = (0..parts.len())
        .map(|part| {
            let within = |want: &dyn Fn(&str) -> bool| wanted.sections.iter().position(|section| section.refs.iter().any(|one| want(one)));
            let reference = sheet.reference(part)?;
            within(&|one| one == sheet.unit_name(part)).or_else(|| within(&|one| one == reference))
        })
        .collect();
    let flags: Vec<usize> = (0..parts.len()).filter(|&part| sheet.reference(part).is_none()).collect();
    if wanted.sections.is_empty() {
        let pair = |part: usize| parts[part].role == Role::Small && parts[part].nets.len() == 2;
        for (words, starts, most) in [(BUTTONS, (0..parts.len()).filter(|&part| sheet.is_button(part)).collect::<Vec<_>>(), usize::MAX), (INDICATORS, (0..parts.len()).filter(|&part| sheet.is_led(part)).collect(), 2)] {
            if starts.is_empty() {
                continue;
            }
            sections.push(Section { title: words.to_owned(), parts: Vec::new(), asked: None });
            let index = sections.len() - 1;
            for part in starts {
                home[part] = Some(index);
                for net in parts[part].nets.iter().flatten().copied().filter(|&net| !nets[net].tagged) {
                    let held: Vec<usize> = (0..parts.len()).filter(|&other| parts[other].nets.contains(&Some(net))).collect();
                    if held.len() <= most {
                        held.into_iter().filter(|&other| pair(other)).for_each(|other| home[other] = Some(index));
                    }
                }
            }
        }
    }
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for part in 0..parts.len() {
        if home[part].is_some() || parts[part].role == Role::Small || flags.contains(&part) || parts[part].nets.iter().all(Option::is_none) {
            continue;
        }
        let reference = sheet.reference(part).unwrap_or_default().to_owned();
        let index = *named.entry(reference).or_insert_with(|| {
            sections.push(Section { title: job(sheet, part), parts: Vec::new(), asked: None });
            sections.len() - 1
        });
        home[part] = Some(index);
    }
    let pins = |net: usize| parts.iter().flat_map(|part| &part.nets).filter(|held| **held == Some(net)).count();
    let signals = |part: usize| parts[part].nets.iter().flatten().copied().filter(|&net| !nets[net].tagged).collect::<Vec<_>>();
    if wanted.sections.is_empty() {
        for part in 0..parts.len() {
            let crystal = sheet.is_crystal(part);
            if home[part].is_none() || !(crystal || parts[part].role == Role::Port && !sheet.is_input(part)) {
                continue;
            }
            let near = signals(part);
            let chips: Vec<usize> = (0..parts.len()).filter(|&other| other != part && !sheet.is_crystal(other) && parts[other].role == Role::Chip && parts[other].nets.iter().flatten().any(|net| near.contains(net))).collect();
            let homes: BTreeSet<Option<usize>> = chips.iter().map(|&chip| home[chip]).collect();
            if homes.len() == 1 && (crystal || chips.iter().map(|&chip| parts[chip].nets.len()).sum::<usize>() <= SMALL_CHIP) {
                home[part] = home[chips[0]];
            }
        }
    }
    loop {
        let next = (0..parts.len()).filter(|part| home[*part].is_none() && !flags.contains(part)).find_map(|part| {
            let mut near = signals(part);
            near.sort_by_key(|&net| (pins(net), net));
            near.iter().find_map(|net| (0..parts.len()).find_map(|other| home[other].filter(|_| parts[other].nets.contains(&Some(*net))))).map(|index| (part, index))
        });
        let Some((part, index)) = next else { break };
        home[part] = Some(index);
    }
    let mut waiting: Vec<usize> = (0..parts.len()).filter(|part| !flags.contains(part) && home[*part].is_none()).collect();
    let bulk = |part: usize| sheet.value(part).contains(['u', 'µ']) && !sheet.value(part).starts_with('0');
    waiting.sort_by_key(|&part| (!bulk(part), part));
    for part in waiting {
        let rails: Vec<usize> = parts[part].nets.iter().flatten().copied().filter(|&net| nets[net].kind == NetKind::Supply).collect();
        let on = |index: usize, role: Role| (0..parts.len()).filter(|&other| home[other] == Some(index) && parts[other].role == role && parts[other].nets.iter().flatten().any(|net| rails.contains(net))).collect::<Vec<_>>();
        let feeds = |index: usize| {
            (0..parts.len()).filter(|&other| home[other] == Some(index) && sheet.makes(other).is_some()).map(|other| if layout::is_feeder(&parts[other], nets) { 1 } else { 2 }).max()
        };
        home[part] = (0..sections.len()).filter(|&index| !on(index, Role::Chip).is_empty()).min_by_key(|&index| {
            let held = on(index, Role::Small).iter().filter(|&&other| !parts[other].series).count();
            let pins: usize = on(index, Role::Chip).iter().map(|&chip| parts[chip].nets.len()).sum();
            let need = match (feeds(index), held) {
                (Some(room), _) if held < room && bulk(part) => 0,
                (Some(_), _) => 1000 + held,
                (None, _) => 1 + 100 * held / pins,
            };
            (need, std::cmp::Reverse(pins), index)
        });
        if home[part].is_none() {
            let title = if parts[part].nets.iter().all(Option::is_none) { MOUNTING } else { OTHER };
            home[part] = Some(sections.iter().position(|section| section.title == title).unwrap_or_else(|| {
                sections.push(Section { title: title.to_owned(), parts: Vec::new(), asked: None });
                sections.len() - 1
            }));
        }
    }
    for &flag in &flags {
        let rail = parts[flag].nets[0];
        let on = |want: &dyn Fn(usize) -> bool| (0..parts.len()).find_map(|part| home[part].filter(|_| !flags.contains(&part) && parts[part].nets.contains(&rail) && want(part)));
        home[flag] = on(&|part| layout::is_feeder(&parts[part], nets)).or_else(|| on(&|part| parts[part].role == Role::Port)).or_else(|| on(&|_| true)).or(Some(0));
    }
    for (net, _) in nets.iter().enumerate().filter(|(_, net)| !net.named && !net.tagged) {
        let holders: Vec<usize> = (0..parts.len()).filter(|&part| parts[part].nets.contains(&Some(net))).collect();
        let target = holders.iter().copied().max_by_key(|&part| (parts[part].nets.len(), std::cmp::Reverse(part))).and_then(|part| home[part]);
        for part in holders {
            if home[part] != target {
                if parts[part].role != Role::Small {
                    return None;
                }
                home[part] = target;
            }
        }
    }
    for (part, index) in home.into_iter().enumerate() {
        sections[index?].parts.push(part);
    }
    if wanted.sections.is_empty() {
        let shared: BTreeSet<String> = sections.iter().enumerate().filter(|(at, one)| !one.parts.is_empty() && sections.iter().enumerate().any(|(other, held)| other != *at && !held.parts.is_empty() && held.title == one.title)).map(|(_, one)| one.title.clone()).collect();
        for (reference, index) in named.into_iter().filter(|(_, index)| shared.contains(&sections[*index].title)).collect::<Vec<_>>() {
            sections[index].title = format!("{} {reference}", sections[index].title);
        }
    }
    sections.retain(|section| !section.parts.is_empty());
    let last = |section: &Section| section.parts.iter().all(|&part| parts[part].nets.iter().all(Option::is_none));
    let place = |section: &Section| {
        let any = |want: &dyn Fn(usize) -> bool| section.parts.iter().any(|&part| want(part));
        if any(&|part| sheet.makes(part).is_some()) {
            1
        } else if any(&|part| parts[part].role == Role::Chip) {
            2
        } else if any(&|part| parts[part].role == Role::Port) {
            if any(&|part| sheet.is_input(part)) { 0 } else { 3 }
        } else {
            4
        }
    };
    if wanted.sections.is_empty() {
        sections.sort_by_key(place);
    }
    sections.sort_by_key(last);
    Some(sections)
}

fn size(rect: Rect) -> (i32, i32) {
    let (x0, y0) = (rect.x0.div_euclid(2), rect.y0.div_euclid(2));
    ((rect.x1 + 1).div_euclid(2) - x0, (rect.y1 + 1).div_euclid(2) - y0)
}

struct Block {
    title: Option<(String, Color)>,
    drawings: Vec<Drawing>,
    inner: (i32, i32),
    outer: (i32, i32),
}

fn shelved(mut drawings: Vec<Drawing>, across: i32) -> (Vec<Drawing>, (i32, i32)) {
    let (mut x, mut y, mut tall, mut wide) = (0, 0, 0, 0);
    for drawing in &mut drawings {
        let bounds = drawing.bounds.unwrap_or(Rect::point((0, 0)));
        let (w, h) = size(bounds);
        if x > 0 && x + w > across {
            y += tall + 4;
            (x, tall) = (0, 0);
        }
        drawing.shift((x - bounds.x0.div_euclid(2), y - bounds.y0.div_euclid(2)));
        wide = wide.max(x + w);
        tall = tall.max(h);
        x += w + 6;
    }
    (drawings, (wide, y + tall))
}

fn compact(drawings: Vec<Drawing>) -> (Vec<Drawing>, (i32, i32)) {
    let sizes: Vec<(i32, i32)> = drawings.iter().map(|drawing| size(drawing.bounds.unwrap_or(Rect::point((0, 0))))).collect();
    let mut tries: Vec<i32> = (0..sizes.len()).map(|last| sizes[..=last].iter().map(|(w, _)| w + 6).sum::<i32>()).collect();
    tries.push(sizes.iter().map(|(w, _)| *w).max().unwrap_or(0));
    tries
        .into_iter()
        .map(|across| shelved(drawings.clone(), across))
        .min_by_key(|(_, (w, h))| i64::from(w + 2 * SIDE) * i64::from(h + HEAD + FOOT) + i64::from((w - 2 * h).abs().max((h - w).max(0) * 2)) * 8)
        .unwrap_or_default()
}

const SLACKS: [i32; 3] = [0, 8, 16];

type Columns = Vec<Vec<usize>>;

struct Row {
    columns: Columns,
    wide: i32,
    tall: i32,
}

fn stacked(blocks: &[Block], members: &[usize], slack: i32) -> Row {
    let least = members.iter().map(|&index| blocks[index].outer.1).max().unwrap_or(0);
    let mut columns: Columns = Vec::new();
    let (mut held, mut tall) = (0, 0);
    for &index in members {
        let block = &blocks[index];
        match columns.last_mut() {
            Some(column) if held + GAP + block.outer.1 <= least + slack => {
                column.push(index);
                held += GAP + block.outer.1;
            }
            _ => {
                columns.push(vec![index]);
                held = block.outer.1;
            }
        }
        tall = tall.max(held);
    }
    let wide = columns.iter().map(|column| width_of(blocks, column) + GAP).sum::<i32>() - GAP;
    Row { columns, wide, tall }
}

fn width_of(blocks: &[Block], column: &[usize]) -> i32 {
    column.iter().map(|&index| blocks[index].outer.0).max().unwrap_or(0)
}

fn rows(blocks: &[Block], order: &[usize], width: i32, last: i32) -> Option<(Vec<Row>, i32)> {
    let mut best: Vec<Option<(i32, usize, i32)>> = vec![None; blocks.len() + 1];
    best[0] = Some((0, 0, 0));
    for end in 1..=blocks.len() {
        let room = if end == blocks.len() { last } else { width };
        for (from, slack) in (0..end).flat_map(|from| SLACKS.map(|slack| (from, slack))) {
            let row = stacked(blocks, &order[from..end], slack);
            if row.wide > room {
                continue;
            }
            if let Some((above, _, _)) = best[from] {
                let total = above + row.tall + GAP;
                if best[end].is_none_or(|(held, _, _)| total < held) {
                    best[end] = Some((total, from, slack));
                }
            }
        }
    }
    let height = best[blocks.len()]?.0 - GAP;
    let mut found = Vec::new();
    let mut end = blocks.len();
    while end > 0 {
        let (_, from, slack) = best[end]?;
        found.push(stacked(blocks, &order[from..end], slack));
        end = from;
    }
    found.reverse();
    Some((found, height))
}

struct Page {
    paper: usize,
    rows: Vec<Row>,
    last: i32,
    spare: i32,
}

fn laid(blocks: &[Block], order: &[usize], paper: usize) -> Option<Page> {
    let (_, width, height) = PAPERS[paper];
    let (across, down) = (cells_of_mm(width) - 2 * MARGIN, cells_of_mm(height) - 2 * MARGIN);
    let (beside, above) = (across - cells_of_mm(TITLE_BLOCK.0) + MARGIN / 2, down - cells_of_mm(TITLE_BLOCK.1) + MARGIN / 2);
    let clear = rows(blocks, order, across, across).map(|(rows, tall)| Page { paper, rows, last: across, spare: above - tall });
    if clear.as_ref().is_some_and(|page| page.spare >= 0) {
        return clear;
    }
    let short = rows(blocks, order, across, beside).and_then(|(rows, tall)| {
        let foot = rows.last()?.tall;
        Some(Page { paper, rows, last: beside, spare: (down - tall).min(above - (tall - foot - GAP)) })
    });
    clear.into_iter().chain(short).max_by_key(|page| page.spare)
}

fn page(blocks: &[Block]) -> Option<Page> {
    let written: Vec<usize> = (0..blocks.len()).collect();
    (0..PAPERS.len()).find_map(|paper| {
        let fits = |page: &Page| page.spare >= 0;
        let given = laid(blocks, &written, paper);
        if given.as_ref().is_some_and(fits) {
            return given;
        }
        let (width, height) = (cells_of_mm(PAPERS[paper].1) - 2 * MARGIN, cells_of_mm(PAPERS[paper].2) - 2 * MARGIN);
        if blocks.len() > MOST_SORTED || blocks.iter().map(|block| block.outer.0 * block.outer.1).sum::<i32>() > width * height {
            return None;
        }
        let mut tall = written.clone();
        tall.sort_by_key(|&index| std::cmp::Reverse(blocks[index].outer.1));
        [written.clone(), tall].into_iter().find_map(|mut order| {
            let mut best = laid(blocks, &order, paper)?;
            while best.spare < 0 {
                let next = (0..order.len()).flat_map(|from| (0..order.len()).map(move |to| (from, to))).filter(|(from, to)| from != to).filter_map(|(from, to)| {
                    let mut moved = order.clone();
                    let one = moved.remove(from);
                    moved.insert(to, one);
                    Some((laid(blocks, &moved, paper)?, moved))
                }).max_by_key(|(page, _)| page.spare)?;
                if next.0.spare <= best.spare {
                    return None;
                }
                (best, order) = next;
            }
            Some(best)
        })
    })
}

enum Panel {
    Notes(String),
    Key(Vec<(Color, String)>),
}

pub(super) struct Plan {
    pub paper: usize,
    pub drawings: Vec<Drawing>,
    pub titles: Vec<String>,
    pub look: Vec<String>,
    frames: Vec<(Rect, String, Color)>,
    panels: Vec<(Pt, Panel)>,
}

fn wrapped(notes: &[String]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        let mut line = format!("{}.", index + 1);
        for word in note.split_whitespace() {
            if line.chars().count() + word.chars().count() >= NOTE_WIDTH {
                lines.push(std::mem::replace(&mut line, "   ".to_owned()));
            }
            line.push(' ');
            line.push_str(word);
        }
        lines.push(line);
    }
    Some(lines.join("\n"))
}

fn note(at: V2, body: &str) -> Text {
    let mut text = Text::new(Kiid::random());
    text.text.text = body.to_owned();
    text.text.pos = at;
    text.text.size = V2::new(NOTE_SIZE, NOTE_SIZE);
    text.text.h_align = HAlign::Left;
    text.text.v_align = VAlign::Top;
    text.text.color = color(SLATE);
    text
}

fn title(at: V2, words: &str, hue: Color) -> Text {
    let mut text = note(at, words);
    text.text.size = V2::new(TITLE_SIZE, TITLE_SIZE);
    text.text.bold = true;
    text.text.thickness = pen_size_for_bold(TITLE_SIZE);
    text.text.color = hue;
    text
}

fn heading(at: V2, words: &str) -> Text {
    let mut text = title(at, words, color(SLATE));
    text.text.size = V2::new(HEADING, HEADING);
    text.text.thickness = pen_size_for_bold(HEADING);
    text
}

fn legend(sheet: &Sheetwork) -> Option<Panel> {
    let mut groups: Vec<(Hue, Vec<&str>)> = Vec::new();
    for (net, hue) in sheet.hues().into_iter().enumerate() {
        let Some(hue) = hue else { continue };
        match groups.iter_mut().find(|(held, _)| *held == hue) {
            Some((_, names)) => names.push(sheet.net_name(net)),
            None => groups.push((hue, vec![sheet.net_name(net)])),
        }
    }
    groups.sort_by_key(|(hue, _)| hue.group);
    let rows: Vec<(Color, String)> = groups
        .into_iter()
        .map(|(hue, names)| {
            let more = names.len().saturating_sub(KEY_NAMES);
            let list = names[..names.len() - more].join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() };
            (hue.color, hue.group.map_or(list.clone(), |group| format!("{group}: {list}")))
        })
        .collect();
    (rows.len() > 1).then_some(Panel::Key(rows))
}

impl Panel {
    fn size(&self) -> (i32, i32) {
        match self {
            Panel::Notes(body) => {
                let (w, h) = text_cells(&note(V2::ZERO, body));
                (w, h + 3)
            }
            Panel::Key(rows) => (rows.iter().map(|(_, words)| text_cells(&note(V2::ZERO, words)).0).max().unwrap_or(0) + 6, 2 * rows.len() as i32 + 3),
        }
    }

    fn draw(&self, commit: &mut Commit, doc: DocId, at: Pt) -> Result<(), CommandError> {
        let words = if matches!(self, Panel::Notes(_)) { NOTES } else { KEY };
        commit.add(doc, Item::Sch(SchItem::Text(heading(point(at), words))))?;
        match self {
            Panel::Notes(body) => commit.add(doc, Item::Sch(SchItem::Text(note(point((at.0, at.1 + 3)), body)))),
            Panel::Key(rows) => rows.iter().enumerate().try_for_each(|(index, (hue, words))| {
                let level = at.1 + 4 + 2 * index as i32;
                let line = Line { endings: Default::default(), layer: LineLayer::Notes, start: point((at.0, level)), end: point((at.0 + 4, level)), stroke: Stroke { width: KEY_WIDTH, style: LineStyle::Solid, color: *hue }, uuid: Kiid::random() };
                commit.add(doc, Item::Sch(SchItem::Line(line)))?;
                let mut text = note(point((at.0 + 6, level)), words);
                text.text.v_align = VAlign::Center;
                commit.add(doc, Item::Sch(SchItem::Text(text)))
            }),
        }
    }
}

fn text_cells(text: &Text) -> (i32, i32) {
    let bbox = text_bbox(&text.text, &text.text.text);
    let up = |length: i32| (length.abs() + GRID - 1).div_euclid(GRID);
    (up(bbox.right() - bbox.left()), up(bbox.bottom() - bbox.top()))
}

pub(super) fn plan(sheet: &Sheetwork, wanted: &Wanted) -> Option<Plan> {
    let sections = sorted(sheet, wanted)?;
    if sections.len() < 2 && wanted.sections.is_empty() {
        return None;
    }
    let mut nets = sheet.nets.clone();
    for (index, net) in nets.iter_mut().enumerate() {
        let homes: BTreeSet<usize> = sections.iter().enumerate().filter(|(_, section)| section.parts.iter().any(|&part| sheet.parts[part].nets.contains(&Some(index)))).map(|(home, _)| home).collect();
        net.crosses |= homes.len() > 1;
        net.named |= net.crosses;
    }
    let mut look = Vec::new();
    let mut blocks: Vec<Block> = sections
        .iter()
        .enumerate()
        .map(|(index, section)| {
            let plain = section.parts.iter().all(|&part| sheet.parts[part].nets.iter().all(Option::is_none));
            let hue = color(if plain { SLATE } else { HUES[index % HUES.len()] });
            let drawn = section.asked.map(|asked| &wanted.sections[asked]).filter(|asked| !asked.seats.is_empty());
            let drawings = match drawn {
                Some(asked) => {
                    let (drawings, faults) = layout::draw_given(sheet, &nets, &section.parts, &asked.given(sheet, &section.parts));
                    look.extend(faults.into_iter().map(|fault| format!("{}: {fault}", section.title)));
                    drawings
                }
                None => layout::draw_neat(&sheet.parts, &nets, &section.parts),
            };
            let (drawings, inner) = compact(drawings);
            let (head, _) = text_cells(&title(V2::ZERO, &section.title, hue));
            Block { title: Some((section.title.clone(), hue)), drawings, inner, outer: ((inner.0 + 2 * SIDE).max(head + 6), inner.1 + HEAD + FOOT) }
        })
        .collect();
    let framed_count = blocks.len();
    let mut panels: Vec<Option<Panel>> = Vec::new();
    for panel in wrapped(&wanted.notes).map(Panel::Notes).into_iter().chain(legend(sheet)) {
        let (w, h) = panel.size();
        blocks.push(Block { title: None, drawings: Vec::new(), inner: (w, h), outer: (w + 4, h + 4) });
        panels.push(Some(panel));
    }
    let page = page(&blocks)?;
    let across = cells_of_mm(PAPERS[page.paper].1) - 2 * MARGIN;
    let count = page.rows.len();
    let mut found = Plan { paper: page.paper, drawings: Vec::new(), titles: sections.into_iter().map(|section| section.title).collect(), look, frames: Vec::new(), panels: Vec::new() };
    let mut y = MARGIN;
    for (index, row) in page.rows.iter().enumerate() {
        let room = if index + 1 == count { page.last } else { across };
        let spare = if (room - row.wide) * 5 <= room * 2 { room - row.wide } else { 0 };
        let height = row.tall + (page.spare / count as i32).min(row.tall * 3 / 10);
        let framed: Vec<usize> = (0..row.columns.len()).filter(|&column| row.columns[column].iter().any(|&index| blocks[index].title.is_some())).collect();
        let mut x = MARGIN;
        for (column, members) in row.columns.iter().enumerate() {
            let share = |upto: usize| spare * upto as i32 / framed.len().max(1) as i32;
            let width = width_of(&blocks, members) + framed.iter().position(|&one| one == column).map_or(0, |place| share(place + 1) - share(place));
            let held: i32 = members.iter().map(|&index| blocks[index].outer.1 + GAP).sum::<i32>() - GAP;
            let mut top = y;
            for (place, &index) in members.iter().enumerate() {
                let extra = height - held;
                let tall = blocks[index].outer.1 + extra * (place as i32 + 1) / members.len() as i32 - extra * place as i32 / members.len() as i32;
                let block = &mut blocks[index];
                match block.title.take() {
                    Some((words, hue)) => {
                        let by = (x + (width - block.inner.0) / 2, top + HEAD + (tall - HEAD - FOOT - block.inner.1) / 2);
                        for mut drawing in std::mem::take(&mut block.drawings) {
                            drawing.shift(by);
                            found.drawings.push(drawing);
                        }
                        found.frames.push((Rect { x0: x, y0: top, x1: x + width, y1: top + tall }, words, hue));
                    }
                    None => found.panels.extend(panels[index - framed_count].take().map(|panel| ((x + 2, top + 2), panel))),
                }
                top += tall + GAP;
            }
            x += width + GAP;
        }
        y += height + GAP;
    }
    Some(found)
}

pub(super) fn seats(design: &Design, doc: DocId) -> Value {
    let (frames, _) = drawn(design, doc);
    let told = frames.iter().map(|frame| {
        let seats = sketch::read(design, doc, frame, &BTreeSet::new()).seats;
        let words: Vec<String> = seats.iter().map(|seat| match (seat.angle, seat.mirror.as_str()) {
            (0, "") => format!("{} {},{}", seat.name, seat.at.0, seat.at.1),
            (angle, "") => format!("{} {},{},{angle}", seat.name, seat.at.0, seat.at.1),
            (angle, mirror) => format!("{} {},{},{angle},{mirror}", seat.name, seat.at.0, seat.at.1),
        }).collect();
        (frame.title.clone(), Value::String(words.join(" ")))
    });
    Value::Object(told.collect())
}

pub(super) fn clear(commit: &mut Commit, doc: DocId, wanted: &Wanted) -> Result<(), CommandError> {
    wanted.old.iter().try_for_each(|id| commit.remove(doc, *id))
}

pub(super) fn frame(commit: &mut Commit, doc: DocId, plan: &Plan) -> Result<(), CommandError> {
    for (rect, words, hue) in &plan.frames {
        let mut shape = Graphic::new(ShapeKind::Rectangle, Kiid::random());
        shape.start = point((rect.x0, rect.y0));
        shape.end = point((rect.x1, rect.y1));
        shape.stroke = Stroke { width: FRAME_WIDTH, style: LineStyle::Dash, color: *hue };
        commit.add(doc, Item::Sch(SchItem::Shape(shape)))?;
        commit.add(doc, Item::Sch(SchItem::Text(title(point((rect.x0 + 2, rect.y0 + 2)), words, *hue))))?;
    }
    plan.panels.iter().try_for_each(|(at, panel)| panel.draw(commit, doc, *at))
}
