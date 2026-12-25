use std::collections::{BTreeSet, HashMap};

use crate::font::strings::unescape_string;
use crate::geom::V2;
use crate::geom::convex_hull::build_convex_hull;
use crate::pcb::board::Board;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::footprint::Footprint;
use crate::pcb::track::BoardTrack;

use super::parts::{Class, Parts};
use super::rails::Rails;
use super::super::geometry::arc_points;
use super::{CRYSTAL_LOOP_MM2, CRYSTAL_REACH_MM, Cause, DDR_SKEW_MM, Evidence, Pass, Raw, SERIAL_SKEW_MM, USB2_SKEW_MM, count, distance_mm, letters, round, track_length_mm};

const COUPLED_SHARE: f64 = 0.5;
const COUPLED_GAP_WIDTHS: f64 = 4.0;
const COUPLED_GAP_MM: f64 = 0.6;
const COUPLED_STEP_MM: f64 = 0.25;
const DRIVER_MIN_PADS: usize = 4;

pub(crate) fn is_crystal(footprint: &Footprint, rails: &Rails) -> bool {
    let library = footprint.fpid.format().to_ascii_lowercase();
    let named = matches!(letters(footprint.reference()).as_str(), "Y" | "X" | "XTAL") || library.contains("crystal");
    named && !library.contains("oscillator") && (2..=4).contains(&footprint.pads.iter().map(|pad| pad.number.as_str()).filter(|n| !n.is_empty()).collect::<BTreeSet<_>>().len()) && !footprint.pads.iter().any(|pad| rails.is_power(pad.net))
}

fn hull_area_mm2(points: &[V2]) -> f64 {
    let mut hull = Vec::new();
    build_convex_hull(&mut hull, points);
    let twice: f64 = hull.iter().zip(hull.iter().cycle().skip(1)).map(|(a, b)| f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)).sum();
    (twice / 2.0).abs() / 1e12
}

