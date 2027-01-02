use std::fmt::Write;

use super::noise::{ramp_s, rungs};
use super::{Board, Crosstalk, Drive, Noise};

fn word(name: &str) -> String {
    let kept: String = name.trim_start_matches('/').chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if kept.is_empty() { "net".into() } else { kept }
}

fn name(found: &Crosstalk, board: &Board) -> String {
    format!("XTALK_{}_{}", word(board.net_name(found.aggressor)), word(board.net_name(found.victim)))
}

pub(super) fn subcircuit(found: &Crosstalk, board: &Board, drive: &Drive) -> String {
    let [aggressor, victim] = [found.aggressor, found.victim].map(|id| board.net_name(id).replace(['\r', '\n'], " "));
    let totals = found.totals();
    let mut out = format!(
        "* {aggressor} beside {victim}: {:.2} mm in {} sections, for edges of {} ns and slower\n* A1 A2: the two ends of {aggressor}. B1 B2: the ends of {victim} at the same places. REF: the plane.\n.subckt {} A1 A2 B1 B2 REF\n",
        totals.length_mm,
        found.sections.len(),
        drive.rise_ns,
        name(found, board),
    );
    let count: usize = rungs(&found.sections, drive).map(|rung| rung.count).sum();
    let node = |line: &str, at: usize| match at {
        0 => format!("{line}1"),
        at if at == count => format!("{line}2"),
        at => format!("{}n{at}", line.to_lowercase()),
    };
    let mut at = 0;
    for rung in rungs(&found.sections, drive) {
        let line = rung.line;
        let coupling = line.mutual_henry_per_m / (line.henry_per_m[0] * line.henry_per_m[1]).sqrt();
        for _ in 0..rung.count {
            for (trace, (wire, inner)) in [("A", "a"), ("B", "b")].into_iter().enumerate() {
                let (from, to) = (node(wire, at), node(wire, at + 1));
                let _ = writeln!(out, "R{wire}{at} {from} {inner}m{at} {:.6e}", line.ohm_per_m[trace] * rung.metres);
                let _ = writeln!(out, "L{wire}{at} {inner}m{at} {to} {:.6e}", line.henry_per_m[trace] * rung.metres);
                let half = line.farad_per_m[trace] * rung.metres / 2.0;
                let _ = writeln!(out, "C{wire}{at}L {from} REF {half:.6e}");
                let _ = writeln!(out, "C{wire}{at}R {to} REF {half:.6e}");
            }
            let _ = writeln!(out, "K{at} LA{at} LB{at} {coupling:.6}");
            let half = line.mutual_farad_per_m * rung.metres / 2.0;
            let _ = writeln!(out, "CM{at}L {} {} {half:.6e}", node("A", at), node("B", at));
            let _ = writeln!(out, "CM{at}R {} {} {half:.6e}", node("A", at + 1), node("B", at + 1));
            at += 1;
        }
    }
    out.push_str(".ends\n");
    out
}

pub(super) fn deck(found: &Crosstalk, board: &Board, drive: &Drive, noise: &Noise) -> String {
    let ramp = ramp_s(drive);
    let (driven, loaded) = if noise.same_way { ("b1", "b2") } else { ("b2", "b1") };
    let end = (noise.at_ns * 1e-9 * 2.0).max(4.0 * ramp);
    format!(
        "Noise of {} on {}\n{}X1 a1 a2 b1 b2 0 {}\nV1 in 0 PWL(0 0 {ramp:.4e} {})\nRA in a1 {}\nRAL a2 0 {}\nCAL a2 0 {}p\nRB {driven} 0 {}\nRBL {loaded} 0 {}\nCBL {loaded} 0 {}p\n.tran {:.4e} {end:.4e}\n.end\n",
        board.net_name(found.aggressor).replace(['\r', '\n'], " "),
        board.net_name(found.victim).replace(['\r', '\n'], " "),
        subcircuit(found, board, drive),
        name(found, board),
        drive.volts,
        drive.driver_ohm,
        drive.load_ohm,
        drive.load_pf,
        drive.victim_ohm,
        drive.load_ohm,
        drive.load_pf,
        ramp / 40.0,
    )
}
