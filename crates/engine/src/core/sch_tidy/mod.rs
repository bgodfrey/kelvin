mod beside;
mod declutter;
mod fit;
mod guard;
mod hues;
mod layout;
mod nets;
mod sections;
mod shapes;
mod sketch;
mod titles;
mod world;

pub use self::declutter::crowded_texts;

use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};

use crate::drawing_sheet::{Clock, PageInfo, PageSizeType};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::items::{Junction, Line, LineLayer, NoConnect};
use crate::sch::label::Label;
use crate::sch::screen::SchItem;

use self::declutter::declutter;
use self::fit::{centre, fit_page, is_new_sheet};
use self::layout::Drawing;
use self::nets::Sheetwork;
use self::sections::Wanted;
use self::world::{Pt, Rect};
use super::{CommandError, Effect};
use super::args::{ArgDef, ArgKind, Args, schematic_document_for_commit};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_wire::clean_up;
use super::design::{DocId, Item};

pub(super) const SCHEMATIC_TIDY: CommandDef = CommandDef {
    name: "schematic.tidy",
    effects: &[Effect::ContactsLibraryServer],
    title: "Arrange and wire a schematic sheet",
    description: "Draws one sheet, or the named symbols on it, the way an engineer does: signals run left to right, \
                  parts stand beside the pins they serve, supplies and grounds are power symbols, near pins are joined \
                  by wires and far ones by labels, and capacitors between two rails stand in a row by their chip. Every \
                  pin keeps its net and every net its name, and the rules check gains no finding: groups that could \
                  not be drawn so are left as they were (kept_as_drawn says which), and the command refuses, \
                  changing nothing, when none could. With refs, only those symbols move and the rest of the sheet stays as it is. When the other \
                  symbols stay, the named ones go to free room near the pins they connect to, inside the drawing frame. \
                  Texts move below the circuit when the whole sheet is drawn, and a sheet without texts or drawings of its own ends centred on its page. With refs as an empty list, no part moves: only the labels and texts of the added items are spaced apart.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it; leave it out when the design has one."),
        ArgDef::new("refs", ArgKind::Json, "References of the symbols to arrange, such as [\"U1\", \"C3\"]. Left out: every symbol of the sheet."),
        ArgDef::new("added", ArgKind::Ids, "Ids of items the caller has just added for these symbols. Such labels on other pins may be drawn anew, and such symbols hide their footprint, datasheet and description fields."),
        ArgDef::new("sections", ArgKind::Json, "For a whole or new sheet: \"auto\", or titled groups in reading order such as [{\"title\": \"3.3 V supply\", \"refs\": [\"U2\", \"C1\"]}]. Each group is drawn in its own titled frame. A group may carry its own drawing in place of refs: at, such as {\"U2\": [0, 0], \"C1\": [-14, 4], \"R1\": [8, 0, 90]}, gives symbol origins in 1.27 mm steps with y down, then degrees counter-clockwise and a mirror axis; wires, such as [[\"C1.1\", [-14, -2], \"U2.3\"]], gives paths. What it leaves out is drawn for it, and look says what to correct. When the sheet already has a group of that title, at names only the parts to move and every other part and wire stays; the at of the answer has the present places."),
        ArgDef::new("notes", ArgKind::Json, "Up to a few short design notes to print as a numbered list beside the sections."),
    ],
    kicad_actions: &[],
    run: tidy,
};

pub(super) const GRID: i32 = 12700;

const PAPERS: [(PageSizeType, i32, i32); 5] = [
    (PageSizeType::A4, 297, 210),
    (PageSizeType::A3, 420, 297),
    (PageSizeType::A2, 594, 420),
    (PageSizeType::A1, 841, 594),
    (PageSizeType::A0, 1189, 841),
];

pub(super) fn point(cell: Pt) -> V2 {
    V2::new(cell.0 * GRID, cell.1 * GRID)
}

fn cells_of_mm(mm: i32) -> i32 {
    mm * 10_000 / GRID
}

