use std::collections::BTreeSet;

use kelvin_engine::xray::{Path as Route, PieceKind, PinRole, Report};
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, SegmentedControl};

use super::super::State;
use super::super::chrome::{Cut, cut};
use super::super::datasheet::Document;
use super::answers::{amps_of, current_given};
use super::emc;
use super::heat;
use super::numbers::{LIMIT, percent_of, too_little};
use super::paint::ramp_at;
use super::panel::{current, hollow, layer_said, line, message, net_said, notices, plain_button, question, short_net, state_line, unsure_supplies};
use super::picture::{BARELY, Unit, rounded};
use super::solve::{Base, Piece, basis_amps, drop_of, pieces_of, through_a_resistor_on_purpose};
use super::supply::CHOSEN;
use super::widen;
use crate::theme::{Colors, radius, space, step, text as ty};

const LEGEND_STEPS: usize = 32;
const LEGEND_H: f32 = 8.0;
pub(super) const TIE: f64 = 0.9;
const SHARE_W: f32 = 76.0;

fn allowed(route: &Route) -> String {
    match (route.supply_volts, route.limit_amps) {
        (None, _) => "voltage not known".to_string(),
        (_, Some(most)) => current(most),
        (_, None) => "no limit".to_string(),
    }
}

fn lost_percent(base: &Base, route: &Route) -> f64 {
    percent_of(drop_of(&base.report, route), base.volts_of(&route.net))
}

fn piece_amount(base: &Base, route: &Route, piece: &Piece) -> String {
    if base.report.measured && piece.amount < 0.5 { "under 1 mV".to_string() } else if base.report.measured { Unit::Millivolts.say(piece.amount) } else { share_of_loss(route, piece) }
}

pub(super) fn share_of_loss(route: &Route, piece: &Piece) -> String {
    format!("{} % of the loss", rounded(piece.amount / route.ohms * 100.0, 0))
}

fn row_place(s: &State, piece: &Piece) -> String {
    let layer = || piece.layer.as_deref().map_or_else(String::new, |layer| format!(", {}", layer_said(s, layer)));
    match piece.kind {
        PieceKind::Track => {
            let width = rounded(piece.width_mm.unwrap_or_default(), 2);
            if piece.length_mm >= 1.0 { format!("{} mm of {width} mm track{}", rounded(piece.length_mm, 0), layer()) } else { format!("short {width} mm track{}", layer()) }
        }
        PieceKind::Zone => format!("copper fill{}", layer()),
        PieceKind::Vias => "vias between the layers".to_string(),
        _ => piece_place(s, piece),
    }
}

fn row_amount(base: &Base, route: &Route, piece: &Piece) -> String {
    if base.report.measured { piece_amount(base, route, piece) } else { format!("{} %", rounded(piece.amount / route.ohms * 100.0, 0)) }
}

pub(super) fn piece_place(s: &State, piece: &Piece) -> String {
    let layer = || piece.layer.as_deref().map_or_else(String::new, |layer| format!(" on {}", layer_said(s, layer)));
    match piece.kind {
        PieceKind::Part => piece.part.clone().unwrap_or_default(),
        PieceKind::Track => {
            let width = rounded(piece.width_mm.unwrap_or_default(), 2);
            if piece.length_mm >= 1.0 { format!("this {} mm of {width} mm track{}", rounded(piece.length_mm, 0), layer()) } else { format!("a short {width} mm track{}", layer()) }
        }
        PieceKind::Zone => format!("the copper fill{}", layer()),
        PieceKind::Pad => format!("a pad{}", layer()),
        PieceKind::Vias => "the vias between the layers".to_string(),
        PieceKind::Other => "the rest of the copper".to_string(),
    }
}

fn ohms_said(ohms: f64) -> String {
    if ohms >= 1.0 { format!("{} \u{3a9}", rounded(ohms, 1)) } else { format!("{} m\u{3a9}", rounded(ohms * 1e3, 0)) }
}

