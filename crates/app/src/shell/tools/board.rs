// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp: the collector of selectPoint over the hits of the board
// scene (Selectable for footprint children, itemPassesFilter, the subtractive filter), GuessSelectionCandidates with
// hitTestDistance and FOOTPRINT::GetCoverageArea and CoverageRatio, the candidates of SelectMultiple, and
// selectAllItemsOnNet; with the menu text of SELECTION_TOOL::doSelectionMenu.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use kelvin_engine::core::{Coverage, Flashes, PickGeometry, coverage, coverage_ratios, pad_flashes, pcb_item, text_box_hits, text_hits};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::drc::describe::item_description;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::footprint_hull::polygon_area;
use kelvin_engine::pcb::footprint_layers::{hit_test_on_layer, hit_test_on_layer_rect, layer_bounding_box};
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::item::{PCB_ZONE_T, PCB_ARC_T, PCB_BARCODE_T, PCB_FIELD_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLE_T, PCB_TABLECELL_T, PCB_TEXT_T, PCB_TEXTBOX_T, PCB_TRACE_T, PCB_VIA_T};
use kelvin_engine::pcb::layer::{B_CU, B_SILKS, F_CU, F_SILKS, Lset, PcbLayerId};
use kelvin_engine::pcb::polyline::LineChain;
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::properties::ItemRef;
use kelvin_engine::properties::acc_eda::kicad_t;
use kelvin_engine::properties::enums::KICAD_T;
use kelvin_engine::settings::layer_ids::{LAYER_FOOTPRINTS_BK, LAYER_FOOTPRINTS_FR};
use kelvin_render::pcb::{HighContrastMode, ItemClass, ItemId as Painted, board_items};
use kelvin_render::{Handle, Scene};

use super::super::groups::{Groups, board_group_item};
use super::super::model::Units;
use super::super::pcb::{Pcb, spawn_pick_job, spawn_pick_warm, visible_layers};
use super::super::sheets::{box_of, join};
use super::super::{BOARD, FOOTPRINT, State, View};
use super::board_prune::{Entry, obscured};
use super::filter::{BOARD_ROWS, BoardKind, Row};
use super::grid::{self, Anchor};
use super::select::{self, Area, Candidate, Modifiers, Picked};
use super::{Editor, Moving};

mod areas;

pub use areas::{area, items_on_nets, leave_group_outside, net_items};

const MAX_SLOP: f64 = 5.0;
const SIZE_RATIO: f64 = 1.5;
const MAX_COVER_RATIO: f64 = 0.70;

pub struct Guess {
    hits: Vec<Hit>,
    at: V2,
    pixel: f64,
    screen: [f64; 2],
    active: PcbLayerId,
    flashes: Option<Flashes>,
    units: EdaUnits,
}

pub struct Decided {
    kept: Vec<Hit>,
    more: Vec<Hit>,
    labels: (Vec<String>, Vec<String>),
}

pub enum Gathered {
    Picked(Picked),
    Guess(Guess),
}

struct Hit {
    item: ItemId,
    distance: f64,
    handles: Vec<Handle>,
    bounds: (V2, V2),
    scene_box: Option<(V2, V2)>,
    cover: Vec<(V2, V2)>,
}

pub struct Host<'a> {
    pub pcb: &'a Pcb,
    pub board: &'a Board,
    pub canvas: usize,
    pub footprint_editor: bool,
    pub free_pads: bool,
}

impl Host<'_> {
    pub fn top(&self, item: ItemId) -> ItemId {
        match item.parent_footprint() {
            Some(_) if self.free_pads && matches!(item, ItemId::Pad { .. }) => item,
            Some(f) if !self.footprint_editor => ItemId::Footprint(f as u32),
            _ => item,
        }
    }

    pub fn mover(&self, item: ItemId) -> ItemId {
        match item.view(self.board) {
            ItemRef::PcbField(_) | ItemRef::PcbText(_) if item.parent_footprint().is_some() && !self.footprint_editor => item,
            _ => self.top(item),
        }
    }
}

pub fn host(s: &State) -> Option<Host<'_>> {
    if s.ui.view == View::Footprint {
        let fe = &s.footprint_editor;
        return Some(Host { pcb: fe.pcb.as_ref()?, board: fe.board.as_ref()?, canvas: FOOTPRINT, footprint_editor: true, free_pads: false });
    }
    s.engine.as_ref()?.design().board.as_ref()?;
    let pcb = s.pcb.as_ref()?;
    Some(Host { pcb, board: pcb.board(), canvas: BOARD, footprint_editor: false, free_pads: s.ui.pcbnew.editing_allow_free_pads })
}

pub fn item_by_uuid(s: &State, host: &Host, id: &Kiid) -> Option<ItemId> {
    match s.engine.as_ref().filter(|engine| !host.footprint_editor && std::ptr::eq(engine.design().pcb(), host.board)) {
        Some(engine) => engine.board_item(id),
        None => kelvin_engine::pcb::expr::item::find_by_uuid(host.board, id),
    }
}

pub fn engine_item(painted: Painted) -> Option<ItemId> {
    let n = |i: usize| i as u32;
    Some(match painted {
        Painted::Track(i) => ItemId::Track(n(i)),
        Painted::Drawing(i) => ItemId::Drawing(n(i)),
        Painted::Zone(i) => ItemId::Zone(n(i)),
        Painted::Point(i) => ItemId::Point(n(i)),
        Painted::Footprint(f) => ItemId::Footprint(n(f)),
        Painted::FpPad(f, p) => ItemId::Pad { footprint: n(f), pad: n(p) },
        Painted::FpDrawing(f, d) => ItemId::FpDrawing { footprint: n(f), drawing: n(d) },
        Painted::FpField(f, k) => ItemId::Field { footprint: n(f), field: n(k) },
        Painted::FpZone(f, z) => ItemId::FpZone { footprint: n(f), zone: n(z) },
        Painted::FpPoint(f, p) => ItemId::FpPoint { footprint: n(f), point: n(p) },
        Painted::BoardOutline => return None,
    })
}

