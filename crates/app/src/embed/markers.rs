// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) FillEmbedMarker, handleGetMarkers, handleSetHostMarkers,
// handleClickMarker and onCanvasClick of pcbnew/api/api_handler_pcb.cpp and eeschema/api/api_handler_sch.cpp, and
// common/preview_items/host_markers_item.cpp.

use std::collections::{BTreeMap, HashSet};
use std::sync::PoisonError;

use kelvin_api::kiapi::backplane::embed::{self as pb, EventType, FrameKind, MarkerSeverity};
use kelvin_api::kiapi::common::ApiResponseStatus;
use kelvin_api::kiapi::common::types::{Kiid as ApiId, Vector2};
use kelvin_api::server::bad_request;
use kelvin_engine::geom::V2;
use kelvin_engine::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::drc::marker_list::DrcPage;
use kelvin_engine::rc_tree::{ItemDetail, MarkerNode};
use kelvin_engine::sch::screen::SchItem;
use rune::{El, el};

use super::checks::{Checking, checker_of, kind_of};
use super::commands::Answer;
use super::{SESSION, Session, on_side};
use crate::shell::checks::{Checker, Found};
use crate::shell::tools::{marker_at, screen};
use crate::shell::{State, View};
use crate::theme::srgb;

const SHEET_UNIT: i64 = 100;
const RADIUS: f32 = 9.0;
const RING: f32 = 2.5;
const DOT: f32 = 3.0;
const REACH: f32 = 10.0;
const FILL: f32 = 0.22;

pub(super) struct Held {
    marker: pb::HostMarker,
    at: Option<V2>,
    items: HashSet<Kiid>,
    sheet: Vec<Kiid>,
}

pub(super) type Sets = BTreeMap<(i32, String), Vec<Held>>;

fn unit(checker: Checker) -> i64 {
    if checker == Checker::Electrical { SHEET_UNIT } else { 1 }
}

fn view_of(checker: Checker) -> View {
    if checker == Checker::Electrical { View::Schematic } else { View::Board }
}

fn nm(at: V2, unit: i64) -> Option<Vector2> {
    Some(Vector2 { x_nm: i64::from(at.x) * unit, y_nm: i64::from(at.y) * unit })
}

fn api_id(id: Kiid) -> ApiId {
    ApiId { value: id.to_string() }
}

fn sheet_ids(path: &str) -> Vec<Kiid> {
    path.split('/').filter_map(Kiid::parse).collect()
}

fn sheet_shown(s: &State) -> Option<&[Kiid]> {
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    Some(&schematic.hierarchy.get(s.sheets.as_ref()?.current)?.path.0)
}

fn go_to(s: &mut State, sheet: &[Kiid]) {
    let of = |s: &State| s.engine.as_ref()?.design().schematic.as_ref()?.hierarchy.iter().position(|path| path.path.0 == sheet);
    if let Some(index) = of(s).filter(|index| s.sheets.as_ref().is_some_and(|sheets| sheets.current != *index)) {
        s.go_to_sheet(index);
    }
}

fn marker(id: Kiid, found: &Found) -> pb::Marker {
    let filled = |node: &MarkerNode, key: &str, at: V2, unit: i64, details: &[ItemDetail]| {
        let severity = match node.severity {
            RPT_SEVERITY_EXCLUSION => "exclusion",
            RPT_SEVERITY_ERROR => "error",
            _ => "warning",
        };
        let detail = |item: &ItemDetail| pb::MarkerItem { id: Some(api_id(item.id)), description: item.text.clone(), at_nm: nm(item.at, unit), sheet_path: item.sheet.clone() };
        pb::Marker {
            r#type: key.to_owned(),
            severity: severity.to_owned(),
            excluded: node.is_excluded(),
            message: node.message().to_owned(),
            at_nm: nm(at, unit),
            items: node.items.iter().map(|(id, _)| api_id(*id)).collect(),
            id: Some(api_id(id)),
            items_detail: details.iter().map(detail).collect(),
            group: "violation".to_owned(),
            comment: node.comment.clone().unwrap_or_default(),
            ..pb::Marker::default()
        }
    };
    match found {
        Found::Design(marker) => {
            let mut out = filled(&marker.node, marker.code.settings_key(), marker.position, 1, &marker.details);
            out.rule = marker.rule.clone().unwrap_or_default();
            out.layer.clone_from(&marker.layer);
            match marker.page {
                DrcPage::Violations => {}
                DrcPage::Unconnected => out.group = "unconnected".to_owned(),
                DrcPage::Parity => out.group = "parity".to_owned(),
            }
            out
        }
        Found::Electrical(marker) => {
            let mut out = filled(&marker.node, marker.code.key(), marker.position, SHEET_UNIT, &marker.details);
            out.sheet_path.clone_from(marker.sheets.first().unwrap_or(&marker.sheet));
            for item in out.items_detail.iter_mut().filter(|item| item.sheet_path.is_empty()) {
                item.sheet_path.clone_from(&out.sheet_path);
            }
            out
        }
    }
}

