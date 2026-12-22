// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb.cpp and
// eeschema/api/api_handler_sch.cpp (handleSelectItems), pcbnew/tools/board_editor_control.cpp
// (doCrossProbePcbToSch) and eeschema/tools/sch_editor_control.cpp (doCrossProbeSchToPcb).

use std::collections::HashSet;
use std::sync::Arc;

use kelvin_api::kiapi::backplane::embed::{self as pb, FrameKind, ItemNames};
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::kiapi::common::types::Kiid as ApiId;
use kelvin_api::server::{status, unhandled};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::sch::{Connected, connected_items};

use super::{Session, dialog_open, flipped, on_side};
use super::commands::{Answer, known};
use crate::shell::{State, View, plan};

const BOARD_ROOM: i64 = 1_000_000;
const SHEET_ROOM: i64 = 25_400;
const SHEET_UNIT: i64 = 100;

#[derive(Default)]
struct Hits {
    ids: Vec<(usize, Kiid)>,
    found: ItemNames,
    missing: ItemNames,
    ids_missing: Vec<ApiId>,
}

#[derive(Default)]
pub struct Told {
    ids: Arc<HashSet<Kiid>>,
}

fn unique(list: &mut Vec<String>, name: String) {
    if !name.is_empty() && !list.contains(&name) {
        list.push(name);
    }
}

fn sort(name: &str, hit: bool, found: &mut Vec<String>, missing: &mut Vec<String>) {
    if hit { found.push(name.to_owned()) } else { missing.push(name.to_owned()) }
}

fn track(track: &BoardTrack) -> (Kiid, i32) {
    match track {
        BoardTrack::Track(track) => (track.uuid, track.net),
        BoardTrack::Via(via) => (via.uuid, via.net),
    }
}

fn on_board(board: &Board, exists: impl Fn(Kiid) -> bool, request: &pb::SelectItems) -> (Hits, Vec<i32>) {
    let mut hits = Hits::default();
    let footprint = |reference: &str| board.footprints.iter().find(|footprint| footprint.reference() == reference);
    for reference in &request.references {
        let hit = footprint(reference);
        hits.ids.extend(hit.map(|footprint| (0, footprint.uuid)));
        sort(reference, hit.is_some(), &mut hits.found.references, &mut hits.missing.references);
    }
    for name in &request.pins {
        let pads: Vec<_> = name
            .rsplit_once('.')
            .and_then(|(reference, number)| Some((footprint(reference)?, number)))
            .map(|(footprint, number)| footprint.pads.iter().filter(|pad| pad.number == number).map(|pad| (0, pad.uuid)).collect())
            .unwrap_or_default();
        sort(name, !pads.is_empty(), &mut hits.found.pins, &mut hits.missing.pins);
        hits.ids.extend(pads);
    }
    let mut nets = Vec::new();
    for name in &request.nets {
        let net = board.find_net_by_name(name).filter(|code| *code > 0);
        sort(name, net.is_some(), &mut hits.found.nets, &mut hits.missing.nets);
        nets.extend(net);
    }
    for id in &request.ids {
        match Kiid::parse(&id.value).filter(|id| exists(*id)) {
            Some(found) => hits.ids.push((0, found)),
            None => hits.ids_missing.push(id.clone()),
        }
    }
    (hits, nets)
}

fn same_net(net: &str, name: &str) -> bool {
    net == name || net.strip_prefix('/') == Some(name) || name.strip_prefix('/') == Some(net)
}