fn footprint_parts(board: &Board, f: usize) -> impl Iterator<Item = Painted> + '_ {
    let fp = &board.footprints[f];
    std::iter::once(Painted::Footprint(f))
        .chain((0..fp.pads.len()).map(move |p| Painted::FpPad(f, p)))
        .chain((0..fp.drawings.len()).map(move |d| Painted::FpDrawing(f, d)))
        .chain((0..fp.zones.len()).map(move |z| Painted::FpZone(f, z)))
        .chain((0..fp.points.len()).map(move |p| Painted::FpPoint(f, p)))
}

fn mirrored_box(s: &State, b: Box2I) -> Box2I {
    Box2I::by_corners(mirror(s, b.origin()), mirror(s, b.end()))
}

fn corners(b: Box2I) -> (V2, V2) {
    (b.origin(), b.end())
}

pub fn mirror(s: &State, p: V2) -> V2 {
    if s.appearance.flipped && s.ui.view != View::Footprint { V2::new(-p.x, p.y) } else { p }
}

pub(super) fn footprint_shown(host: &Host, f: usize) -> bool {
    let (pcb, board) = (host.pcb, host.board);
    let side = board.footprints[f].side();
    if host.footprint_editor {
        true
    } else if side == B_CU {
        pcb.element_visible(LAYER_FOOTPRINTS_BK)
    } else if side == F_CU {
        pcb.element_visible(LAYER_FOOTPRINTS_FR)
    } else {
        true
    }
}

fn generator_of(board: &Board, item: ItemId) -> Option<usize> {
    let ItemId::Track(track) = item else { return None };
    let uuid = board.tracks.get(track as usize)?.uuid();
    board.generators.iter().position(|generator| generator.members.contains(&uuid))
}

fn selects_alone(host: &Host, item: ItemId) -> bool {
    match item.parent_footprint() {
        None => !host.footprint_editor || !matches!(item, ItemId::Footprint(_)),
        Some(_) => host.footprint_editor || matches!(item.kicad_type(host.board), PCB_FIELD_T | PCB_PAD_T | PCB_TEXT_T),
    }
}

pub fn cell_box(board: &Board, table: usize, cell: usize) -> Option<Box2I> {
    let Some(Drawing::Table(table)) = board.drawings.get(table) else { return None };
    let cell = table.cells.get(cell)?;
    (cell.col_span > 0 && cell.row_span > 0).then(|| cell.textbox.shape.bounding_box(board.design.max_error))
}

pub fn cell_of(board: &Board, id: Kiid) -> Option<(usize, usize)> {
    board.drawings.iter().enumerate().find_map(|(t, drawing)| match drawing {
        Drawing::Table(table) => table.cells.iter().position(|cell| cell.textbox.uuid == id).map(|c| (t, c)),
        _ => None,
    })
}

pub fn cell_at(s: &State, at: V2, slop: i32) -> Option<(usize, usize)> {
    let host = host(s).filter(|host| !host.footprint_editor)?;
    let (board, at) = (host.board, mirror(s, at));
    board.drawings.iter().enumerate().find_map(|(t, drawing)| {
        let Drawing::Table(table) = drawing else { return None };
        if s.tools.select.filter.board_rejects(host.canvas, board, ItemId::Drawing(t as u32), false).is_some() {
            return None;
        }
        (0..table.cells.len()).find(|&c| {
            cell_box(board, t, c).is_some_and(|b| {
                let (lo, hi) = (b.origin(), b.end());
                at.x >= lo.x - slop && at.x <= hi.x + slop && at.y >= lo.y - slop && at.y <= hi.y + slop
            })
        }).map(|c| (t, c))
    })
}

pub fn cells_between(board: &Board, table: usize, a: V2, b: V2) -> Vec<Kiid> {
    let Some(Drawing::Table(found)) = board.drawings.get(table) else { return Vec::new() };
    let (lo, hi) = (V2::new(a.x.min(b.x), a.y.min(b.y)), V2::new(a.x.max(b.x), a.y.max(b.y)));
    (0..found.cells.len())
        .filter(|&c| cell_box(board, table, c).is_some_and(|cell| {
            let (clo, chi) = (cell.origin(), cell.end());
            clo.x <= hi.x && chi.x >= lo.x && clo.y <= hi.y && chi.y >= lo.y
        }))
        .map(|c| found.cells[c].textbox.uuid)
        .collect()
}

pub fn table_cell_ids(board: &Board, table: usize) -> Vec<Kiid> {
    let Some(Drawing::Table(found)) = board.drawings.get(table) else { return Vec::new() };
    found.cells.iter().map(|cell| cell.textbox.uuid).collect()
}

pub fn description(s: &State, id: Kiid) -> Option<(String, String)> {
    let host = host(s)?;
    let board = host.board;
    if !host.footprint_editor
        && let Some((table, cell)) = cell_of(board, id)
    {
        let item = ItemId::TableCell { table: table as u32, cell: cell as u32 };
        return Some(("Table Cell".to_owned(), item_description(board, item, units(s))));
    }
    if !host.footprint_editor
        && let Some((_, item)) = s.engine.as_ref()?.design().board_items().find(|(_, item)| item.uuid() == id)
    {
        return Some((item.kind().to_owned(), pcb_item::label(item, s.engine.as_ref()?.design().pcb())));
    }
    let child = host.pcb.painted(&id).iter().filter_map(|&p| engine_item(p)).find(|i| i.parent_footprint().is_some() && i.uuid(board) == id)?;
    let kind = KICAD_T.iter().find(|&&(t, _)| t == kicad_t(&child.view(board))).map_or("", |&(_, name)| name);
    Some((kind.to_owned(), item_description(board, child, units(s))))
}

