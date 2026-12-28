use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::time::Instant;

use serde::Serialize;

use crate::pcb::board::Board;

use super::XrayError;
use super::emc::{Emc, return_paths};
use super::guess::is_ground;
use super::network::{DcResult, Narrow, Network, Piece, PieceKind, PinResult, PinRole, Probe, Shapes, ViaResult};
use super::setup::{Question, PinRef, Setup, is_connector};
use super::session::Xray;
use super::thermal::{HotSpot, ThermalOptions, ThermalResult};

const GUESS_ERROR: f64 = 0.5;
const SHOWN: usize = 5;
const NEAR_IU: f64 = 3e6;
const HEAT_LOW: f64 = 0.1;
const HEAT_ROUGH: f64 = 0.3;

#[derive(Debug, Clone, Serialize)]
pub struct Guess {
    pub what: String,
    pub reason: String,
    pub moves_mv: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Through {
    pub part: String,
    pub ohms: f64,
    pub guessed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Path {
    pub part: String,
    pub net: String,
    pub pins: Vec<PinRef>,
    pub ohms: f64,
    pub amps: f64,
    pub supply_volts: Option<f64>,
    pub limit_amps: Option<f64>,
    pub copper_ohms: f64,
    pub copper_limit_amps: Option<f64>,
    pub pieces: Vec<Piece>,
    pub through: Vec<Through>,
    pub narrowest: Option<Narrow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Densest {
    pub net: String,
    pub layer: String,
    pub at: [i32; 2],
    pub amps_per_mm2: f64,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Seconds {
    pub mesh: f64,
    pub join: f64,
    pub solve: f64,
    pub heat: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Peak {
    pub total_amps: f64,
    pub worst: Option<PinResult>,
    pub pins: Vec<PinResult>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
    pub nothing: Option<String>,
    pub limit_percent: f64,
    pub questions: Vec<Question>,
    pub measured: bool,
    pub paths: Vec<Path>,
    pub missing: Vec<String>,
    pub total_amps: f64,
    pub worst: Option<PinResult>,
    pub hottest: Option<HotSpot>,
    pub hottest_high_c: Option<f64>,
    pub hot_part: Option<String>,
    pub heat_watts: Option<f64>,
    pub part_watts: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heat_basis: Option<String>,
    pub heat_overstated: Vec<String>,
    pub heat_left_out: Vec<String>,
    pub densest: Option<Densest>,
    pub busiest_via: Option<ViaResult>,
    pub guesses: Vec<Guess>,
    pub pins: Vec<PinResult>,
    pub vias: Vec<ViaResult>,
    pub notes: Vec<String>,
    pub airflow_m_per_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak: Option<Peak>,
    pub emc: Emc,
    pub triangles: usize,
    pub unknowns: usize,
    pub seconds: Seconds,
    #[serde(skip)]
    pub dc: DcResult,
    #[serde(skip)]
    pub thermal: Option<ThermalResult>,
}

fn worst_of(dc: &DcResult) -> Option<&PinResult> {
    dc.pins
        .iter()
        .filter(|pin| pin.role == PinRole::Load && pin.amps != 0.0)
        .filter_map(|pin| Some((pin, pin.drop?.abs())))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(pin, _)| pin)
}

fn densest_of(dc: &DcResult) -> Option<Densest> {
    let mut best: Option<Densest> = None;
    for field in &dc.layers {
        for (corners, &density) in field.triangles.iter().zip(&field.amps_per_mm2) {
            if best.as_ref().is_some_and(|best| density <= best.amps_per_mm2) {
                continue;
            }
            let [[ax, ay], [bx, by], [cx, cy]] = corners.map(|index| field.points[index as usize].map(f64::from));
            let twice_area = ((bx - ax) * (cy - ay) - (by - ay) * (cx - ax)).abs() * 1e-12;
            if twice_area < 0.005 {
                continue;
            }
            let at = [ax + bx + cx, ay + by + cy].map(|sum| (sum / 3.0) as i32);
            best = Some(Densest { net: field.net.clone(), layer: field.layer.clone(), at, amps_per_mm2: density });
        }
    }
    best
}

pub(super) struct Chip {
    pub(super) part: String,
    pub(super) net: String,
    pub(super) pins: Vec<PinRef>,
    pub(super) terminals: Vec<usize>,
}

pub(super) fn chips(network: &Network, setup: &Setup) -> Vec<Chip> {
    let mut found: Vec<Chip> = Vec::new();
    for load in setup.loads.iter().filter(|load| load.amps > 0.0) {
        let Some(terminal) = network.terminal_of(&load.pin) else { continue };
        let (part, net) = (&load.pin.reference, network.net_of(terminal));
        match found.iter_mut().find(|chip| &chip.part == part && chip.net == net) {
            Some(chip) => {
                chip.pins.push(load.pin.clone());
                chip.terminals.push(terminal);
            }
            None => found.push(Chip { part: part.clone(), net: net.to_string(), pins: vec![load.pin.clone()], terminals: vec![terminal] }),
        }
    }
    found
}

pub(super) fn one_amp_into(chip: &Chip) -> Vec<(usize, f64)> {
    chip.terminals.iter().map(|&terminal| (terminal, 1.0 / chip.terminals.len() as f64)).collect()
}

fn link_amps(solved: &[(String, f64)], part: &str) -> f64 {
    solved.iter().find(|(name, _)| name == part).map_or(0.0, |(_, amps)| *amps)
}

pub(super) fn path_of(chip: &Chip, probe: &Probe, setup: &Setup) -> Option<Path> {
    let ohms = chip.terminals.iter().filter_map(|&terminal| probe.drop[terminal]).reduce(f64::max)?;
    let amps: f64 = setup.loads.iter().filter(|load| chip.pins.contains(&load.pin) && load.amps > 0.0).map(|load| load.amps).sum();
    let mut pieces = probe.pieces.clone();
    for piece in &mut pieces {
        piece.millivolts = piece.ohms * amps * 1e3;
    }
    let parts: f64 = pieces.iter().filter(|piece| piece.kind == PieceKind::Part).map(|piece| piece.ohms).sum();
    let copper_ohms = (ohms - parts).max(0.0);
    let allowed = probe.supply_volts.map(|volts| volts * setup.limit_percent.0 / 100.0);
    let within = |ohms: f64| allowed.filter(|_| ohms > 0.0).map(|volts| volts / ohms);
    let mut through: Vec<Through> = setup
        .links
        .iter()
        .map(|link| Through { part: link.part.clone(), ohms: link_amps(&probe.link_amps, &link.part) * link.ohms, guessed: link.guessed.is_some() })
        .filter(|through| through.ohms >= 0.001)
        .collect();
    through.sort_by(|a, b| b.ohms.total_cmp(&a.ohms).then_with(|| a.part.cmp(&b.part)));
    Some(Path {
        part: chip.part.clone(),
        net: chip.net.clone(),
        pins: chip.pins.clone(),
        ohms,
        amps,
        supply_volts: probe.supply_volts,
        limit_amps: within(ohms),
        copper_ohms,
        copper_limit_amps: within(copper_ohms),
        pieces,
        through,
        narrowest: probe.narrowest.clone(),
    })
}

fn rank_guesses(network: &Network, setup: &Setup, dc: &DcResult, worst_probe: &Probe) -> Vec<Guess> {
    let mut guesses = Vec::new();
    for load in &setup.loads {
        let Some(reason) = &load.guessed else { continue };
        if load.amps <= 0.0 {
            continue;
        }
        let ohms = network.terminal_of(&load.pin).and_then(|terminal| worst_probe.drop[terminal]);
        let moves = ohms.map_or(0.0, |ohms| (ohms * load.amps * GUESS_ERROR).abs() * 1e3);
        guesses.push(Guess { what: format!("{} draws {:.4} A", load.pin, load.amps), reason: reason.clone(), moves_mv: moves });
    }
    for link in &setup.links {
        let Some(reason) = &link.guessed else { continue };
        let amps = dc.link_watts.iter().find(|(part, _)| part == &link.part).map_or(0.0, |(_, watts)| (watts / link.ohms).sqrt());
        let shared = link_amps(&worst_probe.link_amps, &link.part).min(1.0);
        let moves = shared * amps * link.ohms * GUESS_ERROR * 1e3;
        guesses.push(Guess { what: format!("{} is {} ohm", link.part, link.ohms), reason: reason.clone(), moves_mv: moves });
    }
    guesses.sort_by(|a, b| b.moves_mv.total_cmp(&a.moves_mv).then_with(|| a.what.cmp(&b.what)));
    guesses
}

fn missing(setup: &Setup, paths: &[Path]) -> Vec<String> {
    let behind = |part: &str| paths.iter().filter(|path| path.through.iter().any(|through| through.part == part)).count();
    let mut series: Vec<(usize, &str)> = setup.links.iter().filter(|link| link.guessed.is_some()).map(|link| (behind(&link.part), link.part.as_str())).collect();
    series.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let mut questions: Vec<String> = setup.questions.iter().map(|question| question.text.clone()).collect();
    questions.extend(series.into_iter().map(|(_, part)| format!("What is the DC resistance of {part}? Not in the design.")));
    for path in paths {
        let guessed = setup.loads.iter().any(|load| load.guessed.is_some() && path.pins.contains(&load.pin));
        let question = format!("How much current does {} draw from {}? Not in the design.", path.part, path.net);
        if guessed && !questions.contains(&question) {
            questions.push(question);
        }
    }
    questions
}

fn current(amps: f64) -> String {
    if amps < 1.0 { format!("{:.0} mA", amps * 1e3) } else { format!("{amps:.1} A") }
}

fn place(piece: &Piece) -> String {
    let layer = piece.layer.as_deref().unwrap_or("copper");
    match piece.kind {
        PieceKind::Track => format!("{:.1} mm of {:.2} mm track on {layer}", piece.length_mm, piece.width_mm.unwrap_or(0.0)),
        PieceKind::Zone => format!("the filled zone on {layer}"),
        PieceKind::Pad => format!("pads on {layer}"),
        PieceKind::Vias if piece.vias == 1 => "a via or plated hole".to_string(),
        PieceKind::Vias => format!("{} vias side by side", piece.vias),
        PieceKind::Part => piece.part.clone().unwrap_or_default(),
        PieceKind::Other => "small stretches".to_string(),
    }
}

fn named(parts: &[&str]) -> String {
    let shown = parts.iter().take(SHOWN).copied().collect::<Vec<_>>().join(", ");
    match parts.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

struct HeatBasis {
    said: String,
    overstated: Vec<String>,
    left_out: Vec<String>,
}

fn heat_basis(board: &Board, setup: &Setup, heated: &[String]) -> HeatBasis {
    let drawing: BTreeSet<&str> =
        setup.loads.iter().filter(|load| load.amps > 0.0 && !is_connector(&load.pin.reference)).map(|load| load.pin.reference.as_str()).collect();
    let passes_on = |part: &str| {
        let pads = board.footprints.iter().filter(|footprint| footprint.reference() == part).flat_map(|footprint| &footprint.pads);
        let mut live = pads.filter(|pad| board.nets.get(pad.net as usize).is_some_and(|net| !net.is_empty() && !is_ground(net)));
        live.any(|pad| !["power_in", "input", "no_connect"].iter().any(|kind| pad.pin_type.starts_with(kind)))
    };
    let included: Vec<&str> = heated.iter().map(String::as_str).collect();
    let overstated: Vec<&str> = included.iter().copied().filter(|part| !setup.parts.iter().any(|thermal| thermal.part == *part && thermal.watts.is_some()) && passes_on(part)).collect();
    let left_out: Vec<&str> = drawing.iter().copied().filter(|part| !included.contains(part)).collect();
    let stated: Vec<&str> = setup.parts.iter().filter(|thermal| thermal.watts.is_some()).map(|thermal| thermal.part.as_str()).collect();
    let estimated: Vec<&str> = included.iter().copied().filter(|part| !stated.contains(part)).collect();
    let mut out = if estimated.is_empty() {
        if stated.is_empty() { "Chip heat is not included: the temperature is from copper and series parts only.".to_string() } else { String::new() }
    } else {
        format!("Chip heat included, estimated as all the power each takes in: {}.", named(&estimated))
    };
    if !stated.is_empty() {
        let _ = write!(out, "{}Part heat as you stated it: {}.", if out.is_empty() { "" } else { " " }, named(&stated));
    }
    if !overstated.is_empty() {
        let _ = write!(out, " May be overstated, because power can leave through their other pins: {}.", named(&overstated));
    }
    if !left_out.is_empty() {
        let _ = write!(out, " Left out, because their current is not stated or cannot be worked out: {}.", named(&left_out));
    }
    if !overstated.is_empty() || !left_out.is_empty() {
        out.push_str(" The hottest spot is an estimate, not a measurement.");
    }
    let owned = |parts: Vec<&str>| parts.into_iter().map(str::to_string).collect();
    HeatBasis { said: out, overstated: owned(overstated), left_out: owned(left_out) }
}

fn distance(a: [i32; 2], b: [i32; 2]) -> f64 {
    (f64::from(a[0]) - f64::from(b[0])).hypot(f64::from(a[1]) - f64::from(b[1]))
}

pub(super) fn report_on(xray: &Xray, heat: Option<&ThermalOptions>, shapes: &mut Shapes) -> Result<Report, XrayError> {
    let (network, factored) = (&xray.network, &xray.factored);
    let setup = &network.setup;
    let celsius = setup.copper.temperature_c;
    let started = Instant::now();
    let dc = network.result(factored, &|_, _| celsius)?;
    let found = chips(network, setup);
    let injections: Vec<Vec<(usize, f64)>> = found.iter().map(one_amp_into).collect();
    let probes = network.probe(factored, &|_, _| celsius, &injections);
    let solve = xray.factor_seconds + started.elapsed().as_secs_f64();
    let paths = ranked(found.iter().zip(&probes).filter_map(|(chip, probe)| path_of(chip, probe, setup)).collect());

    let started = Instant::now();
    let (thermal, dc) = match heat {
        Some(options) => {
            let mut thermal = xray.heat_from(options, xray.solved_at(options.ambient_c).then_some(dc), shapes)?;
            let dc = std::mem::take(&mut thermal.dc);
            (Some(thermal), dc)
        }
        None => (None, dc),
    };
    let heat_seconds = started.elapsed().as_secs_f64();

    let peak = network.at_peaks(factored, &|_, _| celsius)?.map(|(total_amps, at_peak)| Peak { total_amps, worst: worst_of(&at_peak).cloned(), pins: at_peak.pins });
    let worst = worst_of(&dc).cloned();
    let guesses = worst
        .as_ref()
        .and_then(|worst| found.iter().position(|chip| chip.pins.contains(&worst.pin) && chip.net == worst.net))
        .map_or_else(Vec::new, |chip| rank_guesses(network, setup, &dc, &probes[chip]));
    let hot_part = thermal.as_ref().and_then(|thermal| {
        let series = network.link_places().into_iter().zip(&dc.link_watts).map(|((part, places), (_, watts))| (part, *watts, places));
        let chips = heat.map_or_else(Vec::new, |options| network.heat_sources(xray.board(), &dc, options.part_heat));
        series
            .chain(chips)
            .filter(|(_, _, places)| places.iter().any(|place| distance([place.at.x, place.at.y], thermal.peak.at) <= NEAR_IU))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(part, _, _)| part)
    });
    let basis = thermal.as_ref().map(|thermal| heat_basis(xray.board(), setup, &thermal.heated_parts));
    let (heat_basis, heat_overstated, heat_left_out) = basis.map_or_else(Default::default, |basis| (Some(basis.said), basis.overstated, basis.left_out));
    let measured = setup.loads.iter().all(|load| load.guessed.is_none()) && setup.links.iter().all(|link| link.guessed.is_none());
    Ok(Report {
        incomplete: xray.incomplete(),
        nothing: None,
        limit_percent: setup.limit_percent.0,
        questions: Vec::new(),
        measured,
        missing: missing(setup, &paths),
        paths,
        total_amps: setup.loads.iter().map(|load| load.amps.max(0.0)).sum(),
        worst,
        heat_watts: thermal.as_ref().map(|thermal| thermal.heat_watts),
        part_watts: thermal.as_ref().map_or(0.0, |thermal| thermal.part_watts),
        hottest: thermal.as_ref().map(|thermal| thermal.peak.clone()),
        hottest_high_c: heat.zip(thermal.as_ref()).map(|(options, thermal)| {
            let rough = thermal.airflow_m_per_s > 0.0 || !thermal.heatsinks.is_empty();
            thermal.peak.celsius + (thermal.peak.celsius - options.ambient_c) * if rough { HEAT_ROUGH } else { HEAT_LOW }
        }),
        airflow_m_per_s: setup.cooling.airflow_m_per_s,
        peak,
        emc: return_paths(xray.board()),
        hot_part,
        heat_basis,
        heat_overstated,
        heat_left_out,
        densest: densest_of(&dc),
        busiest_via: dc.vias.iter().max_by(|a, b| a.amps.total_cmp(&b.amps)).cloned(),
        guesses,
        pins: dc.pins.clone(),
        vias: dc.vias.clone(),
        notes: dc.notes.clone(),
        triangles: dc.triangles,
        unknowns: dc.unknowns,
        seconds: Seconds { mesh: network.mesh_seconds, join: network.join_seconds, solve, heat: heat_seconds },
        dc,
        thermal,
    })
}

pub(super) fn ranked(mut paths: Vec<Path>) -> Vec<Path> {
    let rank = |path: &Path| path.copper_limit_amps.unwrap_or(f64::INFINITY);
    paths.sort_by(|a, b| rank(a).total_cmp(&rank(b)).then_with(|| b.copper_ohms.total_cmp(&a.copper_ohms)).then_with(|| a.part.cmp(&b.part)).then_with(|| a.net.cmp(&b.net)));
    paths
}

fn millimetres(at: [i32; 2]) -> String {
    format!("{:.1}, {:.1} mm", f64::from(at[0]) * 1e-6, f64::from(at[1]) * 1e-6)
}

fn lost(ohms: f64) -> String {
    let millivolts = ohms * 100.0;
    if millivolts >= 1000.0 { format!("{:.1} V", millivolts / 1000.0) } else { format!("{millivolts:.1} mV") }
}

impl Report {
    pub fn text(&self) -> String {
        let mut out = String::new();
        if let Some(incomplete) = &self.incomplete {
            let _ = writeln!(out, "{incomplete}\n");
        }
        if let Some(why) = &self.nothing {
            let _ = writeln!(out, "{why}");
            for question in self.missing.iter().take(SHOWN) {
                let _ = writeln!(out, "  {question}");
            }
            if self.missing.len() > SHOWN {
                let _ = writeln!(out, "  And {} more with --json.", self.missing.len() - SHOWN);
            }
            if !self.questions.is_empty() {
                out.push_str("Answer with --power PART=VOLTS, or --power PART.PAD=VOLTS for one pad.\n");
            }
        } else if self.measured {
            self.measurements(&mut out);
        } else {
            self.copper_alone(&mut out);
            let _ = writeln!(out, "\nExample only, with assumed currents ({:.2} A drawn in all). Do not rely on these numbers.", self.total_amps);
            self.measurements(&mut out);
        }
        for note in &self.notes {
            let _ = writeln!(out, "Note: {note}");
        }
        self.emc.say(&mut out);
        out
    }

    fn copper_alone(&self, out: &mut String) {
        out.push_str("The path from each supply to each chip. This needs no guessed current. The chip that may draw the least comes first:\n");
        for path in self.paths.iter().take(SHOWN) {
            let _ = writeln!(out, "  {} on {} loses {} for every 100 mA it draws.", path.part, path.net, lost(path.ohms));
            match (path.copper_limit_amps, path.supply_volts) {
                (Some(amps), Some(volts)) => {
                    let allowed = volts * self.limit_percent / 100.0 * 1e3;
                    let _ = writeln!(out, "    The copper allows {} before it loses {}% of {volts} V ({allowed:.0} mV).", current(amps), self.limit_percent);
                }
                (_, None) => out.push_str("    Its voltage is not known, so there is no current limit to give.\n"),
                _ => {}
            }
            if let Some(piece) = path.pieces.first() {
                let _ = writeln!(out, "    Most is lost in {}: {} per 100 mA ({:.0}%).", place(piece), lost(piece.ohms), piece.share * 100.0);
            }
            if let Some(part) = path.through.first() {
                let source = if part.guessed { ", assumed because the design does not state it" } else { "" };
                let with = path.limit_amps.map_or_else(String::new, |amps| format!(", and with it the chip may draw {}", current(amps)));
                let _ = writeln!(out, "    {} takes {}{source}{with}.", part.part, lost(part.ohms));
            }
            if let Some(narrow) = &path.narrowest {
                let _ = writeln!(out, "    Narrowest track on the way: {:.2} mm on {} at {}.", narrow.width_mm, narrow.layer, millimetres(narrow.at));
            }
        }
        if self.paths.len() > SHOWN {
            let _ = writeln!(out, "  ({} more with --json.)", self.paths.len() - SHOWN);
        }
        if !self.missing.is_empty() {
            out.push_str("\nMissing from the design, the most important first:\n");
            for question in self.missing.iter().take(SHOWN) {
                let _ = writeln!(out, "  {question}");
            }
            if self.missing.len() > SHOWN {
                let _ = writeln!(out, "  And {} more.", self.missing.len() - SHOWN);
            }
            out.push_str("`kelvin pcb xray BOARD --save-setup FILE` writes them all as blanks to fill in; pass the file back with --setup.\n");
        }
    }

    fn measurements(&self, out: &mut String) {
        match &self.worst {
            Some(pin) => {
                let drop = pin.drop.unwrap_or(0.0).abs() * 1e3;
                let volts = pin.volts.unwrap_or(f64::NAN);
                let _ = writeln!(out, "Worst voltage drop: {drop:.1} mV at pin {} on {} ({volts:.3} V, drawing {:.3} A).", pin.pin, pin.net, pin.amps);
                let series = self.paths.iter().find(|path| path.pins.contains(&pin.pin)).and_then(|path| path.through.first());
                match series {
                    Some(part) => {
                        let _ = writeln!(out, "  Why: the current to it goes through {}, the largest single resistance on the way.", part.part);
                    }
                    None => out.push_str("  Why: it is lost in the copper and vias between the supply and this pin.\n"),
                }
            }
            None => out.push_str("No part draws current, so there is no voltage drop to report.\n"),
        }
        if let Some(peak) = &self.peak {
            match &peak.worst {
                Some(pin) => {
                    let _ = writeln!(out, "At peak currents, all at the same instant ({:.2} A in all), an estimated {:.1} mV is lost at pin {} on {}. Copper resistance only: capacitors and inductance are not modelled, so a fast edge can dip more or less than this.", peak.total_amps, pin.drop.unwrap_or(0.0).abs() * 1e3, pin.pin, pin.net);
                }
                None => out.push_str("At peak currents: no load is joined to a supply.\n"),
            }
        }
        if let Some(spot) = &self.hottest {
            let high = self.hottest_high_c.unwrap_or(spot.celsius);
            let air = if self.airflow_m_per_s > 0.0 { format!("{} m/s of air along the board", self.airflow_m_per_s) } else { "still air".to_string() };
            let _ = writeln!(out, "Hottest spot, estimated: {:.1} to {high:.1} °C on {} at {} ({}, {air}, 25 °C room).", spot.celsius, spot.layer, millimetres(spot.at), if self.part_watts > 0.0 { "copper, series parts and the parts whose power is known" } else { "copper and series parts only" });
            out.push_str("  This is the temperature of the board copper, not of a chip's junction. A steady estimate: peaks are not heated.\n");
            let milliwatts = self.heat_watts.unwrap_or(0.0) * 1e3;
            match (&self.hot_part, &self.densest) {
                (Some(part), _) => {
                    let _ = writeln!(out, "  Why: {part} next to it turns current into heat; the board makes about {milliwatts:.0} mW of heat in all.");
                }
                (None, Some(dense)) if distance(dense.at, spot.at) <= NEAR_IU => {
                    let _ = writeln!(out, "  Why: the most crowded copper is right there; the board makes about {milliwatts:.0} mW of heat in all.");
                }
                _ => {
                    let _ = writeln!(out, "  Why: no single part or trace explains it; the roughly {milliwatts:.0} mW of heat spreads over the board.");
                }
            }
        }
        if let Some(basis) = &self.heat_basis {
            let _ = writeln!(out, "{basis}");
        }
        if let Some(spot) = &self.densest {
            let _ = writeln!(out, "Most crowded copper: {:.0} A per mm² on {} ({}) at {}.", spot.amps_per_mm2, spot.net, spot.layer, millimetres(spot.at));
        }
        if let Some(via) = &self.busiest_via {
            let _ = writeln!(out, "Busiest via: {:.3} A on {} at {}.", via.amps, via.net, millimetres(via.at));
        }
    }
}