fn in_schematic(s: &State, schematic: &Schematic, request: &pb::SelectItems) -> (Hits, String) {
    let mut hits = Hits::default();
    let symbols = |reference: &str| -> Vec<(usize, Kiid)> {
        let of = s.doc.components.iter().filter(|component| component.reference == reference);
        let mut symbols: Vec<_> = of.flat_map(|component| &component.symbols).map(|symbol| (symbol.sheet, symbol.id)).collect();
        symbols.sort_unstable();
        symbols
    };
    let items = |sheet: usize| schematic.hierarchy.get(sheet).and_then(|path| schematic.screens.get(path.screen)).map_or(&[][..], |screen| &screen.screen.items[..]);
    for reference in &request.references {
        let of = symbols(reference);
        sort(reference, !of.is_empty(), &mut hits.found.references, &mut hits.missing.references);
        hits.ids.extend(of);
    }
    for name in &request.pins {
        let mut pins = Vec::new();
        if let Some((reference, number)) = name.rsplit_once('.') {
            for (sheet, id) in symbols(reference) {
                let symbol = items(sheet).iter().find_map(|item| match item {
                    SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol),
                    _ => None,
                });
                pins.extend(symbol.and_then(|symbol| symbol.pins.iter().find(|pin| pin.number == number)).map(|pin| (sheet, pin.uuid)));
            }
        }
        sort(name, !pins.is_empty(), &mut hits.found.pins, &mut hits.missing.pins);
        hits.ids.extend(pins);
    }
    let mut highlighted = String::new();
    if let Some(settings) = s.sheets.as_ref().map(|sheets| &sheets.settings).filter(|_| !request.nets.is_empty()) {
        let sheets = connected_items(schematic, settings);
        for name in &request.nets {
            let on_net = |(sheet, items): (usize, &Vec<Connected>)| -> Vec<(usize, Kiid, String)> {
                items.iter().filter(|item| !item.sheet_pin && same_net(&item.net, name)).map(|item| (sheet, item.id, item.net.clone())).collect()
            };
            let of: Vec<_> = sheets.iter().enumerate().flat_map(on_net).collect();
            sort(name, !of.is_empty(), &mut hits.found.nets, &mut hits.missing.nets);
            if highlighted.is_empty() && let Some((_, _, net)) = of.first() {
                highlighted.clone_from(net);
            }
            hits.ids.extend(of.into_iter().map(|(sheet, id, _)| (sheet, id)));
        }
    } else {
        hits.missing.nets.clone_from(&request.nets);
    }
    for id in &request.ids {
        let wanted = Kiid::parse(&id.value);
        let before = hits.ids.len();
        for sheet in 0..schematic.hierarchy.len() {
            hits.ids.extend(items(sheet).iter().map(SchItem::uuid).filter(|id| Some(*id) == wanted).map(|id| (sheet, id)));
        }
        if hits.ids.len() == before {
            hits.ids_missing.push(id.clone());
        }
    }
    (hits, highlighted)
}

fn corner(at: [i64; 2]) -> V2 {
    let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    V2::new(clamp(at[0]), clamp(at[1]))
}

fn aim(s: &mut State, view: View, request: &pb::SelectItems, nets: &[i32]) {
    let (unit, room) = if view == View::Schematic { (SHEET_UNIT, SHEET_ROOM) } else { (1, BOARD_ROOM) };
    let asked = request.zoom_box_nm.as_ref().and_then(|asked| Some((asked.position.unwrap_or_default(), asked.size?)));
    if let Some((at, size)) = asked.filter(|(_, size)| size.x_nm > 0 && size.y_nm > 0) {
        let (lo, hi) = (corner([at.x_nm / unit, at.y_nm / unit]), corner([(at.x_nm + size.x_nm) / unit, (at.y_nm + size.y_nm) / unit]));
        let (lo, hi) = if flipped(s, view) { (V2::new(-hi.x, lo.y), V2::new(-lo.x, hi.y)) } else { (lo, hi) };
        s.frame_for_the_host(view, lo, hi);
        return;
    }
    if request.zoom && let Some((lo, hi)) = s.bounds_for_the_host(view, nets) {
        let (width, height) = (i64::from(hi.x) - i64::from(lo.x), i64::from(hi.y) - i64::from(lo.y));
        let more = width.max(height) / 5 + room;
        s.frame_for_the_host(view, corner([i64::from(lo.x) - more, i64::from(lo.y) - more]), corner([i64::from(hi.x) + more, i64::from(hi.y) + more]));
    } else if let Some(at) = &request.at_nm {
        s.centre_for_the_host(view, on_side(s, view, corner([at.x_nm / unit, at.y_nm / unit])));
    }
}

pub fn select(s: &mut State, session: &Session, request: &pb::SelectItems) -> Answer<pb::SelectItemsResponse> {
    let kind = known(request.kind)?;
    let view = match kind {
        FrameKind::FkPcb => View::Board,
        FrameKind::FkSch => View::Schematic,
        _ => return Err(unhandled()),
    };
    if session.link.frame(kind).is_none() {
        return Err(unhandled());
    }
    if dialog_open(s) {
        return Err(status(ApiStatusCode::AsBusy, "a dialog is open"));
    }
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return Err(unhandled()) };
    let (board, nets) = design.board.as_ref().map(|(_, board)| on_board(board, |id| s.on_the_board(id), request)).unwrap_or_default();
    let (sheets, net) = design.schematic.as_ref().map(|schematic| in_schematic(s, schematic, request)).unwrap_or_default();
    let asked_sheet = design.schematic.as_ref().filter(|_| !request.sheet_path.is_empty()).and_then(|schematic| {
        let wanted: Vec<Kiid> = request.sheet_path.split('/').filter_map(Kiid::parse).collect();
        schematic.hierarchy.iter().position(|sheet| wanted.is_empty() || sheet.path.0 == wanted)
    });
    if kind == FrameKind::FkSch && let Some(sheet) = asked_sheet.or_else(|| sheets.ids.first().map(|(sheet, _)| *sheet)) && s.sheets.as_ref().is_some_and(|shown| shown.current != sheet) {
        s.go_to_sheet(sheet);
    }
    let ids = || board.ids.iter().chain(&sheets.ids).map(|(_, id)| *id);
    s.selection_order.clear();
    for id in ids() {
        if !s.selection_order.contains(&id) {
            s.selection_order.push(id);
        }
    }
    if view != View::Board || plan::view(s).is_none() {
        s.set_selection(ids().collect());
        s.highlight_for_the_host(&nets, &net);
    }
    aim(s, view, request, &nets);
    let own = if kind == FrameKind::FkPcb { board } else { sheets };
    Ok(pb::SelectItemsResponse { found: Some(own.found), not_found: Some(own.missing), kind: kind as i32, ids_not_found: own.ids_missing })
}