fn pack(boxes: &[Rect], width: i32, height: i32, top: i32) -> (Vec<Pt>, bool) {
    let margin = cells_of_mm(15);
    let (mut x, mut y, mut tall, mut fits) = (margin, top.max(margin), 0, true);
    let size = |rect: &Rect| ((rect.x1 - rect.x0 + 1) / 2, (rect.y1 - rect.y0 + 1) / 2);
    let area: i32 = boxes.iter().map(|rect| (size(rect).0 + 8) * (size(rect).1 + 6)).sum();
    let widest = boxes.iter().map(|rect| size(rect).0).max().unwrap_or(0);
    let row = (area * 2).isqrt().max(widest);
    let mut spots = Vec::new();
    for rect in boxes {
        let (w, h) = size(rect);
        let blocked = |x: i32, y: i32| x + w > width - margin || (x + w > width - cells_of_mm(125) && y + h > height - cells_of_mm(48));
        if x > margin && (blocked(x, y) || x + w > margin + row) {
            x = margin;
            y += tall + 6;
            tall = 0;
        }
        fits &= !blocked(x, y) && y + h <= height - margin;
        spots.push((x - rect.x0.div_euclid(2), y - rect.y0.div_euclid(2)));
        x += w + if w < 16 { 4 } else { 8 };
        tall = tall.max(h);
    }
    (spots, fits)
}

fn packed(sheet: &Sheetwork, current: Option<usize>) -> (usize, Vec<Drawing>) {
    let mut drawings = layout::draw(&sheet.parts, &sheet.nets, &(0..sheet.parts.len()).collect::<Vec<_>>());
    let boxes: Vec<Rect> = drawings.iter().map(|drawing| drawing.bounds.unwrap_or(Rect::point((0, 0)))).collect();
    let mut chosen = (PAPERS.len() - 1, Vec::new());
    let top = sheet.fixed_bottom.map_or(0, |bottom| bottom.div_euclid(GRID) + 8);
    let first = sheet.fixed_bottom.and(current).unwrap_or(0);
    for index in first..PAPERS.len() {
        let (_, width, height) = PAPERS[index];
        let (spots, fits) = pack(&boxes, cells_of_mm(width), cells_of_mm(height), top);
        chosen = (index, spots);
        if fits {
            break;
        }
    }
    let (paper, spots) = chosen;
    for (drawing, spot) in drawings.iter_mut().zip(spots) {
        drawing.shift(spot);
    }
    (current.map_or(paper, |current| current.max(paper)), drawings)
}

fn tidy(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = schematic_document_for_commit(commit, args)?;
    let refs = match args.opt_json("refs") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_array()
                .and_then(|list| list.iter().map(|one| one.as_str().map(str::to_owned)).collect::<Option<BTreeSet<String>>>())
                .ok_or_else(|| CommandError::argument("refs", "give a list of references such as [\"U1\", \"C3\"]".to_owned()))?,
        ),
    };
    let added: BTreeSet<Kiid> = args.opt_ids("added").into_iter().flatten().copied().collect();
    let alone = BTreeSet::new();
    let alone_refs = BTreeSet::new();
    let new_sheet = is_new_sheet(commit.design(), doc, &added);
    let whole = refs.is_none();
    let wanted = if new_sheet || whole { Wanted::parse(args.opt_json("sections"), args.opt_json("notes"))?.map(|wanted| wanted.with_drawn(commit.design(), doc)).or_else(|| Wanted::redraw(commit.design(), doc)) } else { None };
    let mut unframed = (wanted.is_none() && args.opt_json("sections").is_some_and(|given| !given.is_null())).then(|| "sections are drawn on a new sheet or for the whole sheet, so leave refs out".to_owned());
    if let Some(wanted) = wanted {
        match guard::holds(commit, doc, |commit| draw_sections(commit, doc, &wanted, &added, new_sheet)) {
            Ok(report) => {
                commit.output(report);
                return Ok(());
            }
            Err(CommandError::Refused(why)) => unframed = Some(why),
            Err(error) => return Err(error),
        }
    }
    let mut report = guard::keep_what_holds(commit, doc, refs, |commit, refs, grow| draw(commit, doc, refs, if grow { &added } else { &alone }, grow), |commit| draw(commit, doc, Some(&alone_refs), &added, false).map(drop))?;
    if new_sheet {
        fit_page(commit, doc)?;
    }
    if new_sheet || whole {
        centre(commit, doc)?;
    }
    if let Some(why) = unframed {
        report["no_sections"] = json!(why);
    }
    commit.output(report);
    Ok(())
}

