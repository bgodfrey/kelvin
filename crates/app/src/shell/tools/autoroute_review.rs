use crate::shell::feedback::Kind;
use std::collections::{BTreeMap, BTreeSet};

use crate::shell::chrome::{Cut, scrolled};
use crate::shell::net_name::display_net;
use kelvin_engine::core::{Autorouted, Call, RoutedNet};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::router::pns_kicad_iface::BoardChange;
use rune::{Cursor, El, LineCap, Shape, canvas, col, el, row, spacer, text};
use serde_json::{Value, json};

use super::autoroute_card;
use super::autoroute_keep::Marking;
use super::autoroute_panel::{Pairs, connections_word, length_mm, mm_trim, mm_two, routes_word, seconds_text};
use super::super::State;
use super::super::View;
use super::super::checks::panel_kit;
use super::super::chrome::{Weight, button, button_caps_if, disabled_with};
use super::super::ghost_diff::{Mark, Piece, draw, struck, to_screen};
use super::super::keymap::Action;
use super::super::parts::section_heading;
use crate::theme::{motion, radius, space, text as ty};

const ROUTES_SHOWN: f32 = 8.0;

pub(super) struct AutorouteReview {
    pub(super) done: Autorouted,
    pub(super) ticked: BTreeSet<String>,
    pub(super) pairs: Pairs,
    pub(super) hover: Option<String>,
    finish_at: Option<V2>,
    pub(super) area: Option<Box2I>,
    pub(super) drawing: Marking,
}

impl AutorouteReview {
    fn entries(&self) -> &[RoutedNet] {
        self.done.entries()
    }

    fn output(&self) -> &Value {
        self.done.output()
    }
}

pub fn open(s: &State) -> bool {
    s.tools.autoroute.review.is_some()
}

pub(super) fn store(s: &mut State, done: Autorouted, pairs: Pairs) {
    let ticked = done.entries().iter().map(|entry| entry.net_name.clone()).collect();
    s.tools.autoroute.review = Some(AutorouteReview {
        done,
        ticked,
        pairs,
        hover: None,
        finish_at: None,
        area: None,
        drawing: Marking::Idle,
    });
    crate::shell::dock::open_tab(s, crate::shell::dock::BottomTab::Autoroute, crate::shell::dock::Via::Key);
}

fn segment_length(a: V2, mid: Option<V2>, b: V2) -> i64 {
    let span = |from: V2, to: V2| ((f64::from(to.x - from.x)).powi(2) + (f64::from(to.y - from.y)).powi(2)).sqrt();
    let total = mid.map_or_else(|| span(a, b), |mid| span(a, mid) + span(mid, b));
    total.round() as i64
}

fn entry_stats(entry: &RoutedNet) -> (usize, i64) {
    let mut vias = 0;
    let mut length = 0;
    for change in &entry.changes {
        match change {
            BoardChange::Add { item: BoardTrack::Track(track), .. } | BoardChange::Modify(BoardTrack::Track(track)) => length += segment_length(track.start, track.mid, track.end),
            BoardChange::Add { item: BoardTrack::Via(_), .. } | BoardChange::Modify(BoardTrack::Via(_)) => vias += 1,
            _ => {}
        }
    }
    (vias, length)
}

fn ticked_stats(review: &AutorouteReview) -> (usize, i64) {
    review.entries().iter().filter(|entry| review.ticked.contains(&entry.net_name)).fold((0, 0), |(vias, length), entry| {
        let (v, l) = entry_stats(entry);
        (vias + v, length + l)
    })
}

struct RouteRow {
    names: Vec<String>,
    label: String,
}

fn route_rows(review: &AutorouteReview) -> Vec<RouteRow> {
    let mut partner: BTreeMap<String, String> = BTreeMap::new();
    for (a, b) in &review.pairs {
        partner.insert(a.clone(), b.clone());
        partner.insert(b.clone(), a.clone());
    }
    let present: BTreeSet<&str> = review.entries().iter().map(|entry| entry.net_name.as_str()).collect();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut rows = Vec::new();
    for entry in review.entries() {
        if used.contains(&entry.net_name) {
            continue;
        }
        match partner.get(&entry.net_name).filter(|other| present.contains(other.as_str())) {
            Some(other) => {
                used.insert(entry.net_name.clone());
                used.insert(other.clone());
                rows.push(RouteRow { names: vec![entry.net_name.clone(), other.clone()], label: format!("{} / {}", entry.net_name, other) });
            }
            None => {
                used.insert(entry.net_name.clone());
                rows.push(RouteRow { names: vec![entry.net_name.clone()], label: entry.net_name.clone() });
            }
        }
    }
    rows
}

