use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, B_PASTE, F_CU, F_PASTE, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::padstack::{DrillProps, DrillShape, PadShape, PadstackMode, ShapeProps};
use crate::pcb::plot::layer_outlines::{footprint_pads_to_poly_set, transform_fp_shapes_to_poly_set};
use crate::pcb::trigo::{EdaAngle, rotate_point};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::effects::ReadScope;
use super::pcb_delete::modify_footprint;
use super::queries::QueryDef;
use super::sch_find::wildcard_matches;
use super::{CommandError, Engine, bad};

const DEFAULT_FOIL: i32 = 120_000;
const LOWEST_AREA_RATIO: f64 = 0.66;
const NAMES_SHOWN: usize = 8;
const MOST_WINDOWS: i32 = 20;
const SIDES: [(PcbLayerId, PcbLayerId); 2] = [(F_CU, F_PASTE), (B_CU, B_PASTE)];

pub(super) const SET_PASTE: CommandDef = CommandDef {
    name: "board.set_paste",
    effects: &[],
    title: "Set the solder paste of pads",
    description: "Sets how much of each pad's copper gets solder paste. Pads are named as in {\"U2.33\": 60, \"TP*\": 0, \"*\": \
                  90}: a pad, a part (all its soldered pads), a pattern with * and ?, or \"*\" for every other pad that has \
                  paste now; the closest name wins. A value is the share of the copper in percent, 0 for no paste, or an \
                  object with coverage, windows (at least this many separate openings) and max_mm2 (the largest opening), \
                  which splits the opening into a grid of windows with equal bars between them. Copper and solder mask stay \
                  as they are. A pad with windows gets aperture pads on the paste layer in its footprint, and earlier ones \
                  over the same pad are replaced.",
    args: &[ArgDef::new("pads", ArgKind::Json, "The share of paste for each pad name or pattern.").required()],
    kicad_actions: &[],
    run: set_paste,
};

pub(super) const PASTE: QueryDef = QueryDef {
    name: "board.paste",
    effects: &[],
    scope: ReadScope::Board,
    title: "Solder paste of the pads",
    description: "Measures the solder paste over each soldered pad as the paste layers plot it: the openings, the share of \
                  the copper that they cover, the largest opening and the lowest area ratio (opening area over opening wall \
                  area) for a stencil foil. Pads that measure the same share a row. too_small names the pads with an area \
                  ratio under 0.66, whose paste may stay in the stencil. off_pad counts openings that lie over no pad.",
    args: &[
        ArgDef::new("pads", ArgKind::Texts, "Pad or part names or patterns; left out, every pad with copper on an outer layer and paste, and the parts without any."),
        ArgDef::new("foil", ArgKind::Integer, "The thickness of the stencil in nanometres.").default("120000"),
    ],
    run: paste,
};

struct Openings {
    layer: PcbLayerId,
    left: Vec<(i32, i32)>,
    set: ShapePolySet,
    widest: i32,
}

#[derive(Clone, Default)]
struct Paste {
    copper: f64,
    covered: f64,
    openings: Vec<(f64, f64)>,
    seen: Vec<i32>,
}

impl Openings {
    fn of(board: &Board, layer: PcbLayerId) -> Openings {
        let error = board.design.max_error;
        let mut set = ShapePolySet::new();
        for (index, footprint) in board.footprints.iter().enumerate() {
            footprint_pads_to_poly_set(board, index, &mut set, layer, 0, error, ErrorLoc::Inside, |pad| footprint.pads[pad].is_on_layer(layer));
            transform_fp_shapes_to_poly_set(board, footprint, &mut set, layer, 0, error, ErrorLoc::Inside, false, true, false);
        }
        for drawing in &board.drawings {
            if let Drawing::Shape(shape) = drawing
                && shape.layer_set().contains(layer)
            {
                shape.base.transform_shape_to_polygon(&mut set, 0, error, ErrorLoc::Inside, false);
            }
        }
        set.simplify();
        let mut left: Vec<(i32, i32)> = (0..set.outline_count()).map(|index| (set.coutline(index).bbox(0).left(), index)).collect();
        left.sort_unstable();
        let widest = (0..set.outline_count()).map(|index| set.coutline(index).bbox(0).width() as i32).max().unwrap_or(0);
        Openings { layer, left, set, widest }
    }