fn kind_of(base: &Base, part: &str) -> String {
    let ohms = base.setup.links.iter().find(|link| link.part == part).map_or_else(String::new, |link| format!("{} ", ohms_said(link.ohms)));
    match part.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "R" => format!("a {ohms}resistor"),
        "FB" => "a ferrite bead".to_string(),
        "L" => "a coil".to_string(),
        "F" => "a fuse".to_string(),
        "D" => "a diode".to_string(),
        "Q" => "a transistor".to_string(),
        "U" | "IC" => "a chip the power goes through".to_string(),
        _ => "a part the power goes through".to_string(),
    }
}

pub(super) fn filter_of<'a>(route: &Route, piece: &'a Piece) -> Option<&'a str> {
    let part = piece.part.as_deref()?;
    (through_a_resistor_on_purpose(route) && route.through.first().is_some_and(|first| first.part == part)).then_some(part)
}

fn named(s: &State, base: &Base, piece: &Piece) -> String {
    match &piece.part {
        Some(part) => format!("{part}, {}", kind_of(base, part)),
        None => piece_place(s, piece),
    }
}

fn biggest_said(s: &State, base: &Base, index: usize) -> String {
    let Some(route) = base.report.paths.get(index) else { return String::new() };
    let pieces = pieces_of(base, index);
    let Some(piece) = pieces.first() else { return String::new() };
    let amount = |piece: &Piece| piece_amount(base, route, piece);
    let total = Unit::Millivolts.say(drop_of(&base.report, route) * 1e3);
    let of = match base.report.measured {
        true if amount(piece) == total => format!("Nearly all of the {total} lost is in"),
        true => format!("{} of the {total} lost is in", amount(piece)),
        false => format!("{} is in", amount(piece)),
    };
    if filter_of(route, piece).is_some() {
        let check = if base.report.measured && too_little(drop_of(&base.report, route), base.volts_of(&route.net)) { format!(" Check the current you gave for {} before you change it.", route.part) } else { String::new() };
        return format!("{of} {}, probably a filter.{check}", named(s, base, piece));
    }
    let tie = pieces.get(1).filter(|next| next.kind != PieceKind::Other && next.amount >= piece.amount * TIE);
    match tie {
        Some(next) if !base.report.measured => format!("{of} {}, and another {} % in {}.", named(s, base, piece), rounded(next.amount / route.ohms * 100.0, 0), named(s, base, next)),
        Some(next) => format!("{of} {}, and {} in {}.", named(s, base, piece), amount(next), named(s, base, next)),
        None => format!("{of} {}.", named(s, base, piece)),
    }
}

fn unanswered(base: &Base) -> Option<usize> {
    base.order.iter().copied().find(|&at| base.report.paths.get(at).is_some_and(|route| !current_given(&base.setup, route)))
}

struct Verdict {
    said: String,
    ask: Option<usize>,
    reasons: Vec<String>,
}

fn verdict(s: &State, base: &Base, first: usize) -> Option<Verdict> {
    let route = base.report.paths.get(first)?;
    let volts = base.volts_of(&route.net);
    if !base.report.measured {
        let index = unanswered(base).unwrap_or(first);
        let route = base.report.paths.get(index)?;
        let (said, ask) = match (route.supply_volts, route.limit_amps) {
            (Some(_), Some(most)) => (format!("Not known yet: fine if {} draws less than {}", route.part, current(most)), unanswered(base)),
            (Some(_), None) => (format!("Not known yet: how much does {} draw?", route.part), unanswered(base)),
            (None, _) => (format!("Not known yet: what voltage is on {}?", net_said(s, &route.net)), None),
        };
        return Some(Verdict { said, ask, reasons: vec![biggest_said(s, base, index)] });
    }
    let lost = drop_of(&base.report, route);
    let percent = rounded(lost_percent(base, route), 1);
    let drawing = current(amps_of(&base.setup, route));
    let gets = format!("it gets {} V of {} V", rounded(volts - lost, 2), rounded(volts, 2));
    let mut short: Vec<&str> = base.report.paths.iter().filter(|path| too_little(drop_of(&base.report, path), base.volts_of(&path.net))).map(|path| path.part.as_str()).collect();
    short.sort_unstable();
    short.dedup();
    let limit = format!("Most parts accept {} % less.", LIMIT * 100.0);
    let less = format!("{}, drawing {drawing}, gets {} V of {} V, {percent} % less.", route.part, rounded(volts - lost, 2), rounded(volts, 2));
    let (said, rest) = match short.len() {
        0 => (all_within(base.report.paths.len()), format!("{} loses the most, {percent} %, drawing {drawing}: {gets}. {limit}", route.part)),
        1 => (less, limit),
        count => (less, format!("{limit} {count} parts get less than that.")),
    };
    Some(Verdict { said, ask: None, reasons: vec![format!("{rest} {}", biggest_said(s, base, first))] })
}