fn row_ticked(review: &AutorouteReview, row: &RouteRow) -> bool {
    row.names.iter().all(|name| review.ticked.contains(name))
}

fn toggle_row(s: &mut State, names: Vec<String>) {
    let Some(review) = s.tools.autoroute.review.as_mut() else { return };
    review.area = None;
    if names.iter().all(|name| review.ticked.contains(name)) {
        for name in &names {
            review.ticked.remove(name);
        }
    } else {
        for name in names {
            review.ticked.insert(name);
        }
    }
}

fn set_hover(s: &mut State, label: Option<String>) {
    if let Some(review) = s.tools.autoroute.review.as_mut()
        && review.hover != label
    {
        review.hover = label;
    }
}

fn route_row_el(s: &State, review: &AutorouteReview, route: &RouteRow) -> El {
    let c = &s.theme.c;
    let ticked = row_ticked(review, route);
    let shoved = review.done.shoved();
    let (connections, length, vias) = route.names.iter().fold((0usize, 0i64, 0usize), |(connections, length, vias), name| {
        let entry = review.entries().iter().find(|entry| &entry.net_name == name).unwrap();
        let (v, l) = entry_stats(entry);
        (connections + entry.connections, length + l, vias + v)
    });
    let names = route.names.clone();
    let label = route.label.clone();
    let el = row().key(format!("autoroute-route-{label}"))
        .min_h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("checkbox")
        .checked(ticked)
        .label(display_net(&route.label))
        .on_press(move |s: &mut State| toggle_row(s, names.clone()))
        .on_hover_change(move |s: &mut State, inside, _tx| set_hover(s, inside.then(|| label.clone())))
        .child(crate::shell::chrome::tick(c, ticked))
        .child(Cut::Middle.text(display_net(&route.label)).font(ty::MONO).color(c.ink).grow(1.0).min_w(0.0))
        .child(text(format!("{} {} \u{b7} {} mm \u{b7} {} {}", connections, connections_word(connections), length_mm(length), vias, if vias == 1 { "via" } else { "vias" })).font(ty::FIGURE).color(c.ink));
    if shoved { disabled_with(el, None) } else { el }
}

fn heading_row(s: &State, words: String, total: Option<usize>) -> El {
    let c = &s.theme.c;
    let title = match total {
        Some(count) => format!("{words} ({count})"),
        None => words,
    };
    row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(section_heading(c, title))
}

fn routes_section(s: &State, review: &AutorouteReview) -> El {
    let c = &s.theme.c;
    let rows = route_rows(review);
    let total = rows.len();
    let names: Vec<String> = review.entries().iter().map(|entry| entry.net_name.clone()).collect();
    let text_button = |key: &str, label: &str, names: Vec<String>, tick: bool| {
        row().key(key.to_string())
            .h(24.0)
            .px(8.0)
            .items_center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .role("button")
            .label(label.to_string())
            .on_press(move |s: &mut State| {
                if let Some(review) = s.tools.autoroute.review.as_mut() {
                    review.area = None;
                    for name in &names {
                        if tick {
                            review.ticked.insert(name.clone());
                        } else {
                            review.ticked.remove(name);
                        }
                    }
                }
            })
            .child(text(label.to_string()).font(ty::LABEL).color(c.ink))
    };
    let list: Vec<El> = rows.iter().map(|row| route_row_el(s, review, row)).collect();
    let head = row().h(space::ROW_H).px(space::ROW_PAD).items_center()
        .child(section_heading(c, format!("Routes ({total})")))
        .child(spacer())
        .children(
            (total > 0 && !review.done.shoved())
                .then(|| button(&s.theme.kit, "autoroute-keep-area", "Keep area…", Weight::Secondary).on_press(super::autoroute_keep::arm)),
        )
        .children((total > 0 && !review.done.shoved()).then(|| text_button("autoroute-all", "All", names.clone(), true)))
        .children((total > 0 && !review.done.shoved()).then(|| text_button("autoroute-none", "None", names, false)));
    col().key("autoroute-routes-section")
        .child(head)
        .child(scrolled(col().key("autoroute-routes").max_h(space::ROW_H * ROUTES_SHOWN)).children(list))
        .children(review.done.shoved().then(|| row().px(space::ROW_PAD).py(4.0).child(text("You allowed existing tracks to move. Keep or discard the whole run.".to_string()).font(ty::LABEL).color(c.ink).wrap())))
}