fn draw_sections(commit: &mut Commit, doc: DocId, wanted: &Wanted, added: &BTreeSet<Kiid>, new_sheet: bool) -> Result<Value, CommandError> {
    sections::clear(commit, doc, wanted)?;
    let sheet = Sheetwork::read(commit, doc, None, added, &wanted.turns())?;
    let plan = sections::plan(&sheet, wanted).ok_or_else(|| CommandError::Refused("the parts do not divide into sections".to_owned()))?;
    set_paper(commit, doc, plan.paper)?;
    if new_sheet {
        date(commit, doc)?;
    }
    let mut report = apply(commit, doc, &sheet, &plan.drawings, added, true)?;
    sections::frame(commit, doc, &plan)?;
    report["at"] = sections::seats(commit.design(), doc);
    report["sections"] = json!(plan.titles);
    if !plan.look.is_empty() {
        report["look"] = json!(plan.look);
    }
    Ok(report)
}

fn set_paper(commit: &mut Commit, doc: DocId, paper: usize) -> Result<(), CommandError> {
    let DocId::Screen(index) = doc else { unreachable!("a schematic document is a screen") };
    let next = PageInfo::standard(PAPERS[paper].0, false);
    commit.edit_screen_settings(index, |settings| {
        settings.page = next;
        Ok(())
    })
}

fn date(commit: &mut Commit, doc: DocId) -> Result<(), CommandError> {
    let DocId::Screen(index) = doc else { unreachable!("a schematic document is a screen") };
    let mut title = commit.design().schematic().project_name.replace(['_', '-'], " ");
    if let Some(first) = title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    commit.edit_screen_settings(index, |settings| {
        let block = &mut settings.title_block;
        if block.title.is_empty() {
            block.title = title;
        }
        if block.date.is_empty() {
            block.date = Clock::now().date;
        }
        if block.revision.is_empty() {
            block.revision = "A".to_owned();
        }
        Ok(())
    })
}

fn draw(commit: &mut Commit, doc: DocId, refs: Option<&BTreeSet<String>>, added: &BTreeSet<Kiid>, grow: bool) -> Result<Value, CommandError> {
    if refs.is_some_and(BTreeSet::is_empty) {
        declutter(commit, doc, &added.iter().copied().collect())?;
        clean_up(commit, doc)?;
        return Ok(json!({ "arranged": 0 }));
    }
    let sheet = Sheetwork::read(commit, doc, refs, added, &nets::Turns::new())?;
    if sheet.parts.is_empty() {
        return Ok(json!({ "arranged": 0, "left": sheet.left }));
    }
    let page = commit.design().screen(doc).page.clone();
    let current = PAPERS.iter().position(|(kind, ..)| *kind == page.page_type);
    let (paper, drawings) = match &sheet.around {
        Some(around) => beside::place(&sheet.parts, &sheet.nets, around, current, grow)?,
        None => packed(&sheet, current),
    };
    if current.is_some_and(|current| current != paper) {
        set_paper(commit, doc, paper)?;
    }
    apply(commit, doc, &sheet, &drawings, added, false)
}