fn found(s: &mut State, checking: &mut Checking, checker: Checker) -> Vec<(u32, pb::Marker)> {
    s.found_markers(checker).iter().map(|(id, found)| (*id, marker(checking.marker_id(*id), found))).collect()
}

impl Held {
    fn on_view(&self, s: &State, checker: Checker) -> Option<V2> {
        if checker == Checker::Electrical && !self.sheet.is_empty() && sheet_shown(s) != Some(&self.sheet[..]) {
            return None;
        }
        self.at.map(|at| on_side(s, view_of(checker), at)).or_else(|| s.centre_of_items(view_of(checker), &self.items))
    }

    fn listed(&self, s: &State, checker: Checker, set: &str) -> pb::Marker {
        let severity = match self.marker.severity() {
            MarkerSeverity::MsError => "error",
            MarkerSeverity::MsWarning => "warning",
            MarkerSeverity::MsInfo => "info",
        };
        let on_items = || self.on_view(s, checker).map(|at| on_side(s, view_of(checker), at));
        pb::Marker {
            r#type: "host".to_owned(),
            severity: severity.to_owned(),
            message: self.marker.title.clone(),
            at_nm: self.at.or_else(on_items).and_then(|at| nm(at, unit(checker))),
            items: self.marker.items.clone(),
            sheet_path: self.marker.sheet_path.clone(),
            host: Some(pb::MarkerRef { set: set.to_owned(), id: self.marker.id.clone() }),
            layer: self.marker.layer.clone(),
            ..pb::Marker::default()
        }
    }
}

pub(super) fn list(s: &mut State, session: &Session, checking: &mut Checking, request: &pb::GetMarkers) -> Answer<pb::GetMarkersResponse> {
    let checker = checker_of(session, request.kind)?;
    let mut markers: Vec<pb::Marker> = found(s, checking, checker).into_iter().map(|(_, marker)| marker).collect();
    if request.include_host {
        let sets = session.markers.lock().unwrap_or_else(PoisonError::into_inner);
        let own = sets.iter().filter(|((kind, _), _)| *kind == request.kind);
        markers.extend(own.flat_map(|((_, set), held)| held.iter().map(|held| held.listed(s, checker, set))));
    }
    Ok(pb::GetMarkersResponse { markers })
}

fn sheet_of_item(s: &State, items: &HashSet<Kiid>) -> Option<(Vec<Kiid>, String)> {
    let schematic = s.engine.as_ref()?.design().schematic.as_ref()?;
    let holds = |screen: usize| schematic.screens.get(screen).is_some_and(|screen| screen.screen.items.iter().map(SchItem::uuid).any(|id| items.contains(&id)));
    schematic.hierarchy.iter().find(|sheet| holds(sheet.screen)).map(|sheet| (sheet.path.0.clone(), sheet.path.as_string()))
}

pub(super) fn set(s: &State, session: &Session, request: pb::SetHostMarkers) -> Answer<pb::SetHostMarkersResponse> {
    let checker = checker_of(session, request.kind)?;
    let unit = unit(checker);
    let place = |mut marker: pb::HostMarker| {
        let at = marker.at_nm.as_ref().map(|at| V2::new((at.x_nm / unit) as i32, (at.y_nm / unit) as i32));
        let items: HashSet<Kiid> = marker.items.iter().filter_map(|id| Kiid::parse(&id.value)).collect();
        let mut sheet = sheet_ids(&marker.sheet_path);
        let known = match checker {
            Checker::Design => items.iter().any(|id| s.on_the_board(*id)),
            Checker::Electrical => sheet_of_item(s, &items).is_some_and(|(ids, path)| {
                if sheet.is_empty() {
                    (sheet, marker.sheet_path) = (ids, path);
                }
                true
            }),
        };
        (at.is_some() || known).then_some(Held { marker, at, items, sheet })
    };
    let held: Vec<Held> = request.markers.into_iter().filter_map(place).collect();
    let count = i32::try_from(held.len()).unwrap_or(i32::MAX);
    let mut sets = session.markers.lock().unwrap_or_else(PoisonError::into_inner);
    if held.is_empty() {
        sets.remove(&(request.kind, request.set));
    } else {
        sets.insert((request.kind, request.set), held);
    }
    Ok(pb::SetHostMarkersResponse { count })
}