    fn over(&self, copper: &ShapePolySet) -> Paste {
        let bbox = copper.bbox(0);
        let from = self.left.partition_point(|(left, _)| *left < bbox.left().saturating_sub(self.widest));
        let mut paste = Paste { copper: copper.area(), ..Paste::default() };
        for &(_, index) in self.left[from..].iter().take_while(|(left, _)| *left <= bbox.right()) {
            let outline = self.set.coutline(index);
            if !outline.bbox(0).intersects(&bbox) {
                continue;
            }
            let mut whole = ShapePolySet::new();
            whole.add_polygon(self.set.cpolygon(index));
            let mut common = whole.clone();
            common.boolean_intersection(copper);
            let covered = common.area();
            if covered <= 0.0 {
                continue;
            }
            let walls = outline.length() as f64 + (0..self.set.hole_count(index)).map(|hole| self.set.chole(index, hole).length() as f64).sum::<f64>();
            paste.covered += covered;
            paste.openings.push((whole.area(), walls));
            paste.seen.push(index);
        }
        paste
    }
}

impl Paste {
    fn coverage(&self) -> f64 {
        if self.copper > 0.0 { self.covered / self.copper } else { 0.0 }
    }
}

fn copper_of(pad: &Pad, layer: PcbLayerId, error: i32) -> ShapePolySet {
    let mut copper = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut copper, layer, 0, error, ErrorLoc::Inside, error);
    copper
}

fn solder_sides(footprint: &Footprint, pad: &Pad) -> Vec<(PcbLayerId, PcbLayerId)> {
    let outer = SIDES.into_iter().filter(|(copper, _)| pad.is_on_layer(*copper));
    if pad.attribute == PadAttrib::Pth {
        let pasted: Vec<_> = outer.clone().filter(|(_, paste)| pad.is_on_layer(*paste)).collect();
        if pasted.is_empty() { outer.filter(|(copper, _)| *copper == footprint.layer).collect() } else { pasted }
    } else {
        outer.collect()
    }
}

fn pad_name(footprint: &Footprint, pad: &Pad) -> String {
    if pad.number.is_empty() { footprint.reference().to_owned() } else { format!("{}.{}", footprint.reference(), pad.number) }
}