fn pad_at(s: &State, name: &str) -> Option<V2> {
    let board = s.board()?;
    for footprint in &board.footprints {
        for (index, pad) in footprint.pads.iter().enumerate() {
            let label = if pad.number.is_empty() {
                let nth = footprint.pads[..=index].iter().filter(|pad| pad.number.is_empty()).count();
                format!("{}.#{nth}", footprint.reference())
            } else {
                format!("{}.{}", footprint.reference(), pad.number)
            };
            if label == name {
                return Some(pad.pos);
            }
        }
    }
    None
}

fn finish_after_keep(s: &mut State, at: V2, neck: Option<V2>) {
    if let Some(review) = s.tools.autoroute.review.as_mut() {
        review.finish_at = Some(at);
        autoroute_card::fly_to_point(s, at, neck);
    }
}

fn open_row(s: &State, key: String, net: String, middle: String, reason: String, reason_warn: bool, press: fn(&mut State, usize), index: usize) -> El {
    let c = &s.theme.c;
    row().key(key)
        .min_h(space::ROW_H)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(move |s: &mut State| press(s, index))
        .children((!net.is_empty()).then(|| text(display_net(&net)).font(ty::MONO).color(c.ink)))
        .child(Cut::Middle.text(display_net(&middle)).font(ty::FIGURE).color(c.ink))
        .child(Cut::Tail.text(reason).font(ty::FIGURE).color(if reason_warn { c.warning } else { c.ink }).grow(1.0).min_w(0.0))
}

fn fly_failed(s: &mut State, index: usize) {
    let Some(review) = s.tools.autoroute.review.as_ref() else { return };
    let Some(entry) = review.output()["failed"].as_array().and_then(|failed| failed.get(index)) else { return };
    let Some(failure) = autoroute_card::failure_of(entry) else { return };
    let (at, narrow) = autoroute_card::failure_target(&failure);
    finish_after_keep(s, at, narrow);
}

fn fly_point(s: &mut State, index: usize) {
    let Some(review) = s.tools.autoroute.review.as_ref() else { return };
    let Some(entry) = review.output()["skipped"].as_array().and_then(|skipped| skipped.get(index)) else { return };
    let Some(at) = autoroute_card::point_of(&entry["from"]) else { return };
    finish_after_keep(s, at, None);
}

fn fly_not_tried(s: &mut State, index: usize) {
    let Some(review) = s.tools.autoroute.review.as_ref() else { return };
    let Some(entry) = review.output()["not_tried"].as_array().and_then(|not_tried| not_tried.get(index)) else { return };
    if let Some(at) = pad_at(s, entry["from_name"].as_str().unwrap_or_default()) {
        finish_after_keep(s, at, None);
    }
}