fn post(session: &Session, kind: FrameKind, host: Option<pb::MarkerRef>, drc: Option<pb::Marker>) -> u64 {
    session.link.push(pb::Event { r#type: EventType::EtMarkerClicked as i32, frame: session.link.frame(kind), marker: host, drc_marker: drc, ..pb::Event::default() })
}

pub(super) fn click(s: &mut State, session: &Session, checking: &mut Checking, request: &pb::ClickMarker) -> Answer<pb::ClickMarkerResponse> {
    let checker = checker_of(session, request.kind)?;
    let (kind, view) = (kind_of(checker), view_of(checker));
    let editor = if checker == Checker::Design { "the PCB editor" } else { "the schematic editor" };
    let missing = |what: &str| -> ApiResponseStatus { bad_request(format!("ClickMarker: no marker {what} in {editor}")) };
    if let Some(host) = request.host.as_ref().filter(|host| !host.id.is_empty()) {
        let sets = session.markers.lock().unwrap_or_else(PoisonError::into_inner);
        let held = sets.get(&(request.kind, host.set.clone())).and_then(|held| held.iter().find(|held| held.marker.id == host.id));
        let held = held.ok_or_else(|| missing(&format!("{}/{}", host.set, host.id)))?;
        if request.zoom {
            go_to(s, &held.sheet);
            if let Some(at) = held.on_view(s, checker) {
                s.centre_for_the_host(view, at);
            }
        }
        return Ok(pb::ClickMarkerResponse { event_seq: post(session, kind, Some(host.clone()), None) });
    }
    let wanted = request.marker.as_ref().map_or("", |id| id.value.as_str());
    let of = found(s, checking, checker).into_iter().find(|(_, marker)| marker.id.as_ref().is_some_and(|id| id.value == wanted));
    let (id, marker) = of.ok_or_else(|| missing(wanted))?;
    go_to(s, &sheet_ids(&marker.sheet_path));
    s.mark_as_clicked(checker, id);
    if request.zoom && let Some(at) = &marker.at_nm {
        let at = V2::new((at.x_nm / unit(checker)) as i32, (at.y_nm / unit(checker)) as i32);
        s.centre_for_the_host(view, on_side(s, view, at));
    }
    Ok(pb::ClickMarkerResponse { event_seq: post(session, kind, None, Some(marker)) })
}

fn drawn(s: &State, session: &Session) -> Option<(Checker, Vec<(pb::MarkerRef, MarkerSeverity, [f32; 2])>)> {
    let checker = match s.ui.view {
        View::Board => Checker::Design,
        View::Schematic => Checker::Electrical,
        _ => return None,
    };
    let sets = session.markers.lock().unwrap_or_else(PoisonError::into_inner);
    let own = sets.iter().filter(|((kind, _), _)| *kind == kind_of(checker) as i32);
    let shown = own.flat_map(|((_, set), held)| held.iter().map(move |held| (set, held)));
    let placed = shown.filter_map(|(set, held)| Some((pb::MarkerRef { set: set.clone(), id: held.marker.id.clone() }, held.marker.severity(), screen(s, held.on_view(s, checker)?))));
    Some((checker, placed.collect()))
}

pub fn clicked(s: &mut State, local: [f32; 2]) {
    let Some(session) = SESSION.get() else { return };
    let Some((checker, rings)) = drawn(s, session) else { return };
    let away = |at: &[f32; 2]| (at[0] - local[0]).hypot(at[1] - local[1]);
    let nearest = rings.into_iter().filter(|(_, _, at)| away(at) <= REACH).min_by(|a, b| away(&a.2).total_cmp(&away(&b.2)));
    if let Some((host, _, _)) = nearest {
        post(session, kind_of(checker), Some(host), None);
    } else if let Some(hit) = marker_at(s, local) {
        let mut main = session.main.lock().unwrap_or_else(PoisonError::into_inner);
        let marker = found(s, &mut main.checking, checker).into_iter().find(|(id, _)| *id == hit).map(|(_, marker)| marker);
        post(session, kind_of(checker), None, marker);
    }
}

pub fn rings(s: &State) -> Vec<El> {
    let Some((_, rings)) = SESSION.get().and_then(|session| drawn(s, session)) else { return Vec::new() };
    let circle = |at: [f32; 2], radius: f32| el().pin(Some(at[0] - radius), Some(at[1] - radius), None, None).size(2.0 * radius, 2.0 * radius).radius(radius).a11y_hidden();
    rings
        .into_iter()
        .flat_map(|(_, severity, at)| {
            let color = match severity {
                MarkerSeverity::MsError => srgb([0.93, 0.27, 0.62]),
                MarkerSeverity::MsWarning => srgb([0.98, 0.66, 0.18]),
                MarkerSeverity::MsInfo => srgb([0.25, 0.70, 0.98]),
            };
            [circle(at, RADIUS + RING / 2.0).fill(color.alpha(FILL)).border(RING, color), circle(at, DOT).fill(color)]
        })
        .collect()
}