fn closeness(pattern: &str, reference: &str, pad: &str) -> Option<u8> {
    let wild = pattern.contains(['*', '?']);
    let matches = |text: &str| wildcard_matches(&text.chars().collect::<Vec<_>>(), &pattern.chars().collect::<Vec<_>>());
    match pattern {
        "*" => Some(0),
        _ if pattern == pad && pad != reference => Some(4),
        _ if pattern == reference => Some(2),
        _ if wild && pattern.contains('.') && matches(pad) => Some(3),
        _ if wild && !pattern.contains('.') && matches(reference) => Some(1),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
struct Wanted {
    coverage: f64,
    windows: i32,
    largest: Option<f64>,
}

fn wanted(name: &str, value: &Value) -> Result<Wanted, CommandError> {
    let fault = |why: String| bad("pads", &format!("{name}: {why}"));
    let share = |value: &Value| {
        value.as_f64().filter(|share| (0.0..=150.0).contains(share)).map(|share| share / 100.0).ok_or_else(|| fault(format!("coverage is a share of the copper in percent, from 0 to 150, not {value}")))
    };
    let Some(given) = value.as_object() else {
        return Ok(Wanted { coverage: share(value)?, windows: 1, largest: None });
    };
    if let Some(unknown) = given.keys().find(|key| !matches!(key.as_str(), "coverage" | "windows" | "max_mm2")) {
        return Err(fault(format!("no value {unknown}; it takes coverage, windows and max_mm2")));
    }
    let coverage = share(given.get("coverage").ok_or_else(|| fault("coverage is missing, in percent of the copper".to_owned()))?)?;
    let windows = match given.get("windows") {
        None => 1,
        Some(count) => count.as_i64().filter(|count| (1..=i64::from(MOST_WINDOWS * MOST_WINDOWS)).contains(count)).ok_or_else(|| fault("windows is a count from 1 to 400".to_owned()))? as i32,
    };
    let largest = match given.get("max_mm2") {
        None => None,
        Some(area) => Some(area.as_f64().filter(|area| *area > 0.0).ok_or_else(|| fault("max_mm2 is an area above 0".to_owned()))? * 1e12),
    };
    Ok(Wanted { coverage, windows, largest })
}

fn window_grid(name: &str, pad: &Pad, layer: PcbLayerId, wanted: Wanted, error: i32) -> Result<Option<(V2, Vec<V2>)>, CommandError> {
    let mut flat = pad.clone();
    flat.pos = V2::ZERO;
    flat.padstack.orientation = EdaAngle(0.0);
    let copper = copper_of(&flat, layer, error);
    let target = copper.area() * wanted.coverage;
    if wanted.windows <= 1 && wanted.largest.is_none_or(|largest| target <= largest) {
        return Ok(None);
    }
    let bounds: Box2I = copper.bbox(0);
    let (width, height) = (bounds.width() as f64, bounds.height() as f64);
    let mut best: Option<(f64, V2, Vec<V2>)> = None;
    for columns in 1..=MOST_WINDOWS {
        for rows in 1..=MOST_WINDOWS {
            if columns * rows < wanted.windows {
                continue;
            }
            let (cell_x, cell_y) = (width / f64::from(columns), height / f64::from(rows));
            let mut kept: Vec<V2> = (0..columns * rows)
                .map(|at| V2::new((f64::from(bounds.left()) + cell_x * (f64::from(at % columns) + 0.5)).round() as i32, (f64::from(bounds.top()) + cell_y * (f64::from(at / columns) + 0.5)).round() as i32))
                .collect();
            let mut size = V2::ZERO;
            for _ in 0..3 {
                let share = target / (kept.len() as f64 * cell_x * cell_y);
                if share >= 0.97 {
                    kept.clear();
                    break;
                }
                let sum = cell_x + cell_y;
                let bar = (sum - (sum * sum - 4.0 * (1.0 - share) * cell_x * cell_y).sqrt()) / 2.0;
                size = V2::new((cell_x - bar).round() as i32, (cell_y - bar).round() as i32);
                let before = kept.len();
                kept.retain(|at| [(-1, -1), (1, -1), (1, 1), (-1, 1)].iter().all(|(x, y)| copper.contains(V2::new(at.x + x * size.x / 2, at.y + y * size.y / 2), -1, error.max(20_000), false)));
                if kept.len() == before || kept.is_empty() {
                    break;
                }
            }
            let area = f64::from(size.x) * f64::from(size.y);
            if (kept.len() as i32) < wanted.windows || (area * kept.len() as f64 - target).abs() > target * 0.02 || wanted.largest.is_some_and(|largest| area > largest) {
                continue;
            }
            let cost = (f64::from(size.x) / f64::from(size.y)).ln().abs() + 0.12 * (kept.len() as f64).ln() + 0.02 * kept.len() as f64;
            if best.as_ref().is_none_or(|(lowest, ..)| cost < *lowest) {
                best = Some((cost, size, kept));
            }
        }
    }
    let (_, size, centres) = best.ok_or_else(|| bad("pads", &format!("{name}: no grid of windows gives {:.0} % of this pad's copper; lower the coverage or raise max_mm2", wanted.coverage * 100.0)))?;
    Ok(Some((size, centres)))
}

fn aperture(pad: &Pad, layer: PcbLayerId, size: V2, centre: V2) -> Pad {
    let mut window = pad.clone();
    window.number = String::new();
    window.uuid = Kiid::random();
    window.attribute = PadAttrib::Smd;
    window.property = PadProp::None;
    window.net = 0;
    window.pin_function = String::new();
    window.pin_type = String::new();
    window.pad_to_die_length = 0;
    window.pad_to_die_delay = 0;
    window.pos = pad.pos + rotate_point(centre, pad.padstack.orientation);
    window.padstack.mode = PadstackMode::Normal;
    window.padstack.layer_set = Lset::of(&[layer]);
    window.padstack.drill = DrillProps { size: V2::ZERO, shape: DrillShape::Circle, start: UNDEFINED_LAYER, end: UNDEFINED_LAYER, is_filled: None, is_capped: None };
    window.padstack.solder_mask_margin = None;
    window.padstack.solder_paste_margin = None;
    window.padstack.solder_paste_margin_ratio = None;
    window.padstack.copper_props = Pad::new(V2::ZERO, 2).padstack.copper_props;
    window.padstack.copper_layer_mut(F_CU).shape = ShapeProps { shape: PadShape::Rectangle, size, ..ShapeProps::default() };
    window
}

fn spread_paste(name: &str, pad: &mut Pad, (copper_layer, paste_layer): (PcbLayerId, PcbLayerId), wanted: Wanted, error: i32) -> Result<Vec<Pad>, CommandError> {
    let stack = &mut pad.padstack;
    stack.solder_paste_margin = None;
    stack.solder_paste_margin_ratio = None;
    stack.layer_set.reset(paste_layer);
    if wanted.coverage == 0.0 {
        return Ok(Vec::new());
    }
    if let Some((size, centres)) = window_grid(name, pad, copper_layer, wanted, error)? {
        return Ok(centres.into_iter().map(|centre| aperture(pad, paste_layer, size, centre)).collect());
    }
    let stack = &mut pad.padstack;
    stack.layer_set.set(paste_layer);
    stack.solder_paste_margin = Some(0);
    stack.solder_paste_margin_ratio = Some((wanted.coverage.sqrt() - 1.0) / 2.0);
    Ok(Vec::new())
}

pub(crate) fn land_paste(pad: &mut Pad, paste: &Value) -> Result<Vec<Pad>, CommandError> {
    let name = format!("pad {}", pad.number);
    let wanted = wanted(&name, paste)?;
    spread_paste(&name, pad, SIDES[0], wanted, crate::geom::shape::ARC_HIGH_DEF)
}

fn set_paste(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let given = args.json("pads").as_object().filter(|given| !given.is_empty()).ok_or_else(|| bad("pads", "an object from pad names to a share in percent, such as {\"U2.33\": 60, \"TP*\": 0}"))?;
    let given = given.iter().map(|(name, value)| Ok((name.as_str(), wanted(name, value)?))).collect::<Result<Vec<_>, CommandError>>()?;
    let board = commit.design().pcb();
    let error = board.design.max_error;
    let openings = SIDES.map(|(_, paste)| Openings::of(board, paste));
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut edits: Vec<(Kiid, Footprint)> = Vec::new();
    for footprint in &board.footprints {
        let mut changed = Footprint::clone(footprint);
        let mut gone: BTreeSet<usize> = BTreeSet::new();
        let mut added = Vec::new();
        let mut erased: BTreeSet<usize> = BTreeSet::new();
        for (index, pad) in footprint.pads.iter().enumerate() {
            let sides = solder_sides(footprint, pad);
            if sides.is_empty() || pad.attribute == PadAttrib::Npth {
                continue;
            }
            let name = pad_name(footprint, pad);
            let Some((rank, pattern, wanted)) = given.iter().filter_map(|(pattern, wanted)| Some((closeness(pattern, footprint.reference(), &name)?, *pattern, *wanted))).max_by_key(|(rank, ..)| *rank) else {
                continue;
            };
            if rank < 4 && pad.attribute == PadAttrib::Pth && !sides.iter().any(|(_, paste)| pad.is_on_layer(*paste)) {
                continue;
            }
            for (copper_layer, paste_layer) in sides {
                let copper = copper_of(pad, copper_layer, error);
                if rank == 0 && openings.iter().filter(|openings| openings.layer == paste_layer).all(|openings| openings.over(&copper).openings.is_empty()) {
                    continue;
                }
                used.insert(pattern);
                let over_pad = |at: V2| copper.contains(at, -1, 0, false);
                gone.extend(footprint.pads.iter().enumerate().filter(|(_, other)| other.is_aperture_pad() && other.is_on_layer(paste_layer) && over_pad(other.shape_pos(paste_layer))).map(|(at, _)| at));
                erased.extend(footprint.drawings.iter().enumerate().filter(|(_, drawing)| matches!(drawing, Drawing::Shape(shape) if shape.layer_set().contains(paste_layer) && over_pad(shape.base.bounding_box(error).center()))).map(|(at, _)| at));
                added.extend(spread_paste(&name, &mut changed.pads[index], (copper_layer, paste_layer), wanted, error)?);
            }
        }
        for at in gone.into_iter().rev() {
            changed.pads.remove(at);
        }
        for at in erased.into_iter().rev() {
            changed.drawings.remove(at);
        }
        changed.pads.extend(added);
        if changed != **footprint {
            edits.push((footprint.uuid, changed));
        }
    }
    if let Some((name, _)) = given.iter().find(|(name, _)| !used.contains(name) && *name != "*") {
        return Err(bad("pads", &format!("{name} matches no soldered pad; name a pad such as U2.33, a part such as U2 or a pattern such as TP*")));
    }
    for (id, changed) in edits {
        modify_footprint(commit, id, |footprint| *footprint = changed)?;
    }
    Ok(())
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Row {
    side: PcbLayerId,
    copper: (i64, i64),
    coverage: i64,
    openings: usize,
    largest: i64,
    area_ratio: i64,
}

fn paste(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().open_board()?;
    let error = board.design.max_error;
    let foil = f64::from(args.opt_int("foil").map_or(DEFAULT_FOIL, |foil| foil as i32));
    if foil <= 0.0 {
        return Err(bad("foil", "the foil has a thickness above 0"));
    }
    let named = args.opt_texts("pads").filter(|named| !named.is_empty());
    let mut rows: BTreeMap<Row, Vec<(&str, String)>> = BTreeMap::new();
    let mut off_pad = 0;
    for (copper_layer, paste_layer) in SIDES {
        let openings = Openings::of(board, paste_layer);
        let mut seen = BTreeSet::new();
        for footprint in &board.footprints {
            for pad in &footprint.pads {
                if !solder_sides(footprint, pad).contains(&(copper_layer, paste_layer)) || pad.attribute == PadAttrib::Npth {
                    continue;
                }
                let paste = openings.over(&copper_of(pad, copper_layer, error));
                seen.extend(paste.seen.iter().copied());
                let name = pad_name(footprint, pad);
                let wanted = match named {
                    Some(named) => named.iter().any(|pattern| closeness(pattern, footprint.reference(), &name).is_some()),
                    None => pad.attribute != PadAttrib::Pth || !paste.openings.is_empty(),
                };
                if !wanted {
                    continue;
                }
                let size = pad.size(copper_layer);
                let ratio = paste.openings.iter().map(|(area, walls)| area / (walls * foil)).fold(f64::INFINITY, f64::min);
                let row = Row {
                    side: copper_layer,
                    copper: (i64::from(size.x.min(size.y) / 1000), i64::from(size.x.max(size.y) / 1000)),
                    coverage: (paste.coverage() * 100.0).round() as i64,
                    openings: paste.openings.len(),
                    largest: (paste.openings.iter().map(|(area, _)| *area).fold(0.0, f64::max) / 1e10).round() as i64,
                    area_ratio: if ratio.is_finite() { (ratio * 100.0).floor() as i64 } else { -1 },
                };
                rows.entry(row).or_default().push((footprint.reference(), name));
            }
        }
        off_pad += (0..openings.set.outline_count()).filter(|index| !seen.contains(index)).count();
    }
    let lowest = (LOWEST_AREA_RATIO * 100.0) as i64;
    let too_small: Vec<String> = rows.iter().filter(|(row, _)| (0..lowest).contains(&row.area_ratio)).map(|(_, pads)| names(board, pads)).collect();
    let back = rows.keys().any(|row| row.side == B_CU);
    let listed: Vec<Value> = rows
        .iter()
        .map(|(row, pads)| {
            let mut line = json!({
                "pads": names(board, pads),
                "copper_mm": format!("{}x{}", row.copper.0 as f64 / 1000.0, row.copper.1 as f64 / 1000.0),
                "coverage": row.coverage,
                "openings": row.openings,
                "largest_mm2": row.largest as f64 / 100.0,
                "area_ratio": if row.area_ratio < 0 { Value::Null } else { json!(row.area_ratio as f64 / 100.0) },
            });
            if back {
                line["side"] = json!(if row.side == F_CU { "front" } else { "back" });
            }
            line
        })
        .collect();
    let mut reply = json!({ "foil_mm": foil / 1e6, "pads": listed, "too_small": too_small });
    if off_pad > 0 {
        reply["off_pad"] = json!(off_pad);
    }
    Ok(reply)
}

fn names(board: &Board, pads: &[(&str, String)]) -> String {
    let mut parts: Vec<(&str, Vec<&str>)> = Vec::new();
    for (reference, name) in pads {
        match parts.last_mut() {
            Some((last, held)) if last == reference => held.push(name),
            _ => parts.push((reference, vec![name])),
        }
    }
    let shown = parts.iter().take(NAMES_SHOWN).map(|(reference, held)| {
        let all = board.footprints.iter().filter(|footprint| footprint.reference() == *reference).map(|footprint| footprint.pads.iter().filter(|pad| !pad.is_aperture_pad() && pad.attribute != PadAttrib::Npth).count()).sum::<usize>();
        match held.as_slice() {
            held if held.len() == all => (*reference).to_owned(),
            [one] => (*one).to_owned(),
            held => format!("{} to {} ({} pads)", held[0], held[held.len() - 1], held.len()),
        }
    });
    let mut text = shown.collect::<Vec<_>>().join(", ");
    if parts.len() > NAMES_SHOWN {
        text.push_str(&format!(" and {} more parts", parts.len() - NAMES_SHOWN));
    }
    text
}