pub(super) fn crystals(board: &Board, rails: &Rails, parts: &Parts) -> Pass {
    let mut looked_at = 0;
    let mut found = Vec::new();
    let mut not_judged = 0;
    for (c, crystal) in board.footprints.iter().enumerate().filter(|(_, footprint)| is_crystal(footprint, rails)) {
        let nets: BTreeSet<i32> = crystal.pads.iter().map(|pad| pad.net).filter(|&net| net > 0 && !rails.is_ground(net)).collect();
        let unwired = usize::from(!parts.is(c, Class::Connector));
        if nets.len() != 2 {
            not_judged += unwired;
            continue;
        }
        let mut loop_points: Vec<V2> = crystal.pads.iter().filter(|pad| nets.contains(&pad.net)).map(|pad| pad.pos).collect();
        let mut drivers: Vec<(String, V2, i32)> = Vec::new();
        let mut load_caps = Vec::new();
        for (f, other) in board.footprints.iter().enumerate().filter(|(_, other)| other.uuid != crystal.uuid) {
            let on: Vec<_> = other.pads.iter().filter(|pad| nets.contains(&pad.net)).collect();
            if on.is_empty() {
                continue;
            }
            match parts.class[f] {
                Class::Active | Class::Other if other.pads.len() >= DRIVER_MIN_PADS => {
                    for pad in on {
                        drivers.push((other.reference().to_owned(), pad.pos, pad.net));
                        loop_points.push(pad.pos);
                    }
                }
                Class::Capacitor if other.pads.iter().any(|pad| rails.is_ground(pad.net)) => {
                    load_caps.push(other.reference().to_owned());
                    loop_points.extend(other.pads.iter().map(|pad| pad.pos));
                }
                _ => loop_points.extend(on.iter().map(|pad| pad.pos)),
            }
        }
        if drivers.is_empty() {
            not_judged += unwired;
            continue;
        }
        looked_at += 1;
        let reach = crystal
            .pads
            .iter()
            .filter(|pad| nets.contains(&pad.net))
            .filter_map(|pad| drivers.iter().filter(|driver| driver.2 == pad.net).map(|driver| distance_mm(pad.pos, driver.1)).min_by(f64::total_cmp))
            .fold(0.0, f64::max);
        let area = hull_area_mm2(&loop_points);
        let vias: usize = nets.iter().map(|&net| track_length_mm(board, net).1).sum();
        let driver = drivers[0].0.clone();
        let mut items = vec![crystal.reference().to_owned(), driver.clone()];
        items.extend(load_caps.iter().cloned());
        let net_names: Vec<String> = nets.iter().map(|&code| unescape_string(board.net_name(code))).collect();
        if area > CRYSTAL_LOOP_MM2 || reach > CRYSTAL_REACH_MM {
            let mut detail = format!("loop of {} with {driver} and its load capacitors spans {} mm2 (heuristic {CRYSTAL_LOOP_MM2}); {driver}'s pin is {} mm away (heuristic {CRYSTAL_REACH_MM})", crystal.reference(), round(area, 1), round(reach, 1));
            if vias > 0 {
                detail.push_str(&format!("; the crystal nets pass {}", count(vias, "via")));
            }
            let evidence = if area > CRYSTAL_LOOP_MM2 { Evidence { measured: round(area, 3), limit: CRYSTAL_LOOP_MM2, unit: "mm2" } } else { Evidence { measured: round(reach, 3), limit: CRYSTAL_REACH_MM, unit: "mm" } };
            found.push(Raw::new(Cause::CrystalLoop, crystal.pos, items.clone(), net_names.clone(), items.join(", "), detail, format!("move {driver} and its load capacitors closer to {}", crystal.reference())).sized(area).with_evidence(evidence));
        }
        if load_caps.is_empty() {
            found.push(Raw::new(Cause::NoLoadCapacitor, crystal.pos, items.clone(), net_names, items.join(", "), format!("no load capacitor joins {}'s pins to ground; right only if {driver} has internal load capacitance", crystal.reference()), format!("add load capacitors from {} to ground, unless {driver} has internal load capacitance", crystal.reference())));
        }
    }
    Pass { looked_at, not_judged, found }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interface {
    Usb2,
    Serial,
    Ddr,
    Unknown,
}

const USB_SIDEBAND: [&str; 4] = ["SBU", "_CC", "VBUS", "AUX"];

pub fn interface_of(name: &str) -> Interface {
    let whole = name.to_ascii_uppercase();
    let upper = whole.rsplit('/').next().unwrap_or_default().to_owned();
    let has = |words: &[&str]| words.iter().any(|word| upper.contains(word));
    if has(&["PCIE", "PCI_E", "PERP", "PETP", "SATA", "TMDS", "HDMI", "SSTX", "SSRX", "SS_TX", "SS_RX", "USB3", "USBSS", "MGT", "GTX", "GTH"]) || (has(&["USBC"]) && has(&["_TX", "_RX"])) {
        Interface::Serial
    } else if has(&["DQS", "DDR"]) && has(&["DQS", "CK", "CLK"]) {
        Interface::Ddr
    } else if has(&USB_SIDEBAND) {
        Interface::Unknown
    } else if whole.contains("USB") || (has(&["D+", "D-", "DP", "DM"]) && !has(&["DDR", "DQ", "DP_", "ML_", "LANE"]) && upper.len() <= 12) {
        Interface::Usb2
    } else {
        Interface::Unknown
    }
}

pub(crate) fn limit_of(interface: Interface) -> Option<(f64, &'static str)> {
    match interface {
        Interface::Usb2 => Some((USB2_SKEW_MM, "USB 2.0, TI SPRAAR7J")),
        Interface::Serial => Some((SERIAL_SKEW_MM, "high-speed serial, TI SPRAAR7J")),
        Interface::Ddr => Some((DDR_SKEW_MM, "DDR4 strobe or clock, Intel Agilex 7")),
        Interface::Unknown => None,
    }
}

pub(super) fn pairs(board: &Board, rails: &Rails) -> Pass {
    let codes: HashMap<&str, i32> = board.nets.iter().enumerate().skip(1).map(|(code, name)| (name.as_str(), code as i32)).collect();
    let mut seen = BTreeSet::new();
    let mut looked_at = 0;
    let mut not_judged = 0;
    let mut found = Vec::new();
    for (code, name) in board.nets.iter().enumerate().skip(1) {
        let (polarity, complement, _) = match_dp_suffix(name);
        if polarity != 1 {
            continue;
        }
        let Some(&other) = codes.get(complement.as_str()) else { continue };
        let positive = code as i32;
        if !seen.insert((positive.min(other), positive.max(other))) {
            continue;
        }
        let (p_length, p_vias) = track_length_mm(board, positive);
        let (n_length, n_vias) = track_length_mm(board, other);
        if p_length == 0.0 || n_length == 0.0 || coupled_share(board, positive, other) < COUPLED_SHARE {
            not_judged += usize::from(![positive, other].iter().any(|&net| rails.is_power(net) || rails.is_ground(net)));
            continue;
        }
        looked_at += 1;
        let skew = (p_length - n_length).abs();
        let (p_name, n_name) = (unescape_string(name), unescape_string(&complement));
        let at = middle_of_longest(board, if p_length < n_length { positive } else { other });
        let limit = limit_of(interface_of(&p_name).max_known(interface_of(&n_name)));
        let vias_said = if p_vias != n_vias { format!("; vias {p_vias} and {n_vias}") } else { String::new() };
        match limit {
            Some((limit, source)) if skew > limit => {
                let detail = format!("{p_name} is {} mm, {n_name} {} mm: skew {} mm (limit {limit} mm, {source}){vias_said}", round(p_length, 2), round(n_length, 2), round(skew, 2));
                found.push(Raw::new(Cause::SkewOverLimit, at, Vec::new(), vec![p_name.clone(), n_name.clone()], format!("{p_name}, {n_name}"), detail, format!("lengthen the shorter of {p_name} and {n_name} until the skew is at most {limit} mm")).sized(skew / limit).with_evidence(Evidence { measured: round(skew, 3), limit, unit: "mm" }));
            }
            None if skew > SERIAL_SKEW_MM => {
                let detail = format!("{p_name} is {} mm, {n_name} {} mm: skew {} mm; no published limit is known for this pair{vias_said}", round(p_length, 2), round(n_length, 2), round(skew, 2));
                found.push(Raw::new(Cause::SkewWithoutLimit, at, Vec::new(), vec![p_name.clone(), n_name.clone()], format!("{p_name}, {n_name}"), detail, format!("lengthen the shorter of {p_name} and {n_name} to reduce the skew")).sized(skew).with_evidence(Evidence { measured: round(skew, 3), limit: SERIAL_SKEW_MM, unit: "mm" }));
            }
            _ => {}
        }
    }
    Pass { looked_at, not_judged, found }
}

fn segments(board: &Board, net: i32) -> Vec<(V2, V2, i32)> {
    let mut out = Vec::new();
    for track in &board.tracks {
        let BoardTrack::Track(track) = track else { continue };
        if track.net != net {
            continue;
        }
        let points = match track.mid {
            Some(mid) => arc_points(track.start, mid, track.end),
            None => vec![track.start, track.end],
        };
        out.extend(points.array_windows().map(|&[a, b]| (a, b, track.width)));
    }
    out
}

fn point_segment_mm(p: V2, a: V2, b: V2) -> f64 {
    let (px, py, ax, ay, bx, by) = (f64::from(p.x), f64::from(p.y), f64::from(a.x), f64::from(a.y), f64::from(b.x), f64::from(b.y));
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / length).clamp(0.0, 1.0) };
    (ax + t * dx - px).hypot(ay + t * dy - py) / 1e6
}