pub(super) fn board_names(s: &State, board: &Board) -> ItemNames {
    let mut names = ItemNames::default();
    let place = |id: Kiid| s.selected.contains(&id).then(|| s.selection_order.iter().position(|other| *other == id));
    let (mut references, mut pins, mut nets) = (Vec::new(), Vec::new(), Vec::new());
    for footprint in &board.footprints {
        references.extend(place(footprint.uuid).map(|at| (at, footprint.reference().to_owned())));
        pins.extend(footprint.pads.iter().filter_map(|pad| Some((place(pad.uuid)?, format!("{}.{}", footprint.reference(), pad.number)))));
        nets.extend(footprint.zones.iter().filter_map(|zone| Some((place(zone.uuid)?, zone.net))));
    }
    nets.extend(board.tracks.iter().map(track).filter_map(|(id, net)| Some((place(id)?, net))));
    nets.extend(board.zones.iter().filter_map(|zone| Some((place(zone.uuid)?, zone.net))));
    references.sort();
    pins.sort();
    nets.sort_unstable();
    references.into_iter().for_each(|(_, name)| unique(&mut names.references, name));
    pins.into_iter().for_each(|(_, name)| unique(&mut names.pins, name));
    nets.into_iter().filter(|(_, net)| *net > 0).for_each(|(_, net)| unique(&mut names.nets, board.net_name(net).to_owned()));
    names
}

pub(super) fn sheet_names(s: &State, schematic: &Schematic) -> ItemNames {
    let mut names = ItemNames::default();
    let Some(sheets) = s.sheets.as_ref() else { return names };
    let reference = |id: Kiid| {
        let of = |component: &&crate::shell::model::ComponentEntry| component.symbols.iter().any(|symbol| symbol.id == id && symbol.sheet == sheets.current);
        s.doc.components.iter().find(of).map(|component| component.reference.clone()).unwrap_or_default()
    };
    let mut others = Vec::new();
    let screen = sheets.screen(schematic);
    for id in s.selection_order.iter().filter(|id| s.selected.contains(id)) {
        let named = screen.items.iter().any(|item| {
            let SchItem::Symbol(symbol) = item else { return false };
            if symbol.uuid == *id {
                unique(&mut names.references, reference(*id));
                return true;
            }
            let pin = symbol.pins.iter().find(|pin| pin.uuid == *id);
            if let Some(pin) = pin {
                unique(&mut names.pins, format!("{}.{}", reference(symbol.uuid), pin.number));
            }
            pin.is_some()
        });
        if !named {
            others.push(*id);
        }
    }
    if !others.is_empty() {
        let connected = connected_items(schematic, &sheets.settings);
        let here = connected.get(sheets.current).map_or(&[][..], |items| &items[..]);
        for id in others {
            here.iter().filter(|item| item.id == id).for_each(|item| unique(&mut names.nets, item.net.clone()));
        }
    }
    names
}

impl Told {
    pub fn is_the_host_s(&mut self, s: &State) {
        self.ids = Arc::clone(&s.selected);
    }

    pub fn report(&mut self, s: &State, session: &Session) {
        if Arc::ptr_eq(&self.ids, &s.selected) {
            return;
        }
        let same = self.ids == s.selected;
        self.ids = Arc::clone(&s.selected);
        let Some(design) = s.engine.as_ref().map(|engine| engine.design()).filter(|_| !same) else { return };
        let (kind, names) = match (s.ui.view, &design.board, &design.schematic) {
            (View::Board | View::Board3d, Some((_, board)), _) => (FrameKind::FkPcb, board_names(s, board)),
            (View::Schematic, _, Some(schematic)) => (FrameKind::FkSch, sheet_names(s, schematic)),
            _ => return,
        };
        if let Some(frame) = session.link.frame(kind) {
            session.link.post_selection(frame, names);
        }
    }
}
