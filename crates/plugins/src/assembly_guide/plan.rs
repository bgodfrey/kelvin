use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::assembly::{
    LinkKind, Loaded, Pose, Role, Shape, Step, Thing,
    bom::{self, Row},
};
use kelvin_engine::fab::bundle::{digest, revision};

use super::{Table, wires};

pub(super) struct Operation {
    pub step: Step,
    pub parts: Table,
    pub links: Vec<String>,
    pub review: Option<String>,
    pub removed: bool,
}

pub(super) fn orientation(p: Pose) -> String {
    let [x, y, z] = p.at;
    let [a, b, c] = p.turn;
    if p.turn == [0.; 3] { format!("({x}, {y}, {z}) mm, top face up") } else { format!("({x}, {y}, {z}) mm, turns ({a}, {b}, {c}) deg") }
}

pub(super) fn lid(t: &Thing) -> bool {
    let name = format!("{} {}", t.id, t.name).to_lowercase();
    t.role == Role::Case && name.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "lid" | "cover" | "top"))
}

fn item(t: &Thing, lid: bool, lid_screw: bool) -> (u8, String, String) {
    let (rank, verb, note) = match t.role {
        Role::Case if lid => (90, "Close", "Keep wires clear of the seam."),
        Role::Case => (0, "Set down", "Face the inside up."),
        Role::Insert => (10, "Seat", "Align each insert with its boss."),
        Role::Standoff => (20, "Fit", "Seat each post squarely."),
        Role::Washer => (40, "Fit", "Centre the washers over the holes."),
        Role::Screw if lid_screw => (95, "Secure", "Tighten evenly around the lid."),
        Role::Screw => (45, "Secure", "Start all threads before tightening."),
        Role::Nut => (50, "Fit", "Hold the screw while tightening."),
        Role::Cable => (60, "Connect", "Match pin 1 at both ends before seating the cable."),
        Role::Battery => (80, "Fit", "Check polarity before connecting the battery."),
        Role::Label => (85, "Apply", "Check the reading direction."),
        Role::Other => (55, "Fit", ""),
    };
    let holes = t.holes.iter().map(ToString::to_string).collect::<Vec<_>>();
    let mut text = format!("{verb} {}. {note}", t.name);
    if let Some(Shape::Screw { thread, length, .. }) = t.shape {
        text = format!("Use M{thread} × {length} mm screws. {note}");
    }
    if matches!(t.role, Role::Screw | Role::Insert | Role::Nut | Role::Washer)
        && !t.places.is_empty()
        && t.places.iter().all(|p| p.turn_only([0., 0., 1.])[2] < -0.99)
    {
        text.push_str(" Fit from below.");
    }
    if !holes.is_empty() {
        text.push_str(&format!(" Use {}.", holes.join(", ")));
    }
    if !t.grips.is_empty() {
        text.push_str(&format!(" Engage {}.", t.grips.join(", ")));
    }
    (rank, format!("{verb} {}", t.id), text)
}

fn key(row: &Row) -> (String, String, String) {
    (row.name.clone(), row.note.clone(), row.number.clone())
}

pub(super) fn parts(rows: &[Row], compact: bool) -> Table {
    let mut table = Table::new(&["Part", "Maker / number", "Used at", "Each", "Total"]);
    for row in rows {
        let number = row.number.trim();
        let mut source = format!("{} {number}", row.maker).trim().to_string();
        if !row.note.is_empty() && (number.is_empty() || !compact || row.role.is_some()) {
            if source.is_empty() {
                source.clone_from(&row.note);
            } else {
                source.push_str(&format!(" ({})", row.note));
            }
        }
        table.rows.push(vec![row.name.clone(), source, row.used.join(", "), row.per_unit.to_string(), row.total.to_string()]);
    }
    if compact && table.rows.iter().all(|r| r[1].is_empty()) {
        table.header.remove(1);
        for row in &mut table.rows {
            row.remove(1);
        }
    } else {
        table.header[1] = "Number / details".into();
    }
    table
}

fn signature(id: &str, data: &impl serde::Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    Ok(format!("{id}#{}", &digest(&bytes)[..16]))
}