fn apply(commit: &mut Commit, doc: DocId, sheet: &Sheetwork, drawings: &[Drawing], added: &BTreeSet<Kiid>, neat: bool) -> Result<Value, CommandError> {
    let hues = if neat { sheet.hues() } else { vec![None; sheet.nets.len()] };
    let tint = |net: usize| hues[net].as_ref().map_or(Color::UNSPECIFIED, |hue| hue.color);
    let had: HashSet<Kiid> = commit.design().screen(doc).items.iter().map(SchItem::uuid).collect();
    for id in &sheet.removed {
        commit.remove(doc, *id)?;
    }
    let (mut wires, mut labels, mut powers) = (0, 0, 0);
    let mut named: HashSet<usize> = HashSet::new();
    let mut spare = sheet.reused.clone();
    let mut taken: Vec<Vec<V2>> = vec![Vec::new(); sheet.nets.len()];
    for drawing in drawings {
        for placed in &drawing.parts {
            sheet.move_symbol(commit, doc, &mut spare, placed.part, placed.shape, point(placed.at))?;
            let held = &sheet.parts[placed.part];
            for ((offset, _), net) in held.shapes[placed.shape].pins.iter().zip(&held.nets) {
                if let Some(net) = net {
                    taken[*net].push(point(world::add(placed.at, *offset)));
                }
            }
            for (offset, _) in sheet.open_pins(placed.part, placed.shape) {
                let position = point(world::add(placed.at, offset));
                commit.add(doc, Item::Sch(SchItem::NoConnect(NoConnect { position, uuid: Kiid::random() })))?;
            }
        }
        for &(net, start, end) in &drawing.wires {
            let line = Line { endings: Default::default(), layer: LineLayer::Wire, start: point(start), end: point(end), stroke: Stroke { width: 0, style: LineStyle::Default, color: tint(net) }, uuid: Kiid::random() };
            commit.add(doc, Item::Sch(SchItem::Line(line)))?;
            wires += 1;
        }
        for &(net, at) in &drawing.junctions {
            let junction = Junction { position: point(at), diameter: 0, color: tint(net), uuid: Kiid::random() };
            commit.add(doc, Item::Sch(SchItem::Junction(junction)))?;
        }
        for mark in &drawing.marks {
            let net = &sheet.nets[mark.net];
            let drawn = &net.marks[mark.outward][mark.mark];
            let mut at = mark.at;
            let mut previous = mark.at;
            for offset in &drawn.path {
                let next = world::add(mark.at, *offset);
                let line = Line { endings: Default::default(), layer: LineLayer::Wire, start: point(previous), end: point(next), stroke: Stroke { width: 0, style: LineStyle::Default, color: tint(mark.net) }, uuid: Kiid::random() };
                commit.add(doc, Item::Sch(SchItem::Line(line)))?;
                wires += 1;
                previous = next;
                at = next;
            }
            if sheet.put_mark(commit, doc, &mut spare, mark.net, drawn.symbol, point(at), tint(mark.net))? {
                powers += 1;
            } else {
                labels += 1;
                named.insert(mark.net);
            }
        }
    }
    for (net, extra) in sheet.extra_names() {
        let Some(&at) = taken[net].last() else { continue };
        let label = sheet.label_at(commit, doc, extra.kind, &extra.text, extra.shape, 2, at);
        sheet.put_label(commit, doc, &mut spare, label)?;
        labels += 1;
    }
    for anchor in &sheet.anchors {
        let label: Option<Label> = anchor.label.as_ref().map(|name| sheet.label_at(commit, doc, name.kind, &name.text, name.shape, 2, anchor.at));
        match label {
            Some(label) => {
                sheet.put_label(commit, doc, &mut spare, label)?;
                labels += 1;
            }
            None => {
                sheet.put_anchor_power(commit, doc, &mut spare, anchor)?;
                powers += 1;
            }
        }
    }
    let reused: Vec<Kiid> = sheet.reused.iter().copied().filter(|id| !spare.contains(id)).collect();
    for id in spare {
        commit.remove(doc, id)?;
    }
    let bottom = drawings.iter().filter_map(|drawing| drawing.bounds).map(|rect| rect.y1.div_euclid(2)).max().unwrap_or(0);
    sheet.move_texts(commit, doc, (bottom + 4) * GRID)?;
    let mut mine: HashSet<Kiid> = commit.design().screen(doc).items.iter().map(SchItem::uuid).filter(|id| !had.contains(id)).collect();
    mine.extend(sheet.moved().chain(reused).chain(added.iter().copied()));
    declutter(commit, doc, &mine)?;
    clean_up(commit, doc)?;
    Ok(json!({
        "arranged": sheet.parts.len() - sheet.added_parts,
        "wires": wires,
        "labels": labels,
        "power_symbols": powers,
        "paper": commit.design().screen(doc).page.page_type.name(),
        "left": sheet.left,
    }))
}