fn all_within(parts: usize) -> String {
    let limit = LIMIT * 100.0;
    if parts == 1 { format!("With your current, the one part loses less than {limit} %.") } else { format!("With your currents, all {parts} parts lose less than {limit} %.") }
}

fn show_label(base: &Base, first: usize) -> String {
    match pieces_of(base, first).first() {
        Some(Piece { part: Some(part), .. }) => format!("Show {part}"),
        Some(Piece { kind: PieceKind::Track, .. }) => "Show that track".to_string(),
        Some(Piece { kind: PieceKind::Zone, .. }) => "Show that fill".to_string(),
        _ => "Show the path".to_string(),
    }
}

fn show_biggest(s: &mut State, index: usize) {
    let biggest = s.xray.base.as_ref().and_then(|base| pieces_of(base, index).into_iter().next());
    s.xray_pick(index);
    if let Some(piece) = biggest {
        s.xray_show_piece(piece.part, piece.ends);
    }
}

fn datasheet_of(s: &State, part: &str) -> Option<String> {
    let board = s.pcb.as_ref()?.board();
    let footprint = board.footprints.iter().find(|footprint| footprint.reference() == part)?;
    let url = footprint.field_text("Datasheet")?.trim().to_string();
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

fn open_web(s: &mut State, url: String) {
    if !rune::is_headless() && !cfg!(test) {
        s.launch_document(Document::Url(url));
    }
}

fn details(s: &State, k: &Kit, c: &Colors, base: &Base, index: usize, route: &Route, asked_above: bool) -> El {
    let mut body = col().key("xray-details").gap(step::S2).px(space::ROW_PAD).pb(step::S3);
    let pieces = pieces_of(base, index);
    if !pieces.is_empty() {
        let heading = if base.report.measured { "Where it is lost" } else { "Where the loss is" };
        body = body.child(line(heading.to_string(), c));
        let mut list = col().key("xray-pieces").role("listbox").label(heading);
        for (at, piece) in pieces.iter().enumerate() {
            let (amount, place) = (row_amount(base, route, piece), row_place(s, piece));
            let said = format!("{amount}, {place}");
            let (part, ends) = (piece.part.clone(), piece.ends);
            list = list.child(
                row()
                    .key(format!("xray-piece-{at}"))
                    .min_h(space::ROW_H)
                    .py(step::S1)
                    .items_center()
                    .radius(radius::ROW)
                    .hover(c.hover)
                    .press(c.pressed)
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .label(said)
                    .focusable(true)
                    .on_press(move |s: &mut State| s.xray_show_piece(part.clone(), ends))
                    .gap(step::S2)
                    .child(text(amount).font(ty::FIGURE).color(c.ink).w(SHARE_W))
                    .child(text(place).font(ty::LABEL).color(c.ink).wrap().shrink().min_w(0.0))
                    .children((at == 0 && !base.report.measured).then(|| el().grow(1.0)))
                    .children((at == 0 && !base.report.measured).then(|| plain_button(k, "xray-show-worst", &show_label(base, index), move |s| show_biggest(s, index)))),
            );
        }
        body = body.child(list);
    }
    if widen::offered(&base.report.paths, index) && base.report.incomplete.is_none() && !s.xray.stale && s.xray.widening.is_none() && s.xray.widened.is_none() {
        body = body.child(row().child(plain_button(k, "xray-widen", "Make these tracks wider", move |s| s.widen_tracks(index))));
    }
    if let Some(narrow) = &route.narrowest {
        let [x, y] = narrow.at;
        let said = format!("Narrowest track on the way: {} mm on {}.", rounded(narrow.width_mm, 2), layer_said(s, &narrow.layer));
        body = body.child(line(said, c)).child(row().child(plain_button(k, "xray-show-narrow", "Show the narrowest point", move |s| s.xray_show_area([x, y, x, y]))));
    }
    if let Some(note) = s.xray.picture_note() {
        body = body.child(line(note.clone(), c));
    }
    let given = current_given(&base.setup, route);
    if given && !base.report.measured {
        let amps = amps_of(&base.setup, route);
        let percent = rounded(percent_of(route.ohms * amps, base.volts_of(&route.net)), 1);
        body = body.child(line(format!("You gave {}: about {percent} % of its supply is lost on the way to it.", current(amps)), c));
    }
    if !asked_above {
        let asked = if given { format!("Change the current of {} (now {})", route.part, current(amps_of(&base.setup, route))) } else { format!("How much current does {} draw from {}?", route.part, short_net(&route.net)) };
        body = body.child(question(s, k, c, asked, format!("amps-{index}"), format!("amps-source-{index}"), "", "mA", move |s| s.answer_current(index)));
    }
    if given {
        body = body.child(peak_details(s, k, c, base, index, route));
    }
    if let Some(url) = datasheet_of(s, &route.part) {
        body = body.child(row().child(plain_button(k, "xray-datasheet", "Open datasheet", move |s| open_web(s, url.clone()))));
    }
    for through in route.through.iter().filter(|through| through.guessed) {
        let part = through.part.clone();
        let assumed = rounded(base.setup.links.iter().find(|link| link.part == part).map_or(0.0, |link| link.ohms) * 1e3, 1);
        let asked = format!("What is the resistance of {part}? {assumed} m\u{3a9} is assumed.");
        let (key, source) = (format!("ohms-{part}"), format!("ohms-source-{part}"));
        body = body.child(question(s, k, c, asked, key, source, "", "m\u{3a9}", move |s| s.answer_resistance(&part)));
    }
    if let Some(refused) = s.xray.refused.as_ref().filter(|_| !asked_above) {
        body = body.child(text(refused).font(ty::LABEL).color(c.error).wrap().role("alert"));
    }
    body
}

fn peak_drop(base: &Base, route: &Route) -> Option<f64> {
    let peak = base.report.peak.as_ref()?;
    peak.pins.iter().filter(|pin| route.pins.contains(&pin.pin)).filter_map(|pin| pin.drop).map(f64::abs).reduce(f64::max)
}

fn has_peak(base: &Base, route: &Route) -> Option<f64> {
    let loads = base.setup.loads.iter().filter(|load| route.pins.contains(&load.pin));
    loads.clone().any(|load| load.peak_amps.is_some()).then(|| loads.map(|load| load.peak_amps.unwrap_or(load.amps)).sum())
}

fn peak_verdict(base: &Base) -> Option<String> {
    base.report.peak.as_ref().filter(|_| base.report.measured)?;
    let short: BTreeSet<&str> = base.report.paths.iter().filter(|path| peak_drop(base, path).is_some_and(|drop| too_little(drop, base.volts_of(&path.net)))).map(|path| path.part.as_str()).collect();
    let limit = rounded(LIMIT * 100.0, 0);
    Some(match short.iter().next() {
        None => format!("With every peak at once, each part still loses an estimated less than {limit} %."),
        Some(first) if short.len() == 1 => format!("With every peak at once, {first} loses an estimated more than {limit} %."),
        Some(first) => format!("With every peak at once, {first} and {} more lose an estimated {limit} % or more.", short.len() - 1),
    })
}

fn peak_details(s: &State, k: &Kit, c: &Colors, base: &Base, index: usize, route: &Route) -> El {
    let mut body = col().key("xray-peak").gap(step::S2);
    let given = has_peak(base, route);
    if let (Some(amps), Some(drop)) = (given, peak_drop(base, route)) {
        let percent = rounded(percent_of(drop, base.volts_of(&route.net)), 1);
        let said = format!("Estimate: at its {} peak, with every other peak at the same instant, {} loses about {}, {percent} % of its supply. Copper resistance only: capacitors and inductance are not modelled.", current(amps), route.part, Unit::Millivolts.say(drop * 1e3));
        body = body.child(line(said, c));
    }
    let asked = match given {
        Some(amps) => format!("Change the peak current of {} (now {})", route.part, current(amps)),
        None => format!("Does {} draw bursts? Its peak current", route.part),
    };
    body.child(question(s, k, c, asked, format!("peak-{index}"), format!("peak-source-{index}"), "", "mA", move |s| s.answer_peak(index)))
}

fn part_row(s: &State, c: &Colors, base: &Base, index: usize, route: &Route) -> El {
    let picked = s.xray.selected == index;
    let amount = if base.report.measured { format!("{} %", rounded(lost_percent(base, route), 1)) } else { allowed(route) };
    let said = format!("{} on {}, {} {amount}", route.part, short_net(&route.net), column(base.report.measured));
    row()
        .key(format!("xray-part-{index}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(step::S2)
        .items_center()
        .radius(radius::ROW)
        .fill(if picked { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("option")
        .checked(picked)
        .label(said)
        .focusable(true)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.xray_pick(index);
        })
        .child(text(route.part.clone()).font(if picked { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
        .child(cut(text(short_net(&route.net)).font(ty::LABEL).color(c.ink_muted).shrink().min_w(0.0), short_net(&route.net), Cut::Tail))
        .child(el().grow(1.0))
        .child(text(amount).font(ty::FIGURE).color(c.ink))
}

fn column(measured: bool) -> &'static str {
    if measured { "less than its supply" } else { "limit from the copper" }
}

pub(super) fn legend(s: &State, c: &Colors) -> Option<El> {
    let picture = s.xray.shown()?;
    if picture.blank() {
        let under = match picture.unit {
            Unit::Celsius => "everything is close to room temperature".to_string(),
            Unit::Millivolts => format!("every loss is under {} % of its supply", rounded(LIMIT * 100.0 * BARELY, 1)),
        };
        return Some(col().key("xray-legend").child(line(format!("Nothing is coloured on the board: {under}."), c)));
    }
    let ramp = c.appearance.ramp();
    let (caption, low, middle, high) = match picture.unit {
        Unit::Celsius => ("Estimated temperature of the board".to_string(), "25 \u{b0}C", "", "100 \u{b0}C or more"),
        Unit::Millivolts if s.xray.measured() => ("Voltage lost on the way, as a share of the supply".to_string(), "0", "2.5 %", "5 % or more"),
        Unit::Millivolts => {
            let route = s.xray.route()?;
            match route.supply_volts {
                Some(_) => (format!("If {} drew {}: how much of its supply is lost on the way", route.part, current(basis_amps(route))), "0", "2.5 %", "5 % or more"),
                None => (format!("The path to {}. Its voltage is not known, so the colour says nothing about loss.", route.part), "", "", ""),
            }
        }
    };
    let bar = row().h(LEGEND_H).radius(radius::MARK).clip_rounded(radius::MARK).children((0..LEGEND_STEPS).map(|at| el().grow(1.0).h(LEGEND_H).fill(ramp_at(&ramp, at as f64 / (LEGEND_STEPS - 1) as f64))));
    let number = |value: &str| text(value).font(ty::FIGURE).color(c.ink);
    let body = col().key("xray-legend").gap(step::S1).label(format!("{caption}: from {low} to {high}")).child(text(caption).font(ty::LABEL).color(c.ink).wrap());
    Some(if high.is_empty() { body } else { body.child(bar).child(row().child(number(low)).child(el().grow(1.0)).child(number(middle)).child(el().grow(1.0)).child(number(high))) })
}

fn numbers_given(c: &Colors, base: &Base) -> El {
    let mut body = col().key("xray-numbers").gap(step::S1).child(line(current_sources(base), c));
    let said = |what: String, source: &str| if source.is_empty() || source == CHOSEN { what } else { format!("{what} ({source})") };
    for supply in base.setup.supplies.iter().filter(|supply| supply.volts > 0.0) {
        if let Some(pin) = supply.pins.first() {
            body = body.child(line(said(format!("{}: {} V", pin.reference, rounded(supply.volts, 2)), &supply.source), c));
        }
    }
    for route in &base.report.paths {
        let source = base.setup.loads.iter().find(|load| route.pins.contains(&load.pin)).map_or("", |load| load.source.as_str());
        body = body.child(line(said(format!("{} on {}: {}", route.part, short_net(&route.net), current(amps_of(&base.setup, route))), source), c));
    }
    for link in &base.setup.links {
        body = body.child(line(said(format!("{}: {} m\u{3a9}", link.part, rounded(link.ohms * 1e3, 1)), &link.source), c));
    }
    body
}

fn currents_used(base: &Base, report: &Report) -> String {
    let count = report.paths.iter().filter(|route| current_given(&base.setup, route)).count();
    format!("Based on {count} {} you gave.", if count == 1 { "current" } else { "currents" })
}

fn current_sources(base: &Base) -> String {
    let mut sources: Vec<&str> = base.setup.loads.iter().map(|load| load.source.as_str()).filter(|source| !source.is_empty()).collect();
    sources.sort_unstable();
    sources.dedup();
    match sources.as_slice() {
        [] => "No source is noted for the currents.".to_string(),
        [one] => format!("Currents from {one}."),
        [one, rest @ ..] => format!("Currents from {one} and {} more.", rest.len()),
    }
}

fn basis(s: &State, k: &Kit, c: &Colors, base: &Base, report: &Report) -> El {
    if !report.measured {
        let given = report.paths.iter().filter(|route| current_given(&base.setup, route)).count();
        return if given == 0 { col() } else { col().child(state_line(c, hollow(c), &format!("{given} of {} currents given", report.paths.len()))) };
    }
    let label = if s.xray.show_numbers { "Hide the numbers" } else { "Show the numbers" };
    let mut body = col()
        .gap(step::S2)
        .child(line(currents_used(base, report), c))
        .child(row().child(plain_button(k, "xray-numbers-toggle", label, |s| s.xray_toggle_numbers())));
    if s.xray.show_numbers {
        body = body.child(numbers_given(c, base));
    }
    body
}

fn supplies(k: &Kit, c: &Colors, base: &Base) -> El {
    let mut body = col().key("xray-supplies").gap(step::S1).child(text("Power comes from").font(ty::LABEL_STRONG).color(c.ink));
    let mut seen: Vec<(&str, f64)> = Vec::new();
    for supply in base.setup.supplies.iter().filter(|supply| supply.volts > 0.0) {
        let Some(pin) = supply.pins.first() else { continue };
        if seen.contains(&(pin.reference.as_str(), supply.volts)) {
            continue;
        }
        seen.push((&pin.reference, supply.volts));
        let unknown = base.report.pins.iter().any(|found| found.role == PinRole::Supply && &found.pin == pin && base.report.paths.iter().any(|path| path.net == found.net && path.supply_volts.is_none()));
        let how = if supply.guessed.is_some() {
            "assumed"
        } else if supply.source == CHOSEN {
            "given by you"
        } else {
            "from the design"
        };
        let made_from = base.report.paths.iter().find(|path| path.part == pin.reference).and_then(|path| path.supply_volts).filter(|from| (from - supply.volts).abs() > 0.05);
        let said = match made_from {
            _ if unknown => format!("{}, voltage not known", pin.reference),
            Some(from) => format!("{} makes {} V from {} V, {how}", pin.reference, rounded(supply.volts, 2), rounded(from, 2)),
            None => format!("{} at {} V, {how}", pin.reference, rounded(supply.volts, 2)),
        };
        body = body.child(text(said).font(ty::LABEL).color(c.ink).wrap());
    }
    body.child(row().child(plain_button(k, "xray-add-supply", "Power comes in somewhere else", |s| s.ask_supply())))
}

pub(super) fn results(s: &State, k: &Kit, c: &Colors) -> El {
    let Some(base) = s.xray.base.as_ref() else { return col() };
    let report = &base.report;
    if report.paths.is_empty() {
        let found = "X-ray found a supply but nothing that takes current from it, so there is no path to show.".to_string();
        let said = message(k, c, "No part draws current", report.incomplete.as_ref().map_or_else(|| found.clone(), |incomplete| format!("{found} {incomplete}")), None);
        return col().child(said).child(emc::section(s, k, c));
    }
    let mut head = col().gap(step::S3).px(step::S4).py(step::S3).children(notices(s, k, c));
    let heat_shown = report.measured && s.xray.heat;
    let first = base.order.first().copied().unwrap_or(0);
    if heat_shown {
        head = head.child(heat::verdict(k, c, base));
    } else if let Some(Verdict { said, ask, reasons }) = verdict(s, base, first) {
        let mut body = col().key("xray-verdict").gap(step::S1).label(format!("{said} {}", reasons.join(" "))).child(text(said).font(ty::BODY_STRONG).color(c.ink).wrap());
        if let Some(index) = ask {
            let route = &report.paths[index];
            let why = route.limit_amps.map_or_else(String::new, |most| format!("At {} it loses {} % of its supply on the way, more than any other part would. ", current(most), LIMIT * 100.0));
            let asked = format!("{why}How much does {} draw from {}?", route.part, short_net(&route.net));
            body = body.child(question(s, k, c, asked, format!("amps-{index}"), format!("amps-source-{index}"), "", "mA", move |s| s.answer_current(index)));
            if let Some(refused) = &s.xray.refused {
                body = body.child(text(refused).font(ty::LABEL).color(c.error).wrap().role("alert"));
            }
        }
        body = body.children(reasons.into_iter().filter(|reason| !reason.is_empty()).map(|reason| line(reason, c)));
        body = body.children(peak_verdict(base).map(|said| line(said, c)));
        if report.measured {
            body = body.child(row().child(plain_button(k, "xray-show-worst", &show_label(base, first), move |s| show_biggest(s, first))));
        }
        head = head.child(body);
    }
    head = head.children(unsure_supplies(s, k, c)).child(basis(s, k, c, base, report));
    if report.measured {
        head = head.child(
            SegmentedControl::new(&["Voltage", "Heat"], Some(usize::from(s.xray.heat)))
                .fit()
                .label("Picture")
                .on_pick(|s: &mut State, at, _| s.xray_show_heat(at == 1))
                .build(k)
                .key("xray-kind"),
        );
    }
    head = head.children(legend(s, c));
    if heat_shown {
        return col().child(head).child(heat::rows(s, k, c, base)).child(heat::cooling(s, k, c, base)).child(emc::section(s, k, c)).child(supplies(k, c, base).px(step::S4).py(step::S3));
    }
    if s.xray.chip_job.is_some() {
        head = head.child(state_line(c, hollow(c), "Working out this path\u{2026}"));
    }
    let unit = column(report.measured);
    let title = row()
        .h(space::FIELD_H)
        .px(step::S4)
        .items_center()
        .child(text(format!("{} parts, worst first", report.paths.len())).font(ty::LABEL).color(c.ink))
        .child(el().grow(1.0))
        .child(text(unit).font(ty::LABEL).color(c.ink_muted));
    let mut rows = col().key("xray-rows").px(step::S2).role("listbox").label("Parts, worst first");
    let on_purpose = base.order.len() - base.by_design.min(base.order.len());
    for (place, &index) in base.order.iter().enumerate() {
        let route = &report.paths[index];
        if base.by_design > 0 && place == on_purpose {
            rows = rows.child(col().px(space::ROW_PAD).pt(step::S3).pb(step::S1).child(text("Fed through a resistor on purpose").font(ty::LABEL_STRONG).color(c.ink)).child(line("The design puts this resistance there, to filter the supply.".to_string(), c)));
        }
        rows = rows.child(part_row(s, c, base, index, route));
        if index == s.xray.selected {
            let asked_above = !report.measured && unanswered(base) == Some(index) && route.supply_volts.is_some();
            rows = rows.child(details(s, k, c, base, index, route, asked_above));
        }
    }
    let foot = line("Counts the copper from each supply to each part, not the way back through ground.".to_string(), c).px(step::S4).py(step::S3);
    col().child(head).child(title).child(rows).child(emc::section(s, k, c)).child(supplies(k, c, base).px(step::S4).pt(step::S3)).child(foot)
}