fn units(s: &State) -> EdaUnits {
    match s.doc.cursor.units {
        Units::Mm => EdaUnits::Mm,
        Units::Mil => EdaUnits::Mils,
        Units::Inch => EdaUnits::Inch,
    }
}

fn labels(board: &Board, hits: &[Hit], units: EdaUnits) -> Vec<String> {
    let labels: Vec<String> = hits.iter().map(|h| item_description(board, h.item, units)).collect();
    hits.iter()
        .zip(&labels)
        .enumerate()
        .map(|(k, (hit, label))| {
            let twin = matches!(hit.item, ItemId::Footprint(_)) && labels.iter().enumerate().any(|(j, other)| j != k && other == label);
            match hit.item {
                ItemId::Footprint(f) if twin => format!("{label} ({})", board.footprints[f as usize].fpid.format()),
                _ => label.clone(),
            }
        })
        .collect()
}

fn candidates(board: &Board, hits: Vec<Hit>, labels: Vec<String>) -> Vec<Candidate> {
    hits.into_iter().zip(labels).map(|(hit, label)| Candidate { id: hit.item.uuid(board), label, handles: hit.handles }).collect()
}

pub fn decide(board: &Board, geometry: &PickGeometry, mut guess: Guess) -> Decided {
    let more = self::guess(board, geometry, guess.flashes.as_ref(), &mut guess.hits, guess.at, guess.pixel, guess.screen, guess.active);
    let labels = (labels(board, &guess.hits, guess.units), labels(board, &more, guess.units));
    Decided { kept: guess.hits, more, labels }
}

pub fn finish(pcb: &Pcb, board: &Board, mut decided: Decided) -> Picked {
    for hit in decided.kept.iter_mut().chain(&mut decided.more) {
        if let ItemId::Footprint(f) = hit.item {
            hit.handles = footprint_handles(pcb, board, f as usize);
        } else {
            let whole: Vec<Handle> = pcb.painted(&hit.item.uuid(board)).iter().flat_map(|&painted| pcb.handles(painted).iter().copied()).collect();
            if !whole.is_empty() {
                hit.handles = whole;
            }
        }
    }
    let (kept, more) = decided.labels;
    Picked { kept: candidates(board, decided.kept, kept), more: candidates(board, decided.more, more), rejected: Vec::new() }
}

pub fn guess_later(s: &State, guess: Guess) -> (Receiver<Decided>, Arc<PickGeometry>) {
    let host = host(s).expect("a guess comes from a board host");
    spawn_pick_job(host.pcb, move |board, geometry| decide(board, geometry, guess), s.waker.clone())
}

pub fn finish_later(s: &State, geometry: &Arc<PickGeometry>, decided: Decided) -> Option<Picked> {
    let host = host(s).filter(|host| !host.footprint_editor && host.pcb.holds(geometry))?;
    Some(finish(host.pcb, host.board, decided))
}

pub fn under(s: &State, at: V2, accuracy: f64) -> Vec<(Handle, f64, (V2, V2))> {
    host(s).map_or_else(Vec::new, |host| s.canvases[host.canvas].scene.hit_test_by_prim(at, accuracy.round() as i32))
}

pub fn warm_later(s: &State, at: V2, accuracy: f64, under: &[(Handle, f64, (V2, V2))]) -> Option<Receiver<()>> {
    let host = host(s).filter(|host| !host.footprint_editor && s.engine.is_some())?;
    let (pcb, board) = (host.pcb, host.board);
    let reach = accuracy.round() as i32;
    let mut items: Vec<ItemId> = under.iter().copied().filter_map(|(h, ..)| pcb.item_of(h).and_then(engine_item)).filter(|item| matches!(item, ItemId::Zone(_) | ItemId::Drawing(_))).collect();
    items.extend(text_box_hits(board, pcb.geometry(), mirror(s, at), reach));
    for (f, footprint) in board.footprints.iter().enumerate() {
        let Some((lo, hi)) = pcb.footprint_box(f, true) else { continue };
        if at.x < lo.x - reach || at.x > hi.x + reach || at.y < lo.y - reach || at.y > hi.y + reach {
            continue;
        }
        let fp = f as u32;
        items.push(ItemId::Footprint(fp));
        items.extend((0..footprint.fields.len()).filter(|&field| footprint.fields[field].text.base.visible).map(|field| ItemId::Field { footprint: fp, field: field as u32 }));
        items.extend((0..footprint.drawings.len()).map(|drawing| ItemId::FpDrawing { footprint: fp, drawing: drawing as u32 }));
    }
    items.sort();
    items.dedup();
    let pixel = 1.0 / s.canvases[host.canvas].points_per_nm;
    let cold = pcb.geometry().cold(board, &items, pixel);
    (!cold.is_empty()).then(|| spawn_pick_warm(pcb, cold, pixel, s.waker.clone()))
}