fn coupled_share(board: &Board, positive: i32, negative: i32) -> f64 {
    let (mine, theirs) = (segments(board, positive), segments(board, negative));
    let (mut near, mut all) = (0usize, 0usize);
    for &(a, b, width) in &mine {
        let reach = (COUPLED_GAP_WIDTHS * f64::from(width) / 1e6).max(COUPLED_GAP_MM);
        let steps = (distance_mm(a, b) / COUPLED_STEP_MM).ceil().max(1.0) as i32;
        for k in 0..=steps {
            let t = f64::from(k) / f64::from(steps);
            let p = V2::new(a.x + (f64::from(b.x - a.x) * t) as i32, a.y + (f64::from(b.y - a.y) * t) as i32);
            all += 1;
            if theirs.iter().any(|&(c, d, _)| point_segment_mm(p, c, d) <= reach) {
                near += 1;
            }
        }
    }
    if all == 0 { 0.0 } else { near as f64 / all as f64 }
}

fn middle_of_longest(board: &Board, net: i32) -> V2 {
    board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if track.net == net => Some(track),
            _ => None,
        })
        .max_by_key(|track| (i64::from(track.end.x - track.start.x)).pow(2) + (i64::from(track.end.y - track.start.y)).pow(2))
        .map_or(V2::ZERO, |track| track.mid.unwrap_or(V2::new(track.start.x / 2 + track.end.x / 2, track.start.y / 2 + track.end.y / 2)))
}

impl Interface {
    fn max_known(self, other: Interface) -> Interface {
        if self == Interface::Unknown { other } else { self }
    }
}