fn not_routed_section(s: &State, review: &AutorouteReview) -> Option<El> {
    let output = review.output();
    let failed = output["failed"].as_array().map_or(0, Vec::len);
    let skipped = output["skipped"].as_array().map_or(0, Vec::len);
    let not_tried = output["not_tried"].as_array().map_or(0, Vec::len);
    if failed + skipped + not_tried == 0 {
        return None;
    }
    let mut rows: Vec<El> = Vec::new();
    if let Some(failures) = output["failed"].as_array() {
        for (index, entry) in failures.iter().enumerate() {
            let Some(failure) = autoroute_card::failure_of(entry) else { continue };
            let middle = format!("{} to {}", failure.from_name, failure.to_name);
            rows.push(open_row(s, format!("autoroute-not-routed-failed-{index}"), failure.net.clone(), middle, autoroute_card::why(&failure), false, fly_failed, index));
            if let (Some(gap), Some(need)) = (entry["gap_um"].as_f64(), entry["need_um"].as_f64()) {
                let blocker = entry["blocker"].as_str().unwrap_or("The channel");
                let gap = mm_two((gap * 1000.).round() as i64);
                let need = mm_two((need * 1000.).round() as i64);
                rows.push(text(format!("{blocker} leaves {gap} mm, needs {need} mm")).px(8.0).font(ty::LABEL).color(s.theme.c.ink).wrap());
            }
            if let Some(fix) = entry["fix"].as_str() {
                rows.push(text(fix.to_string()).px(8.0).font(ty::LABEL).color(s.theme.c.ink).wrap());
                if !review.done.shoved()
                    && let Some(width) = fix
                        .strip_prefix("Allow ")
                        .and_then(|v| v.split_once(" mm track width"))
                        .and_then(|(v, _)| v.parse::<f64>().ok())
                {
                    let net = failure.net;
                    rows.push(
                        button(
                            &s.theme.kit,
                            format!("autoroute-width-{index}"),
                            &format!("Route again with {} mm", mm_trim((width * 1e6).round() as i64)),
                            Weight::Secondary,
                        )
                        .on_press(move |s: &mut State| super::autoroute_keep::reroute(s, Some((net.clone(), width)))),
                    );
                }
            }
        }
    }
    if let Some(entries) = output["skipped"].as_array() {
        for (index, entry) in entries.iter().enumerate() {
            rows.push(open_row(s, format!("autoroute-not-routed-skipped-{index}"), entry["net"].as_str().unwrap_or_default().to_owned(), format!("{} to {}", entry["from_name"].as_str().unwrap_or_default(), entry["to_name"].as_str().unwrap_or_default()), entry["reason"].as_str().unwrap_or("ends in a copper zone").to_owned(), true, fly_point, index));
        }
    }
    if let Some(entries) = output["not_tried"].as_array() {
        for (index, entry) in entries.iter().enumerate() {
            rows.push(open_row(s, format!("autoroute-not-routed-not-tried-{index}"), entry["net"].as_str().unwrap_or_default().to_owned(), format!("{} to {}", entry["from_name"].as_str().unwrap_or_default(), entry["to_name"].as_str().unwrap_or_default()), "not tried".to_string(), false, fly_not_tried, index));
        }
    }
    Some(col().key("autoroute-not-routed-section").child(heading_row(s, "Not routed".to_string(), Some(failed + skipped + not_tried))).children(rows))
}

fn narrowed_section(s: &State, review: &AutorouteReview) -> Option<El> {
    let narrowed = review.output()["narrowed"].as_array()?;
    if narrowed.is_empty() {
        return None;
    }
    let rows: Vec<El> = narrowed
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            row().key(format!("autoroute-narrowed-{index}"))
                .min_h(space::ROW_H)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .child(text(display_net(entry["net"].as_str().unwrap_or_default())).font(ty::MONO).color(s.theme.c.ink))
                .child(Cut::Tail.text(format!("{} to {}: {} mm instead of {} mm", display_net(entry["from"].as_str().unwrap_or_default()), display_net(entry["to"].as_str().unwrap_or_default()), mm_trim(entry["width_nm"].as_i64().unwrap_or(0)), mm_trim(entry["class_width_nm"].as_i64().unwrap_or(0)))).font(ty::FIGURE).color(s.theme.c.ink))
        })
        .collect();
    Some(col().key("autoroute-narrowed-section").child(heading_row(s, "Narrower than the net class".to_string(), Some(narrowed.len()))).children(rows))
}

fn fly_warning(s: &mut State, index: usize) {
    let Some(review) = s.tools.autoroute.review.as_ref() else { return };
    let Some(entry) = review.output()["warnings"].as_array().and_then(|warnings| warnings.get(index)) else { return };
    let Some(at) = autoroute_card::point_of(&entry["at"]) else { return };
    autoroute_card::fly_to_point(s, at, None);
}