pub(super) fn build(product: &Loaded, units: u32, rows: &[Row]) -> Result<Vec<Operation>, String> {
    let a = &product.assembly;
    let mut planned = Vec::new();
    let mut remaining = BTreeMap::new();
    for row in rows {
        if row.per_unit.checked_mul(units) != Some(row.total) {
            return Err(format!("Check the quantity for {}.", row.name));
        }
        *remaining.entry(key(row)).or_insert(0i64) += i64::from(row.per_unit);
    }
    let lids: BTreeSet<_> = a.things.iter().filter(|t| lid(t)).map(|t| &t.id).collect();
    for board in &a.boards {
        let mut one = product.clone();
        one.boards.retain(|id, _| id == &board.id);
        one.assembly.boards = vec![board.clone()];
        one.assembly.things.clear();
        one.assembly.links.clear();
        let mut text = String::from("Lower the populated board into place, component side up.");
        if board.pose.turn != [0.; 3] {
            text = "Lower the populated board into place in the orientation shown.".into();
        }
        for o in a.openings.iter().filter(|o| o.part.board == board.id) {
            text.push_str(&format!(" Align {} with the {} opening.", o.part, format!("{:?}", o.face).to_lowercase()));
        }
        let parts = bom::rows(&one, units);
        let version = revision(&one.boards[&board.id].file).map_err(|e| e.to_string())?;
        let id = signature(&format!("board:{}", board.id), &(board, &text, version))?;
        planned.push((30, Step { id, title: format!("Place {}", board.id), text, shows: vec![board.id.clone()], edited: false }, parts, vec![]));
    }
    for t in &a.things {
        let mut one = product.clone();
        one.boards.clear();
        one.assembly.boards.clear();
        one.assembly.things = vec![t.clone()];
        one.assembly.links.clear();
        let (rank, title, mut text) = item(t, lids.contains(&t.id), t.grips.iter().any(|id| lids.contains(id)));
        if lid(t) {
            text = format!("Seat {}.", t.name);
            if !a.links.is_empty() {
                text.push_str(" Keep wires clear of the seam.");
            }
        }
        let links: Vec<_> = a.links.iter().filter(|l| l.thing.as_ref() == Some(&t.id)).collect();
        let model = match &t.shape {
            Some(Shape::Step { file }) => Some(digest(&std::fs::read(product.dir.join(file)).map_err(|e| format!("Check {file}: {e}"))?)),
            _ => None,
        };
        let route: Vec<_> = links.iter().flat_map(|l| l.pins.iter().flatten()).map(|pin| wires::endpoint(product, pin)).collect();
        let id = signature(&format!("item:{}", t.id), &(t, &links, model, route))?;
        let parts = bom::rows(&one, units);
        let count = t.quantity.map_or(t.places.len().max(1), |n| n as usize);
        let wires: usize = links.iter().filter(|l| l.kind == LinkKind::Wires).map(|l| l.pins.len()).sum();
        if wires > 0 {
            text = format!("With power off, connect each {}. Match the same line number at both ends.", t.name);
        }
        if wires > 0 && wires != count {
            return Err(format!("Check the parts list for {}. Found {wires} wire pairs but {count} wires.", t.id));
        }
        if count == 0 || count < t.places.len() || parts.iter().map(|p| p.per_unit as usize).sum::<usize>() != count {
            return Err(format!("Check the quantity and placements for {}.", t.id));
        }
        planned.push((rank, Step { id, title, text, shows: vec![t.id.clone()], edited: false }, parts, links.iter().map(|l| l.id.clone()).collect()));
    }
    for link in &a.links {
        if let Some(id) = &link.thing {
            if !a.things.iter().any(|t| t.id == *id) {
                return Err(format!("Add {id} to the parts list for {}.", link.id));
            }
            continue;
        }
        let text = "Align pin 1 on both connectors. Press straight in.";
        let shows = link.pins.iter().flatten().map(|pin| pin.part.board.clone()).collect::<BTreeSet<_>>().into_iter().collect();
        let step = Step {
            id: signature(&format!("link:{}", link.id), link)?,
            shows,
            title: format!("Connect {}", link.id),
            text: text.into(),
            edited: false,
        };
        planned.push((60, step, vec![], vec![link.id.clone()]));
    }
    let text = wires::test(product);
    planned.push((
        88,
        Step { id: signature("internal", &(&text, &a.links))?, title: "Check the boards".into(), text, ..Step::default() },
        vec![],
        vec![],
    ));
    planned.sort_by_key(|op| op.0);
    let text = "Check the external connectors and seams. Run the approved product test and record the observed response. Leave the unit off if the test procedure is missing.".to_string();
    planned.push((
        100,
        Step { id: signature("test", &(&text, &a.links))?, title: "Test the product".into(), text, ..Step::default() },
        vec![],
        vec![],
    ));
    let mut old: Vec<_> = a.steps.iter().filter(|s| s.edited).cloned().collect();
    let mut ops = Vec::new();
    for (_, mut step, used, links) in planned {
        for row in &used {
            *remaining.entry(key(row)).or_default() -= i64::from(row.per_unit);
        }
        let mut review = None;
        let base = step.id.rsplit_once('#').expect("generated id").0;
        if let Some(i) = old.iter().position(|s| {
            s.id == base || base.split_once(':').is_some_and(|(_, id)| id == s.id) || s.id.rsplit_once('#').is_some_and(|(id, _)| id == base)
        }) {
            let edit = old.remove(i);
            if edit.id != step.id {
                review = Some(format!("Review the edited step for {base}. Its parts or instructions changed."));
            }
            step.title = edit.title;
            step.text = edit.text;
            step.edited = true;
            step.id = edit.id;
        }
        ops.push(Operation { step, parts: parts(&used, true), links, review, removed: false });
    }
    for step in old {
        let review = Some(format!("Review the removed item in '{}'. Do not follow this step.", step.title));
        ops.insert(0, Operation { step, parts: parts(&[], true), links: vec![], review, removed: true });
    }
    if let Some((part, n)) = remaining.iter().find(|(_, n)| **n != 0) {
        return Err(format!("The steps and parts list differ by {n} for {part:?}. Check the assembly."));
    }
    Ok(ops)
}
