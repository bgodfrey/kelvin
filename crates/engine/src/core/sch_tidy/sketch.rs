use std::collections::BTreeSet;

use crate::geom::V2;
use crate::sch::connectivity::items::is_point_on_segment;
use crate::sch::items::LineLayer;
use crate::sch::lib_symbol::PinType;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::GRID;
use super::nets::{power_lib, unit_name};
use super::sections::{Asked, Frame, Seat, Step};
use super::world::Pt;
use crate::core::design::{Design, DocId};
use crate::core::sch_create::{orientation, shown_reference};

fn turn(symbol: &Symbol) -> (i64, &'static str) {
    let mut probe = symbol.transform;
    ["", "y", "x"]
        .into_iter()
        .flat_map(|mirror| [0, 90, 180, 270].map(|angle| (angle, mirror)))
        .find(|&(angle, mirror)| {
            probe.set_orientation(orientation(angle, mirror));
            probe == symbol.transform
        })
        .unwrap_or((0, ""))
}

pub(super) fn read(design: &Design, doc: DocId, frame: &Frame, moved: &BTreeSet<&str>) -> Asked {
    let screen = design.screen(doc);
    let inside = |at: V2| (frame.low.x..=frame.high.x).contains(&at.x) && (frame.low.y..=frame.high.y).contains(&at.y);
    let cell = |at: V2| -> Pt { ((at.x - frame.low.x).div_euclid(GRID), (at.y - frame.low.y).div_euclid(GRID)) };
    let mut asked = Asked { title: frame.title.clone(), ..Asked::default() };
    let mut lines: Vec<(V2, V2)> = screen.items.iter().filter_map(|item| match item {
        SchItem::Line(line) if line.layer == LineLayer::Wire && inside(line.start) && inside(line.end) => Some((line.start, line.end)),
        _ => None,
    }).collect();
    let mut loose: Vec<V2> = Vec::new();
    for item in &screen.items {
        let SchItem::Symbol(symbol) = item else { continue };
        if !inside(symbol.position) {
            continue;
        }
        let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
        let pins = wires::symbol_pins(symbol, lib);
        if power_lib(screen, symbol).is_some() {
            if pins.first().is_some_and(|pin| pin.kind != PinType::PowerIn) {
                lines.retain(|(a, b)| !pins.iter().any(|pin| pin.position == *a || pin.position == *b));
            }
            continue;
        }
        let name = unit_name(&shown_reference(design, doc, symbol), lib.filter(|lib| lib.unit_count > 1).map(|_| symbol.unit));
        if moved.contains(name.as_str()) {
            loose.extend(pins.iter().map(|pin| pin.position));
            continue;
        }
        let (angle, mirror) = turn(symbol);
        asked.refs.push(name.clone());
        asked.seats.push(Seat { name, at: cell(symbol.position), angle, mirror: mirror.to_owned() });
    }
    while let Some(at) = loose.pop() {
        let (gone, held): (Vec<_>, Vec<_>) = lines.into_iter().partition(|(a, b)| is_point_on_segment(*a, *b, at));
        lines = held;
        for (a, b) in gone {
            loose.extend([a, b]);
            loose.extend(lines.iter().flat_map(|(c, d)| [*c, *d]).filter(|end| is_point_on_segment(a, b, *end)));
        }
    }
    asked.kept = lines.into_iter().map(|(a, b)| vec![Step::At(cell(a)), Step::At(cell(b))]).collect();
    asked
}

pub(super) fn adjusted(design: &Design, doc: DocId, frames: &[Frame], given: Vec<Asked>) -> Vec<Asked> {
    let moved: BTreeSet<&str> = given.iter().flat_map(|one| &one.refs).map(String::as_str).collect();
    let mut sections: Vec<Asked> = frames
        .iter()
        .map(|frame| {
            let mut held = read(design, doc, frame, &moved);
            held.moved = Some(Vec::new());
            if let Some(change) = given.iter().find(|one| one.title == frame.title) {
                held.refs.extend(change.refs.iter().cloned());
                held.seats.extend(change.seats.iter().cloned());
                held.wires.clone_from(&change.wires);
                held.moved = Some(change.refs.clone());
            }
            held
        })
        .filter(|held| !held.refs.is_empty())
        .collect();
    let added: Vec<Asked> = given.iter().filter(|one| !frames.iter().any(|frame| frame.title == one.title)).cloned().collect();
    sections.extend(added);
    sections
}