fn checks_section(s: &State, review: &AutorouteReview) -> El {
    let c = &s.theme.c;
    let output = review.output();
    let warnings = output["warnings"].as_array().map_or(&[][..], Vec::as_slice);
    let mut rows: Vec<El> = warnings
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let code = entry["code"].as_str().unwrap_or_default();
            let title = DrcCode::from_settings_key(code).map_or_else(|| if code == "zones_filled_before_search" { "Zones filled before routing".into() } else { code.to_string() }, |code| code.title().to_string());
            row().key(format!("autoroute-warning-{index}"))
                .min_h(space::ROW_H)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(radius::ROW)
                .cursor(Cursor::Pointer)
                .hover(c.hover)
                .press(c.pressed)
                .on_press(move |s: &mut State| fly_warning(s, index))
                .child(text(format!("{title} \u{d7}{}", entry["count"].as_u64().unwrap_or(0))).font(ty::FIGURE).color(c.ink).wrap())
        })
        .collect();
    let verified = &output["verified"];
    if !verified["full_check"].as_bool().unwrap_or(false) {
        let codes: Vec<_> = verified["not_checked_in_search"].as_array().into_iter().flatten()
            .filter_map(Value::as_str)
            .map(|key| match DrcCode::from_settings_key(key) {
                Some(code) => code.title(),
                None => key,
            })
            .collect();
        if !codes.is_empty() {
            rows.push(row().px(8.0).py(4.0).child(text(format!("Not checked: {}", codes.join(", "))).font(ty::LABEL).color(c.ink).min_w(0.0).grow(1.0).wrap()));
        }
    } else if warnings.is_empty() {
        rows.push(row().px(8.0).py(4.0).child(text("No new violation in any rule".to_string()).font(ty::LABEL).color(c.ink)));
    }
    col().key("autoroute-checks-section").child(heading_row(s, "Checks".to_string(), None)).children(rows)
}

fn title_block(s: &State, review: &AutorouteReview) -> El {
    let c = &s.theme.c;
    let output = review.output();
    let routed = output["routed"].as_u64().unwrap_or(0);
    let failed = output["failed"].as_array().map_or(0, Vec::len) as u64;
    let skipped = output["skipped"].as_array().map_or(0, Vec::len) as u64;
    let not_tried = output["not_tried"].as_array().map_or(0, Vec::len) as u64;
    let total = routed + failed + skipped + not_tried;
    let sub = match output["stopped"].as_str() {
        Some("stopped") => format!("Stopped by you: {not_tried} not tried"),
        Some("time_limit") => format!("Time limit reached: {not_tried} not tried"),
        _ => {
            let (vias, length) = ticked_stats(review);
            format!("{} {} \u{b7} {} mm of track \u{b7} {} s", vias, if vias == 1 { "via" } else { "vias" }, length_mm(length), seconds_text(output["elapsed_ms"].as_u64().unwrap_or(0)))
        }
    };
    col().key("autoroute-review-title")
        .child(text(format!("Autoroute: {routed} of {total} routed")).font(ty::LABEL_STRONG).color(c.ink).wrap())
        .child(text(sub).font(ty::FIGURE).color(c.ink).wrap())
}

