use std::collections::{BTreeMap, HashMap};

use kelvin_engine::core::Diff;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::text::Text;
use kelvin_engine::pcb::track::BoardTrack;

const LINES: usize = 12;

#[derive(Default)]
struct Tally(BTreeMap<(String, String), usize>);

impl Tally {
    fn add(&mut self, subject: impl Into<String>, what: Vec<&str>) {
        if !what.is_empty() {
            *self.0.entry((subject.into(), what.join(", "))).or_default() += 1;
        }
    }

    fn lines(self) -> Vec<String> {
        let mut rows: Vec<((String, String), usize)> = self.0.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let more = rows.len().saturating_sub(LINES);
        let mut lines: Vec<String> = rows.into_iter().take(LINES).map(|((subject, what), count)| format!("{subject}: {what} ({count})")).collect();
        if more > 0 {
            lines.push(format!("+{more} more kinds of change"));
        }
        lines
    }
}

fn named<'a>(pairs: &[(bool, &'a str)]) -> Vec<&'a str> {
    pairs.iter().filter(|(differs, _)| *differs).map(|(_, name)| *name).collect()
}

fn text_changes<'a>(was: &Text, now: &Text, placed: bool) -> Vec<&'a str> {
    named(&[
        (was.base.text != now.base.text, "text"),
        (was.base.size != now.base.size, "size"),
        (was.base.stroke_width != now.base.stroke_width, "thickness"),
        (placed && was.base.pos != now.base.pos, "position"),
        (placed && was.base.angle != now.base.angle, "angle"),
        (was.layer != now.layer, "layer"),
        (was.base.visible != now.base.visible, "visibility"),
        (was.base.bold != now.base.bold, "bold"),
        (was.base.italic != now.base.italic, "italic"),
        (was.base.font_name != now.base.font_name, "font"),
        ((was.base.h_align, was.base.v_align) != (now.base.h_align, now.base.v_align), "justification"),
        (was.knockout != now.knockout, "knockout"),
        (was.locked != now.locked, "locked"),
    ])
}

fn footprint(tally: &mut Tally, was: &Footprint, now: &Footprint) {
    let held = was.pos == now.pos && was.orient == now.orient && was.layer == now.layer;
    tally.add(
        "footprint",
        named(&[(was.pos != now.pos, "position"), (was.orient != now.orient, "orientation"), (was.layer != now.layer, "side"), (was.fpid != now.fpid, "library footprint"), (was.locked != now.locked, "locked"), (was.attributes != now.attributes, "attributes"), (was.models != now.models, "3D models")]),
    );
    for field in &now.fields {
        match was.fields.iter().find(|old| old.name() == field.name()) {
            Some(old) => tally.add(format!("footprint field {}", field.name()), text_changes(&old.text, &field.text, held)),
            None => tally.add(format!("footprint field {}", field.name()), vec!["added"]),
        }
    }
    for field in was.fields.iter().filter(|old| !now.fields.iter().any(|field| field.name() == old.name())) {
        tally.add(format!("footprint field {}", field.name()), vec!["removed"]);
    }
    if was.fpid != now.fpid {
        return;
    }
    let texts: HashMap<_, &Text> = was.drawings.iter().filter_map(|drawing| match drawing { Drawing::Text(text) => Some((text.uuid, &**text)), _ => None }).collect();
    for drawing in &now.drawings {
        if let Drawing::Text(text) = drawing
            && let Some(old) = texts.get(&text.uuid)
        {
            tally.add(format!("footprint text {:?}", text.base.text), text_changes(old, text, held));
        }
    }
    if held {
        let graphics = |footprint: &Footprint| footprint.drawings.iter().filter(|drawing| !matches!(drawing, Drawing::Text(_))).cloned().collect::<Vec<_>>();
        tally.add("footprint", named(&[(graphics(was) != graphics(now), "graphics")]));
        for pad in &now.pads {
            if let Some(old) = was.pads.iter().find(|old| old.uuid == pad.uuid) {
                tally.add("pad", named(&[(old.net != pad.net, "net"), (old.pos != pad.pos, "position"), (old.padstack != pad.padstack, "shape or drill")]));
            }
        }
    }
}

pub(crate) fn only_rules(diff: &Diff, was: &Board, now: &Board) -> bool {
    let kinds = |kind: &str| diff.modified.iter().any(|item| item.kind == kind);
    let unfilled = |board: &Board| board.zones.iter().map(|zone| { let mut zone = (**zone).clone(); zone.un_fill(); zone.fills.clear(); (zone.uuid, zone) }).collect::<HashMap<_, _>>();
    diff.added.is_empty() && diff.removed.is_empty() && kinds("drc_rules")
        && diff.modified.iter().all(|item| ["drc_rules", "zone"].contains(&item.kind))
        && unfilled(was) == unfilled(now)
}

pub(crate) fn properties(was: &Board, now: &Board) -> Vec<String> {
    let mut tally = Tally::default();
    let footprints: HashMap<_, &Footprint> = was.footprints.iter().map(|footprint| (footprint.uuid, &**footprint)).collect();
    for new in &now.footprints {
        if let Some(old) = footprints.get(&new.uuid)
            && **old != **new
        {
            footprint(&mut tally, old, new);
        }
    }
    let tracks: HashMap<_, &BoardTrack> = was.tracks.iter().map(|track| (track.uuid(), track)).collect();
    for track in &now.tracks {
        let Some(old) = tracks.get(&track.uuid()) else { continue };
        match (old, track) {
            (BoardTrack::Track(old), BoardTrack::Track(new)) => tally.add("track", named(&[(old.width != new.width, "width"), ((old.start, old.mid, old.end) != (new.start, new.mid, new.end), "ends"), (old.layer != new.layer, "layer"), (old.net != new.net, "net")])),
            (BoardTrack::Via(old), BoardTrack::Via(new)) => tally.add("via", named(&[(old.pos != new.pos, "position"), (old.padstack != new.padstack, "size or drill"), (old.net != new.net, "net")])),
            _ => {}
        }
    }
    let texts: HashMap<_, &Text> = was.drawings.iter().filter_map(|drawing| match drawing { Drawing::Text(text) => Some((text.uuid, &**text)), _ => None }).collect();
    for drawing in &now.drawings {
        if let Drawing::Text(text) = drawing
            && let Some(old) = texts.get(&text.uuid)
        {
            tally.add("board text", text_changes(old, text, true));
        }
    }
    let mut lines = Vec::new();
    let mut field = |name: &str, before: &str, after: &str| {
        if before != after {
            let shown = |value: &str| {
                let mut chars = value.chars();
                let mut text: String = chars.by_ref().take(96).collect();
                if chars.next().is_some() {
                    text.push('…');
                }
                text
            };
            lines.push(format!("{name}: {:?} -> {:?}", shown(before), shown(after)));
        }
    };
    let (a, b) = (&was.title_block, &now.title_block);
    field("title", &a.title, &b.title);
    field("revision", &a.revision, &b.revision);
    field("date", &a.date, &b.date);
    field("company", &a.company, &b.company);
    for (index, (before, after)) in a.comments.iter().zip(&b.comments).enumerate() {
        field(&format!("comment {}", index + 1), before, after);
    }
    lines.extend(tally.lines());
    lines
}