pub fn point(s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Picked {
    match gather(s, at, accuracy, mods) {
        Gathered::Picked(picked) => picked,
        Gathered::Guess(guess) => {
            let host = host(s).expect("a guess comes from a board host");
            finish(host.pcb, host.board, decide(host.board, host.pcb.geometry(), guess))
        }
    }
}

pub fn gather(s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Gathered {
    gather_under(s, at, accuracy, mods, &under(s, at, accuracy))
}

pub fn gather_under(s: &State, at: V2, accuracy: f64, mods: Modifiers, under: &[(Handle, f64, (V2, V2))]) -> Gathered {
    let Some(host) = host(s) else { return Gathered::Picked(Picked::default()) };
    let (pcb, board) = (host.pcb, host.board);
    let scene = &s.canvases[host.canvas].scene;
    let reach = accuracy.round() as i32;
    let real = mirror(s, at);
    let mut hits: Vec<Hit> = Vec::new();
    let mut found: HashMap<ItemId, usize> = HashMap::new();
    let mut add = |hits: &mut Vec<Hit>, item: ItemId, distance: f64, handles: &[Handle], boxed: Option<(V2, V2)>| match found.get(&item) {
        Some(&k) => {
            hits[k].distance = hits[k].distance.min(distance);
            hits[k].handles.extend_from_slice(handles);
            hits[k].scene_box = hits[k].scene_box.into_iter().chain(boxed).reduce(join);
        }
        None => {
            found.insert(item, hits.len());
            hits.push(Hit { item, distance, handles: handles.to_vec(), bounds: (at, at), scene_box: boxed, cover: Vec::new() });
        }
    };
    let mut inside_hull: HashMap<usize, bool> = HashMap::new();
    let mut accurate = |f: usize| *inside_hull.entry(f).or_insert_with(|| pcb.geometry().hit_test_accurate(board, f, real, reach).unwrap_or(true));
    for &(h, distance, boxed) in under {
        let Some(item) = pcb.item_of(h).and_then(engine_item) else { continue };
        if item.parent_footprint().is_some_and(|f| !footprint_shown(&host, f)) {
            continue;
        }
        if let Some(generator) = generator_of(board, item) {
            add(&mut hits, ItemId::Generator(generator as u32), distance, &[h], Some(boxed));
        } else if selects_alone(&host, item) {
            add(&mut hits, item, distance, &[h], Some(boxed));
        }
        if let Some(f) = item.parent_footprint()
            && !host.footprint_editor
            && accurate(f)
        {
            add(&mut hits, ItemId::Footprint(f as u32), distance, &[], None);
        }
    }
    if !host.footprint_editor {
        let shown = visible_layers(&s.doc.layers);
        for (item, distance) in text_hits(board, pcb.geometry(), real, reach, reach) {
            if !selects_alone(&host, item) || item.parent_footprint().is_some_and(|f| !footprint_shown(&host, f)) || !shown.contains(item.layer(board)) {
                continue;
            }
            let distance = f64::from(distance);
            if let Some(hit) = hits.iter_mut().find(|hit| hit.item == item) {
                hit.distance = distance;
                continue;
            }
            let painted = match item {
                ItemId::Drawing(i) => Painted::Drawing(i as usize),
                ItemId::Field { footprint, field } => Painted::FpField(footprint as usize, field as usize),
                ItemId::FpDrawing { footprint, drawing } => Painted::FpDrawing(footprint as usize, drawing as usize),
                _ => continue,
            };
            add(&mut hits, item, distance, pcb.handles(painted), box_of(scene, pcb.handles(painted)));
            if let Some(f) = item.parent_footprint()
                && accurate(f)
            {
                add(&mut hits, ItemId::Footprint(f as u32), distance, &[], None);
            }
        }
    }
    let grow = |(lo, hi): (V2, V2)| (V2::new(lo.x - reach, lo.y - reach), V2::new(hi.x + reach, hi.y + reach));
    if !host.footprint_editor {
        for f in 0..board.footprints.len() {
            let Some(b) = pcb.footprint_box(f, false) else { continue };
            let (lo, hi) = grow(b);
            if at.x >= lo.x && at.x <= hi.x && at.y >= lo.y && at.y <= hi.y && footprint_shown(&host, f) && accurate(f) {
                add(&mut hits, ItemId::Footprint(f as u32), f64::INFINITY, &[], None);
            }
        }
    }
    if !host.footprint_editor && s.appearance.high_contrast != HighContrastMode::Normal {
        let active = PcbLayerId(i32::from(s.doc.active_layer.0));
        hits.retain(|h| h.item.is_on_layer(board, active));
    }
    if !host.footprint_editor {
        let layers = if s.appearance.high_contrast == HighContrastMode::Normal { visible_layers(&s.doc.layers) } else { Lset::of(&[PcbLayerId(i32::from(s.doc.active_layer.0))]) };
        let canvas = &s.canvases[host.canvas];
        let [half_x, half_y] = [canvas.viewport()[0] / canvas.points_per_nm / 2.0, canvas.viewport()[1] / canvas.points_per_nm / 2.0];
        let viewport = Box2I::by_corners(V2::new((canvas.center[0] - half_x) as i32, (canvas.center[1] - half_y) as i32), V2::new((canvas.center[0] + half_x) as i32, (canvas.center[1] + half_y) as i32));
        let narrowing = !mods.additive && !mods.subtractive && !mods.exclusive_or;
        let selected = if narrowing { pcb.on_board(&s.selected) } else { Vec::new() };
        let single = if selected.is_empty() { None } else { single_footprint_of(pcb, board, &selected) };
        hits.retain(|h| match h.item {
            ItemId::Footprint(f) => footprint_in_visible_layers(board, &board.footprints[f as usize], real, reach, layers, mirrored_box(s, viewport), !selected.is_empty() && single != Some(f as usize)),
            _ => true,
        });
    }
    if !host.footprint_editor && !mods.additive && !mods.subtractive && !mods.exclusive_or {
        let selected = pcb.on_board(&s.selected);
        if !selected.is_empty() {
            let single = single_footprint_of(pcb, board, &selected);
            hits.retain(|h| !matches!(h.item, ItemId::Footprint(f) if h.distance.is_infinite() && single != Some(f as usize)));
        }
    }
    for hit in &mut hits {
        let ItemId::Footprint(f) = hit.item else {
            hit.bounds = hit.scene_box.unwrap_or((at, at));
            continue;
        };
        hit.bounds = pcb.footprint_box(f as usize, false).unwrap_or((at, at));
    }
    hits.sort_by_key(|h| h.item);
    let mut rejected = Vec::new();
    hits.retain(|h| match s.tools.select.filter.board_rejects(host.canvas, board, h.item, false) {
        Some(row) => {
            rejected.push(row);
            false
        }
        None => true,
    });
    if hits.is_empty() {
        return Gathered::Picked(Picked { rejected, ..Picked::default() });
    }
    hits = filter_for_hierarchy(&host, scene, s.tools.select.entered, hits);
    if hits.is_empty() {
        return Gathered::Picked(Picked::default());
    }
    if mods.subtractive {
        hits.retain(|h| s.selected.contains(&h.item.uuid(board)));
    }
    let units = units(s);
    if hits.len() > 1 && !mods.skip_heuristics {
        for hit in &mut hits {
            if let ItemId::Footprint(f) = hit.item {
                hit.cover = footprint_cover(pcb, board, scene, f as usize, reach);
            }
        }
        let [width, height] = s.canvases[host.canvas].viewport();
        let per_point = 1.0 / s.canvases[host.canvas].points_per_nm;
        let screen = [width * per_point, height * per_point];
        let active = PcbLayerId(i32::from(s.doc.active_layer.0));
        let ratio = s.ui.advanced.pcb_selection_visibility_ratio;
        if ratio != 1.0 {
            prune_obscured(s, &host, &mut hits, active, ratio);
        }
        let items: Vec<ItemId> = hits.iter().map(|h| h.item).collect();
        let flashes = if host.footprint_editor { None } else { s.engine.as_ref().and_then(|engine| pad_flashes(engine.design(), &items)) };
        for hit in &mut hits {
            hit.bounds = corners(mirrored_box(s, Box2I::by_corners(hit.bounds.0, hit.bounds.1)));
            for cover in &mut hit.cover {
                *cover = corners(mirrored_box(s, Box2I::by_corners(cover.0, cover.1)));
            }
        }
        return Gathered::Guess(Guess { hits, at: real, pixel: per_point, screen, active, flashes, units });
    }
    let labels = (labels(board, &hits, units), Vec::new());
    Gathered::Picked(finish(pcb, board, Decided { kept: hits, more: Vec::new(), labels }))
}

fn prune_obscured(s: &State, host: &Host, hits: &mut Vec<Hit>, active: PcbLayerId, ratio: f64) {
    let board = host.board;
    let entries: Vec<Entry<ItemId>> = hits
        .iter()
        .map(|hit| Entry {
            key: hit.item,
            layers: hit.item.layer_set(board),
            parent: hit.item.parent_footprint().map(|f| ItemId::Footprint(f as u32)),
            keepout: matches!(hit.item.view(board), ItemRef::Zone(zone) if zone.is_rule_area && zone.do_not_allow_zone_fills),
        })
        .collect();
    let class = |item: ItemId| match item.kicad_type(board) {
        PCB_TRACE_T | PCB_ARC_T => ItemClass::Track,
        PCB_VIA_T => ItemClass::Via,
        PCB_PAD_T => ItemClass::Pad,
        PCB_ZONE_T => ItemClass::Zone,
        _ => ItemClass::Other,
    };
    let alpha = |entry: &Entry<ItemId>, layer: PcbLayerId| host.pcb.item_alpha(layer.0, class(entry.key));
    let removed = obscured(&entries, board.enabled_layers, visible_layers(&s.doc.layers), active, ratio, alpha);
    hits.retain(|hit| !removed.contains(&hit.item));
}

fn footprint_in_visible_layers(board: &Board, footprint: &Footprint, at: V2, reach: i32, layers: Lset, viewport: Box2I, direct_hit: bool) -> bool {
    if layers.contains(footprint.layer) {
        return true;
    }
    let Some(bbox) = layer_bounding_box(board, footprint, layers) else { return false };
    bbox.contains(at)
        && layers.seq().any(|layer| hit_test_on_layer_rect(board, footprint, viewport, layer))
        && (!direct_hit || layers.seq().any(|layer| hit_test_on_layer(board, footprint, at, reach, layer)))
}

fn owning_footprint(item: ItemId) -> Option<usize> {
    match item {
        ItemId::Footprint(f) => Some(f as usize),
        ItemId::Field { footprint, .. } | ItemId::Pad { footprint, .. } | ItemId::FpDrawing { footprint, .. } | ItemId::FpZone { footprint, .. } | ItemId::FpPoint { footprint, .. } => Some(footprint as usize),
        _ => None,
    }
}

pub(in crate::shell) fn single_footprint_of(pcb: &Pcb, board: &Board, selected: &[Kiid]) -> Option<usize> {
    let owner = |id: Kiid| pcb.painted(&id).iter().filter_map(|&painted| engine_item(painted)).filter(|item| item.uuid(board) == id).filter_map(owning_footprint).min();
    let mut single = None;
    for &id in selected {
        let found = owner(id)?;
        if single.is_some_and(|known| known != found) {
            return None;
        }
        single = Some(found);
    }
    single
}

fn footprint_handles(pcb: &Pcb, board: &Board, f: usize) -> Vec<Handle> {
    let fp = &board.footprints[f];
    let fields = (0..fp.fields.len()).map(|k| Painted::FpField(f, k));
    footprint_parts(board, f).chain(fields).flat_map(|part| pcb.handles(part).iter().copied()).collect()
}

pub(super) fn part_handles(pcb: &Pcb, part: Kiid) -> Vec<Handle> {
    let board = pcb.board();
    board.footprints.iter().position(|footprint| footprint.uuid == part).map(|f| footprint_handles(pcb, board, f)).unwrap_or_default()
}

fn footprint_cover(pcb: &Pcb, board: &Board, scene: &Scene, f: usize, text_margin: i32) -> Vec<(V2, V2)> {
    let fp = &board.footprints[f];
    let fields = (0..fp.fields.len()).map(|k| Painted::FpField(f, k));
    let texts = (0..fp.drawings.len()).filter(|&d| ItemId::FpDrawing { footprint: f as u32, drawing: d as u32 }.kicad_type(board) == PCB_TEXT_T).map(|d| Painted::FpDrawing(f, d));
    let pads = (0..fp.pads.len()).map(|p| Painted::FpPad(f, p));
    let pads = pads.filter_map(|part| box_of(scene, pcb.handles(part)));
    let margin = |(lo, hi): (V2, V2)| (V2::new(lo.x - text_margin, lo.y - text_margin), V2::new(hi.x + text_margin, hi.y + text_margin));
    pads.chain(fields.chain(texts).filter_map(|part| box_of(scene, pcb.handles(part))).map(margin)).collect()
}

fn hit_distance(board: &Board, geometry: &PickGeometry, hit: &Hit, at: V2, max_slop: f64, [screen_x, screen_y]: [f64; 2]) -> f64 {
    match hit.item.view(board) {
        ItemRef::PcbField(_) | ItemRef::PcbText(_) | ItemRef::PcbTextBox(_) if hit.distance <= max_slop => (hit.distance - max_slop / 2.0).max(0.0),
        ItemRef::Zone(zone) => {
            let edge = zone_edge_distance(&zone.outline, at);
            if edge <= max_slop / 2.0 {
                0.0
            } else if edge <= max_slop {
                max_slop / 2.0
            } else {
                hit.distance
            }
        }
        ItemRef::Footprint(_) => {
            let ItemId::Footprint(f) = hit.item else { unreachable!("a footprint hit is a footprint") };
            let (lo, hi) = hit.bounds;
            if f64::from(hi.x - lo.x) > screen_x || f64::from(hi.y - lo.y) > screen_y {
                return f64::from(i32::MAX / 2);
            }
            footprint_hull_distance(geometry, board, f as usize, at, max_slop).unwrap_or_else(|| {
                let dx = f64::from((lo.x - at.x).max(at.x - hi.x).max(0));
                let dy = f64::from((lo.y - at.y).max(at.y - hi.y).max(0));
                dx.hypot(dy)
            })
        }
        _ => hit.distance,
    }
}

pub(super) fn footprint_hull_distance(geometry: &PickGeometry, board: &Board, footprint: usize, at: V2, max_slop: f64) -> Option<f64> {
    let hull = geometry.hull(board, footprint)?;
    let mut actual = i32::MAX;
    hull.collide_point(at, max_slop as i32, Some(&mut actual), None);
    Some(f64::from(actual))
}

fn zone_edge_distance(outline: &[kelvin_engine::pcb::polyline::LineChain], at: V2) -> f64 {
    let [px, py] = [f64::from(at.x), f64::from(at.y)];
    outline
        .iter()
        .flat_map(|chain| {
            let n = chain.points.len();
            (0..n).map(move |k| (chain.points[k], chain.points[(k + 1) % n]))
        })
        .map(|(a, b)| {
            let (a, b) = ([f64::from(a.x), f64::from(a.y)], [f64::from(b.x), f64::from(b.y)]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx * dx + dy * dy;
            let t = if length > 0.0 { (((px - a[0]) * dx + (py - a[1]) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
            (px - a[0] - t * dx).hypot(py - a[1] - t * dy)
        })
        .fold(f64::INFINITY, f64::min)
}

fn box_area((lo, hi): (V2, V2)) -> f64 {
    f64::from(hi.x - lo.x) * f64::from(hi.y - lo.y)
}

fn coverage_area(board: &Board, hit: &Hit, at: V2, pixel: f64, max_slop: f64, exact: Option<f64>) -> f64 {
    let approximate = || match hit.item.view(board) {
        ItemRef::Track(track) => f64::from(track.width).powi(2),
        ItemRef::PcbShape(shape) => match shape.base.shape {
            ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier | ShapeType::EllipseArc => f64::from(shape.base.stroke.width).powi(2),
            ShapeType::Rectangle | ShapeType::Circle | ShapeType::Poly | ShapeType::Ellipse if !shape.base.is_any_fill() => f64::from(shape.base.stroke.width).powi(2),
            _ => box_area(hit.bounds),
        },
        _ => box_area(hit.bounds),
    };
    match hit.item.view(board) {
        ItemRef::Zone(zone) if zone_edge_distance(&zone.outline, at) <= max_slop / 2.0 => pixel.round().powi(2) * MAX_SLOP,
        ItemRef::Via(via) => f64::from(via.padstack.drill.size.x / 2).powi(2),
        _ => exact.unwrap_or_else(approximate),
    }
}

fn coverage_ratio(board: &Board, geometry: &PickGeometry, hits: &[Hit], footprint: &Hit, f: u32) -> f64 {
    let Some(mut region) = geometry.hull(board, f as usize).cloned() else { return 1.0 };
    let area = polygon_area(&mut region);
    if area == 0.0 {
        return 1.0;
    }
    let covers = |h: &Hit| match h.item {
        ItemId::Footprint(g) => g != f,
        item if item.parent_footprint() == Some(f as usize) => false,
        item => matches!(item.kicad_type(board), PCB_FIELD_T | PCB_TEXT_T | PCB_TEXTBOX_T | PCB_SHAPE_T | PCB_BARCODE_T | PCB_TRACE_T | PCB_ARC_T | PCB_VIA_T),
    };
    let others = hits.iter().filter(|h| covers(h)).map(|h| h.bounds);
    let mut covered = ShapePolySet::new();
    for (lo, hi) in footprint.cover.iter().copied().chain(others) {
        covered.add_outline(&ShapeLineChain::from_points(&[lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)], true));
    }
    covered.boolean_intersection(&region);
    (polygon_area(&mut covered) / area).min(1.0)
}

#[allow(clippy::too_many_arguments)]
fn guess(board: &Board, geometry: &PickGeometry, flashes: Option<&Flashes>, hits: &mut Vec<Hit>, at: V2, pixel: f64, screen: [f64; 2], active: PcbLayerId) -> Vec<Hit> {
    let mut set_aside = Vec::new();
    if active == F_SILKS || active == B_SILKS {
        let silk_types = [PCB_FIELD_T, PCB_TEXT_T, PCB_TEXTBOX_T, PCB_TABLE_T, PCB_TABLECELL_T, PCB_SHAPE_T, PCB_BARCODE_T];
        let preferred: Vec<bool> = hits.iter().map(|h| silk_types.contains(&h.item.kicad_type(board)) && matches!(h.item.layer(board), F_SILKS | B_SILKS)).collect();
        if preferred.iter().any(|&p| p) {
            let mut k = 0;
            hits.retain(|_| {
                k += 1;
                preferred[k - 1]
            });
            if hits.len() == 1 {
                return set_aside;
            }
        }
    }
    let single_pixel = pixel.round();
    let max_slop = (MAX_SLOP * pixel).round();
    let view = Box2I::by_corners(V2::new(0, 0), V2::new(screen[0] as i32, screen[1] as i32));
    let measure = |hits: &[Hit], with_area: bool| {
        let items: Vec<ItemId> = hits.iter().map(|h| h.item).collect();
        flashes.map_or_else(|| items.iter().map(|_| Coverage { distance: None, area: None }).collect(), |flashes| coverage(board, flashes, geometry, &items, at, pixel, Some(view), with_area))
    };
    let slop: Vec<f64> = measure(hits, false).iter().zip(hits.iter()).map(|(exact, h)| exact.distance.map_or_else(|| hit_distance(board, geometry, h, at, max_slop, screen), f64::from)).collect();
    let min_slop = slop.iter().copied().fold(f64::INFINITY, f64::min);
    if min_slop.is_finite() {
        transfer(hits, &mut set_aside, |k, _| slop[k] > min_slop + single_pixel);
    }
    let exact = measure(hits, true);
    let mut by_area: Vec<(usize, f64)> = hits.iter().enumerate().map(|(k, h)| (k, coverage_area(board, h, at, pixel, max_slop, exact[k].area))).collect();
    by_area.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut rejected: HashSet<usize> = HashSet::new();
    let mut rejecting = false;
    for k in 1..by_area.len() {
        rejecting |= by_area[k].1 > by_area[k - 1].1 * SIZE_RATIO;
        if rejecting {
            rejected.insert(by_area[k].0);
        }
    }
    let footprints: Vec<(usize, u32)> = (0..hits.len()).filter(|k| rejected.contains(k)).filter_map(|k| if let ItemId::Footprint(f) = hits[k].item { Some((k, f)) } else { None }).collect();
    let ratios = match flashes {
        Some(_) => {
            let items: Vec<ItemId> = hits.iter().map(|h| h.item).collect();
            coverage_ratios(board, geometry, &items, &footprints.iter().map(|&(_, f)| f as usize).collect::<Vec<_>>(), pixel)
        }
        None => footprints.iter().map(|_| None).collect(),
    };
    for (&(k, f), ratio) in footprints.iter().zip(ratios) {
        if ratio.unwrap_or_else(|| coverage_ratio(board, geometry, hits, &hits[k], f)) > MAX_COVER_RATIO {
            rejected.remove(&k);
        }
    }
    if hits.len() > rejected.len() {
        transfer(hits, &mut set_aside, |k, _| rejected.contains(&k));
    }
    if hits.len() > 1 && hits.iter().any(|h| h.item.is_on_layer(board, active)) {
        transfer(hits, &mut set_aside, |_, h| !h.item.is_on_layer(board, active));
    }
    set_aside
}

fn transfer(hits: &mut Vec<Hit>, set_aside: &mut Vec<Hit>, out: impl Fn(usize, &Hit) -> bool) {
    let all = std::mem::take(hits);
    for (k, h) in all.into_iter().enumerate() {
        if out(k, &h) { set_aside.push(h) } else { hits.push(h) }
    }
}

fn filter_for_hierarchy(host: &Host, scene: &Scene, entered: Option<Kiid>, hits: Vec<Hit>) -> Vec<Hit> {
    let board = host.board;
    let groups = Groups::of_board(board);
    let mut kept: Vec<Hit> = Vec::new();
    for hit in hits {
        let start = host.top(hit.item).uuid(board);
        if entered.is_some_and(|scope| !groups.within_scope(start, scope)) {
            continue;
        }
        let Some(top) = groups.top_level(start, entered).filter(|&top| top != hit.item.uuid(board)) else {
            kept.push(hit);
            continue;
        };
        let Some(item) = board_group_item(board, top) else {
            kept.push(hit);
            continue;
        };
        match kept.iter_mut().find(|other| other.item == item) {
            Some(other) => other.distance = other.distance.min(hit.distance),
            None => {
                let handles = host.pcb.painted(&top).iter().flat_map(|&painted| host.pcb.handles(painted).iter().copied()).collect();
                kept.push(Hit { item, distance: hit.distance, handles, bounds: hit.bounds, scene_box: None, cover: Vec::new() });
            }
        }
    }
    for hit in &mut kept {
        if matches!(hit.item, ItemId::Group(_) | ItemId::FpGroup { .. }) {
            let boxes = host.pcb.painted(&hit.item.uuid(board)).iter().filter_map(|&painted| box_of(scene, host.pcb.handles(painted)));
            if let Some(joined) = boxes.reduce(|(alo, ahi), (blo, bhi)| (V2::new(alo.x.min(blo.x), alo.y.min(blo.y)), V2::new(ahi.x.max(bhi.x), ahi.y.max(bhi.y)))) {
                hit.bounds = joined;
            }
        }
    }
    kept
}

pub struct BoardEditor(pub usize);

impl Editor for BoardEditor {
    fn canvas(&self) -> usize {
        self.0
    }

    fn nm_per_iu(&self) -> f64 {
        1.0
    }

    fn filter_rows(&self) -> &'static [Row] {
        BOARD_ROWS
    }

    fn point(&self, s: &State, at: V2, accuracy: f64, mods: Modifiers) -> Picked {
        point(s, at, accuracy, mods)
    }

    fn area(&self, s: &State, region: &Area) -> Vec<Kiid> {
        area(s, region)
    }

    fn anchors(&self, s: &State, lo: V2, hi: V2, keep: &dyn Fn(Kiid) -> bool) -> Vec<Anchor> {
        grid::board_anchors(s, lo, hi, keep)
    }

    fn grid_origin(&self, s: &State) -> V2 {
        let origin = host(s).map_or(V2::ZERO, |host| host.board.design.grid_origin);
        self.mirror(s, origin)
    }

    fn mirror(&self, s: &State, p: V2) -> V2 {
        mirror(s, p)
    }

    fn moving(&self, s: &State) -> Moving {
        let Some(host) = host(s) else { return Moving::default() };
        let (pcb, board) = (host.pcb, host.board);
        if pcb.holds_board(board) {
            return moving_of_painted(&host, &s.selected);
        }
        let painted: Vec<(Painted, ItemId)> = board_items(board).into_iter().filter_map(|p| Some((p, engine_item(p)?))).collect();
        let picked: BTreeSet<ItemId> = painted.iter().map(|&(_, item)| item).filter(|&item| s.selected.contains(&item.uuid(board))).map(|item| host.mover(item)).collect();
        let (locked, kept): (BTreeSet<ItemId>, BTreeSet<ItemId>) = picked.into_iter().partition(|&item| !host.footprint_editor && locked(board, item));
        let handles = painted.iter().filter(|&&(_, item)| kept.contains(&host.mover(item)) || kept.contains(&host.top(item))).flat_map(|&(p, _)| pcb.handles(p).iter().copied()).collect();
        Moving { ids: kept.iter().map(|item| item.uuid(board)).collect(), handles, locked: locked.len() }
    }
}

fn board_order(item: Painted) -> (u8, usize, u8, usize) {
    match item {
        Painted::Track(i) => (0, i, 0, 0),
        Painted::Drawing(i) => (1, i, 0, 0),
        Painted::Zone(i) => (2, i, 0, 0),
        Painted::Point(i) => (3, i, 0, 0),
        Painted::Footprint(f) => (4, f, 0, 0),
        Painted::FpPad(f, i) => (4, f, 1, i),
        Painted::FpDrawing(f, i) => (4, f, 2, i),
        Painted::FpField(f, i) => (4, f, 3, i),
        Painted::FpZone(f, i) => (4, f, 4, i),
        Painted::FpPoint(f, i) => (4, f, 5, i),
        Painted::BoardOutline => (5, 0, 0, 0),
    }
}

fn moving_of_painted(host: &Host, selected: &HashSet<Kiid>) -> Moving {
    let (pcb, board) = (host.pcb, host.board);
    let picked: BTreeSet<ItemId> = selected
        .iter()
        .flat_map(|id| pcb.painted(id).iter().filter_map(|&p| engine_item(p)).filter(move |item| item.uuid(board) == *id))
        .map(|item| host.mover(item))
        .collect();
    let (locked, kept): (BTreeSet<ItemId>, BTreeSet<ItemId>) = picked.into_iter().partition(|&item| !host.footprint_editor && locked(board, item));
    let mut moved: Vec<Painted> = kept.iter().flat_map(|&top| pcb.painted(&top.uuid(board)).iter().copied().filter(move |&p| engine_item(p).is_some_and(|item| host.mover(item) == top || host.top(item) == top))).collect();
    moved.sort_by_key(|&p| board_order(p));
    moved.dedup();
    let handles = moved.into_iter().flat_map(|p| pcb.handles(p).iter().copied()).collect();
    Moving { ids: kept.iter().map(|item| item.uuid(board)).collect(), handles, locked: locked.len() }
}

pub fn kind(board: &Board, item: ItemId) -> BoardKind {
    match item.view(board) {
        ItemRef::Footprint(_) => BoardKind::Footprint,
        ItemRef::Pad(_) => BoardKind::Pad,
        ItemRef::Track(_) => BoardKind::Track,
        ItemRef::Via(_) => BoardKind::Via,
        ItemRef::Zone(zone) if zone.is_rule_area => BoardKind::Keepout,
        ItemRef::Zone(_) => BoardKind::Zone,
        ItemRef::PcbShape(_) | ItemRef::Target(_) => BoardKind::Graphics,
        ItemRef::ReferenceImage(_) if item.parent_footprint().is_some() => BoardKind::TextOfFootprintImage,
        ItemRef::ReferenceImage(_) => BoardKind::Graphics,
        ItemRef::PcbField(_) | ItemRef::PcbText(_) | ItemRef::PcbTextBox(_) | ItemRef::PcbTable(_) | ItemRef::PcbTableCell(_) => BoardKind::Text,
        ItemRef::Dimension(_) => BoardKind::Dimension,
        ItemRef::Point(_) => BoardKind::Point,
        _ => BoardKind::Other,
    }
}

pub fn locked(board: &Board, item: ItemId) -> bool {
    let own = match item.view(board) {
        ItemRef::Footprint(fp) => fp.locked,
        ItemRef::Track(track) => track.locked,
        ItemRef::Via(via) => via.locked,
        ItemRef::Zone(zone) => zone.locked,
        ItemRef::PcbShape(shape) => shape.locked,
        ItemRef::PcbText(text) => text.locked,
        ItemRef::PcbField(field) => field.text.locked,
        ItemRef::PcbTextBox(textbox) => textbox.locked,
        ItemRef::PcbTable(table) => table.locked,
        ItemRef::Target(target) => target.locked,
        ItemRef::ReferenceImage(image) => image.locked,
        ItemRef::Barcode(barcode) => barcode.locked,
        ItemRef::Point(point) => point.locked,
        ItemRef::Dimension(dimension) => dimension.text.locked,
        _ => false,
    };
    own || item.parent_footprint().is_some_and(|f| board.footprints[f].locked)
}