pub(super) fn body(s: &State) -> El {
    let c = &s.theme.c;
    let k = panel_kit(c);
    let review = s.tools.autoroute.review.as_ref().unwrap();
    let rows = route_rows(review);
    let total_rows = rows.len();
    let ticked_rows = rows.iter().filter(|row| row_ticked(review, row)).count();
    let keep_label = if review.area.is_some() {
        "Keep and route the rest".into()
    } else if ticked_rows == 0 {
        "Keep no routes".to_string()
    } else if ticked_rows == total_rows {
        format!("Keep {total_rows} {}", routes_word(total_rows))
    } else {
        format!("Keep {ticked_rows} of {total_rows} routes")
    };
    let caps = if review.area.is_some() { Vec::new() } else { s.keymap.caps(Action::KeepRoutes) };
    let keep_button = button_caps_if(&k, c, "autoroute-keep", &keep_label, caps, Weight::Primary, ticked_rows > 0)
        .on_press(|s: &mut State| keep(s));
    let discard_button = button(&k, "autoroute-discard", "Discard", Weight::Secondary)
        .help("Discard the preview (mod+backspace)")
        .on_press(|s: &mut State| discard(s));
    row().key("autoroute-review")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .h_full()
        .child(scrolled(col().key("autoroute-review-left").grow(1.0).min_w(0.0).min_h(0.0).h_full())
            .child(routes_section(s, review))
            .children(not_routed_section(s, review))
            .children(narrowed_section(s, review)))
        .child(el().w(1.0).h_full().fill(c.rule))
        .child(col().key("autoroute-review-right").w(232.0).shrink().h_full().min_h(0.0)
            .child(scrolled(col().key("autoroute-review-right-body").w_full().grow(1.0).min_w(0.0).min_h(0.0).px(8.0).pt(4.0))
                .child(title_block(s, review))
                .child(checks_section(s, review)))
            .child(col().key("autoroute-review-buttons").px(16.0).pb(8.0).gap(8.0)
                .child(keep_button.w_full())
                .child(discard_button.w_full())))
}

pub(super) fn keep(s: &mut State) {
    if s.tools.autoroute.review.as_ref().is_none_or(|review| review.ticked.is_empty()) {
        return;
    }
    if s.tools.autoroute.review.as_ref().is_some_and(|r| r.area.is_some()) {
        return super::autoroute_keep::reroute(s, None);
    }
    let mut review = s.tools.autoroute.review.take().unwrap();
    let (vias, _) = ticked_stats(&review);
    let rows = route_rows(&review);
    let ticked_rows = rows.iter().filter(|row| row_ticked(&review, row)).count();
    let routed_kept: u64 = review.entries().iter().filter(|entry| review.ticked.contains(&entry.net_name)).map(|entry| entry.connections as u64).sum();
    let ticked: Vec<String> = review.ticked.iter().cloned().collect();
    let all_kept = ticked.len() >= review.entries().len();
    if !s.engine.as_mut().is_some_and(|engine| engine.hand_over_autorouted(review.done)) {
        s.say(Kind::Refusal { near: None }, "Autoroute", "The board changed while it routed, so the routes were not kept. Run it again.");
        return;
    }
    let args = if all_kept { json!({}) } else { json!({ "nets": ticked }) };
    if !super::route::apply_autoroute(s, Call { command: "board.merge_autorouted".into(), args }) {
        if let Some(done) = s.engine.as_mut().and_then(|engine| engine.take_back_autorouted()) {
            review.done = done;
            s.tools.autoroute.review = Some(review);
        }
        return;
    }
    let output = std::mem::take(&mut s.last_output);
    let left_out = output["not_applied"].as_array().map_or(0, Vec::len);
    let mut detail = format!("Kept {ticked_rows} {} \u{b7} {vias} {}", routes_word(ticked_rows), if vias == 1 { "via" } else { "vias" });
    if left_out > 0 {
        detail.push_str(&format!(". {left_out} changes were left out."));
    }
    s.say(Kind::HiddenEdit { undo: true }, "Autoroute", detail);
    let card_rows = autoroute_card::rows_of(&output);
    s.last_output = output;
    autoroute_card::report(s, routed_kept, &card_rows);
    if let Some(at) = review.finish_at
        && s.ui.view == View::Board && s.tools.active.is_none()
    {
        super::route::hand_over(s, [at].into());
    }
}

pub(super) fn discard(s: &mut State) {
    if s.tools.autoroute.review.take().is_none() {
        return;
    }
    s.say(Kind::Info, "Autoroute", "Routes discarded.");
}

fn piece_of(entry: &RoutedNet) -> Piece {
    piece(display_net(&entry.net_name), &entry.changes)
}

pub(super) fn piece(label: String, changes: &[BoardChange]) -> Piece {
    let mut marks: Vec<Mark> = Vec::new();
    for change in changes {
        match change {
            BoardChange::Add { item: BoardTrack::Track(track), .. } | BoardChange::Modify(BoardTrack::Track(track)) => {
                match track.mid {
                    Some(mid) => {
                        marks.push(Mark::Stroke { a: track.start, b: mid, width: track.width });
                        marks.push(Mark::Stroke { a: mid, b: track.end, width: track.width });
                    }
                    None => marks.push(Mark::Stroke { a: track.start, b: track.end, width: track.width }),
                }
            }
            BoardChange::Add { item: BoardTrack::Via(via), .. } | BoardChange::Modify(BoardTrack::Via(via)) => {
                marks.push(Mark::Disc { at: via.pos, radius: via.width(F_CU) / 2 });
            }
            _ => {}
        }
    }
    let mut frame = Box2I::default();
    for mark in &marks {
        match mark {
            Mark::Stroke { a, b, width } => {
                let mut span = Box2I::default();
                span.compute(&[*a, *b]);
                frame.merge(&span.inflated_by(width / 2));
            }
            Mark::Disc { at, radius } => {
                let mut span = Box2I::default();
                span.compute(&[*at, *at]);
                frame.merge(&span.inflated_by(*radius));
            }
            _ => {}
        }
    }
    let anchor = marks.first().map_or(V2::new(0, 0), |mark| match mark {
        Mark::Stroke { a, .. } => *a,
        Mark::Disc { at, .. } => *at,
        _ => V2::new(0, 0),
    });
    Piece {
        label,
        layer: String::new(),
        footprint: false,
        anchor,
        frame,
        marks,
    }
}

pub(super) fn overlay(s: &State) -> Vec<El> {
    if s.ui.view != View::Board {
        return Vec::new();
    }
    if let Some((_, _, piece)) = s.tools.autoroute_run.as_ref().and_then(|run| run.preview.as_ref()) {
        let c = &s.theme.c;
        let shape = draw(s, Shape::new(), piece, c.accent.alpha(0.5), c.accent);
        return vec![
            canvas(shape)
                .key("autoroute-running-preview")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)),
        ];
    }
    let Some(review) = s.tools.autoroute.review.as_ref() else { return Vec::new() };
    let c = &s.theme.c;
    let hover_names: BTreeSet<String> = review.hover.as_ref().map_or_else(BTreeSet::new, |label| {
        route_rows(review).iter().find(|row| &row.label == label).map_or_else(BTreeSet::new, |row| row.names.iter().cloned().collect())
    });
    let mut shape = Shape::new();
    let scale = s.canvases[super::super::BOARD].points_per_nm as f32;
    for entry in review.entries() {
        if !hover_names.contains(&entry.net_name) || !review.ticked.contains(&entry.net_name) {
            continue;
        }
        for change in &entry.changes {
            if let BoardChange::Add { item: BoardTrack::Track(track), .. } = change {
                let width = (track.width as f32 * scale).max(2.0) + 3.0;
                let points = match track.mid {
                    Some(mid) => vec![(track.start, mid), (mid, track.end)],
                    None => vec![(track.start, track.end)],
                };
                for (a, b) in points {
                    shape = shape.line(to_screen(s, a), to_screen(s, b), width, LineCap::Round, c.accent);
                }
            }
        }
    }
    let live = review.drawing.preview();
    if let Some(area) = live.or(review.area) {
        let corners = [
            V2::new(area.left(), area.top()),
            V2::new(area.right(), area.top()),
            V2::new(area.right(), area.bottom()),
            V2::new(area.left(), area.bottom()),
        ];
        for i in 0..4 {
            shape = shape.line(
                to_screen(s, corners[i]),
                to_screen(s, corners[(i + 1) % 4]),
                2.0,
                LineCap::Round,
                if live.is_some() { c.accent } else { c.ink },
            );
        }
    }
    for entry in review.entries() {
        let piece = piece_of(entry);
        if review.ticked.contains(&entry.net_name) {
            shape = draw(s, shape, &piece, c.accent.alpha(0.5), c.accent);
        } else {
            shape = draw(s, shape, &piece, c.ink.alpha(0.06), c.ink_muted.alpha(0.7));
            shape = struck(s, shape, &piece, c.ink_muted.alpha(0.7));
        }
    }
    vec![canvas(shape).key("autoroute-preview").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())]
}
