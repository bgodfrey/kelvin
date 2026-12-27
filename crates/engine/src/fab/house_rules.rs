use std::collections::HashSet;
use std::path::Path;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::Violation;
use crate::pcb::pad::PadAttrib;
use crate::pcb::units::mm_to_iu;

use super::checks::{counted, millimetres, places, Check, Examined, Level, Rules};
use super::house::{Bound, Copper, Limits};

const SPACING: &str = "fab spacing";
const PAD_TRACK: &str = "fab pad to track";
const EDGE: &str = "fab board edge";
const VIA_HOLES: &str = "fab via holes";
const PAD_HOLES: &str = "fab pad holes";
const INNER_DRILL: &str = "fab inner drill";

pub(super) fn rule(name: &str, layer: Option<&str>, constraint: &str, value: i32, condition: Option<&str>) -> String {
    let layer = layer.map(|layer| format!(" (layer {layer})")).unwrap_or_default();
    let condition = condition.map(|condition| format!(" (condition \"{condition}\")")).unwrap_or_default();
    format!("(rule \"{name}\"{layer} (constraint {constraint} (min {}mm)){condition})\n", millimetres(value))
}

pub(crate) fn rules_text(limits: &Limits, copper_layers: i32) -> String {
    let multi = copper_layers > 2;
    let mut text = "(version 1)\n".to_string();
    if multi && limits.inner.space != limits.outer.space {
        text += &rule(&format!("{SPACING} outer"), Some("outer"), "clearance", limits.outer.space, None);
        text += &rule(&format!("{SPACING} inner"), Some("inner"), "clearance", limits.inner.space, None);
    } else {
        text += &rule(SPACING, None, "clearance", limits.outer.space, None);
    }
    if let Some(pad_to_track) = limits.pad_to_track {
        let layer = (multi && limits.inner.space > pad_to_track.advised).then_some("outer");
        text += &rule(PAD_TRACK, layer, "clearance", pad_to_track.advised, Some("A.Type == 'Pad' && B.Type == 'Track'"));
    }
    text += &rule(EDGE, None, "edge_clearance", limits.edge.advised, None);
    text += &rule(VIA_HOLES, None, "hole_to_hole", limits.via_hole_gap.advised, None);
    text += &rule(
        PAD_HOLES,
        None,
        "hole_to_hole",
        limits.pad_hole_gap.advised,
        Some("A.Type == 'Pad' && B.Type == 'Pad' && A.Fabrication_Property != 'Heatsink pad' && B.Fabrication_Property != 'Heatsink pad'"),
    );
    if let Some(gap) = limits.inner_drill_gap {
        text += &rule(INNER_DRILL, Some("inner"), "hole_clearance", gap, None);
    }
    text
}

pub(super) fn without_local_clearances(board: &Board) -> Board {
    let mut plain = board.clone();
    for footprint in &mut plain.footprints {
        footprint.clearance = None;
        for pad in &mut footprint.pads {
            for props in pad.padstack.copper_props.values_mut() {
                props.clearance = None;
            }
        }
    }
    plain
}

pub(super) fn actual(violation: &Violation) -> i32 {
    violation
        .message
        .rsplit_once("actual ")
        .and_then(|(_, rest)| rest.split([' ', ')']).next())
        .and_then(|number| number.parse::<f64>().ok())
        .map_or(0, mm_to_iu)
}

fn gap_check(title: &str, what: &str, found: &[&Violation], limit: Bound) -> Check {
    if found.is_empty() {
        return Check::new(Level::Pass, title, format!("{what} at least {} mm", millimetres(limit.advised)));
    }
    let under: Vec<&Violation> = found.iter().copied().filter(|violation| actual(violation) < limit.least).collect();
    if under.is_empty() {
        let floor = if limit.least > 0 { format!(" (least {} mm)", millimetres(limit.least)) } else { String::new() };
        let smallest = found.iter().map(|violation| actual(violation)).min().unwrap_or(0);
        return Check::new(Level::Warn, title, format!("{} under the advised {} mm{floor}, smallest {} mm, at {}", counted(found.len(), "place"), millimetres(limit.advised), millimetres(smallest), places(found)));
    }
    let smallest = under.iter().map(|violation| actual(violation)).min().unwrap_or(0);
    Check::new(Level::Fail, title, format!("{} under {} mm, smallest {} mm, at {}", counted(under.len(), "place"), millimetres(limit.least), millimetres(smallest), places(&under)))
}

pub(super) fn checks(limits: &Limits, copper: Copper, path: &Path, board: &Board) -> Vec<Check> {
    let rules = rules_text(limits, copper.layers);
    let plain = without_local_clearances(board);
    let npth: HashSet<Kiid> = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.attribute == PadAttrib::Npth).map(|pad| pad.uuid).collect();
    let found = Examined::new(path, plain, None).run(Rules::Text(Some(&rules), ""), true);
    let rule_name = |violation: &Violation| violation.rule.as_ref().map(|rule| rule.name.clone()).unwrap_or_default();
    let select = |wanted: &dyn Fn(&Violation, &str) -> bool| found.iter().filter(|violation| wanted(violation, &rule_name(violation))).collect::<Vec<_>>();

    let close = select(&|violation, rule| matches!(violation.code, DrcCode::Clearance | DrcCode::ShortingItems | DrcCode::TracksCrossing) && rule != PAD_TRACK);
    let spaces = if copper.layers > 2 && limits.inner.space != limits.outer.space {
        format!("{} mm outer, {} mm inner", millimetres(limits.outer.space), millimetres(limits.inner.space))
    } else {
        format!("{} mm", millimetres(limits.outer.space))
    };
    let mut checks = vec![if close.is_empty() {
        Check::new(Level::Pass, "Copper spacing", format!("no copper of different nets closer than {spaces}"))
    } else {
        Check::new(Level::Fail, "Copper spacing", format!("{} closer than {spaces}, at {}", counted(close.len(), "place"), places(&close)))
    }];
    if let Some(limit) = limits.pad_to_track {
        let found = select(&|violation, rule| violation.code == DrcCode::Clearance && rule == PAD_TRACK);
        checks.push(gap_check("Pad to track", "pads and tracks of different nets", &found, limit));
    }
    let edge = select(&|violation, rule| violation.code == DrcCode::EdgeClearance && rule == EDGE);
    checks.push(gap_check("Copper to board edge", "copper to the outline and slots", &edge, limits.edge));
    let vias = select(&|violation, rule| violation.code == DrcCode::DrilledHolesColocated || (violation.code == DrcCode::DrilledHolesTooClose && rule == VIA_HOLES));
    checks.push(gap_check("Via hole spacing", "holes beside a via or a thermal via pad", &vias, limits.via_hole_gap));
    let pads = select(&|violation, rule| violation.code == DrcCode::DrilledHolesTooClose && rule == PAD_HOLES);
    checks.push(gap_check("Pad hole spacing", "holes of two pads", &pads, limits.pad_hole_gap));
    if let Some(gap) = limits.inner_drill_gap {
        let inner = select(&|violation, rule| violation.code == DrcCode::HoleClearance && rule == INNER_DRILL && !violation.items.iter().any(|item| npth.contains(item)));
        checks.push(gap_check("Drill to inner copper", "plated drills to inner copper of other nets", &inner, Bound { least: gap, advised: gap }));
    }
    checks
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{json, Value};

    use super::super::checks::drc_checks;
    use super::super::house::House;
    use super::*;
    use crate::core::{Call, Engine};

    pub(in crate::fab) fn board(name: &str, preset: Option<&str>, items: &[&str]) -> (std::path::PathBuf, Board) {
        let directory = crate::test_ref::scratch(&format!("fab-{name}"));
        let file = directory.join("t.kicad_pcb");
        std::fs::write(&file, crate::pcb::write_board(&Board::default())).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        let mut calls = Vec::new();
        if let Some(preset) = preset {
            calls.push(Call { command: "board_stackup.apply_preset".to_string(), args: json!({ "preset": preset }) });
        }
        let outline = "(gr_rect (start 0 0) (end 40 30) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-000000000000\"))";
        for text in std::iter::once(outline).chain(items.iter().copied()) {
            calls.push(Call { command: "item.add".to_string(), args: Value::from_iter([("document", "t.kicad_pcb"), ("text", text)]) });
        }
        engine.apply_batch(&calls).unwrap();
        let board = engine.design().pcb().clone();
        std::fs::remove_dir_all(&directory).unwrap();
        (file, board)
    }

    fn id(n: u32) -> String {
        format!("eeeeeeee-0000-4000-8000-{n:012}")
    }

    fn track(n: u32, from: (f64, f64), to: (f64, f64), width: f64, layer: &str, net: &str) -> String {
        format!("(segment (start {} {}) (end {} {}) (width {width}) (layer \"{layer}\") (net \"{net}\") (uuid \"{}\"))", from.0, from.1, to.0, to.1, id(n))
    }

    fn via(n: u32, at: (f64, f64), size: f64, drill: f64, net: &str) -> String {
        format!("(via (at {} {}) (size {size}) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (net \"{net}\") (uuid \"{}\"))", at.0, at.1, id(n))
    }

    fn pads(n: u32, kind: &str, pads: &[(&str, f64, f64, &str)]) -> String {
        let listed: String = pads
            .iter()
            .enumerate()
            .map(|(index, (number, x, y, net))| {
                let body = match kind {
                    "smd" => "smd rect (at {x} {y}) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\")",
                    "heatsink" => "thru_hole circle (at {x} {y}) (size 0.6 0.6) (drill 0.3) (property pad_prop_heatsink) (layers \"*.Cu\")",
                    _ => "thru_hole circle (at {x} {y}) (size 1.2 1.2) (drill 0.8) (layers \"*.Cu\" \"*.Mask\")",
                };
                let body = body.replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
                format!("(pad \"{number}\" {body} (net \"{net}\") (uuid \"{}\"))", id(n * 100 + index as u32 + 1))
            })
            .collect();
        format!("(footprint \"T\" (layer \"F.Cu\") (uuid \"{}\") (at 0 0) {listed})", id(n * 100))
    }

    fn level(checks: &[Check], title: &str) -> Level {
        checks.iter().find(|check| check.title == title).unwrap_or_else(|| panic!("no {title} row in {checks:#?}")).level
    }

    fn run(house: House, name: &str, preset: Option<&str>, items: &[String]) -> Vec<Check> {
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        let (path, board) = board(name, preset, &items);
        drc_checks(house, &path, &board)
    }

    #[test]
    fn errors_under_the_projects_own_rules_fail_the_preflight() {
        let found = run(House::Jlcpcb, "errors", None, &[track(1, (5.0, 5.0), (15.0, 5.0), 0.2, "F.Cu", "A"), track(2, (5.0, 5.32), (15.0, 5.32), 0.2, "F.Cu", "B")]);
        assert_eq!(level(&found, "Copper spacing"), Level::Pass, "{found:#?}");
        assert_eq!(level(&found, "Design rules"), Level::Fail, "{found:#?}");
        let (_, board) = board("rules", None, &[]);
        let directory = crate::test_ref::scratch("fab-broken-rules");
        for typo in ["(rule gap (constraint clearance (min 1mm))", "(rule gap (condition \"A.NetNam == 'A'\") (constraint clearance (min 1mm)))"] {
            std::fs::write(directory.join("t.kicad_dru"), format!("(version 1)\n{typo}")).unwrap();
            let found = drc_checks(House::Jlcpcb, &directory.join("t.kicad_pcb"), &board);
            assert_eq!(level(&found, "Design rules"), Level::Fail, "{typo}: {found:#?}");
        }
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn copper_near_the_board_edge_is_held_to_each_houses_figure() {
        let items = [track(1, (0.35, 5.0), (0.35, 15.0), 0.2, "F.Cu", "A")];
        assert_eq!(level(&run(House::Jlcpcb, "edge-jlc", None, &items), "Copper to board edge"), Level::Pass);
        assert_eq!(level(&run(House::Pcbway, "edge-pcbway", None, &items), "Copper to board edge"), Level::Pass);
        assert_eq!(level(&run(House::Oshpark, "edge-osh", None, &items), "Copper to board edge"), Level::Fail);
        let nearer = [track(1, (0.32, 5.0), (0.32, 15.0), 0.2, "F.Cu", "A")];
        assert_eq!(level(&run(House::Pcbway, "edge-pcbway-near", None, &nearer), "Copper to board edge"), Level::Warn);
        let touching = [track(1, (0.25, 5.0), (0.25, 15.0), 0.2, "F.Cu", "A")];
        let found = run(House::Jlcpcb, "edge-jlc-near", None, &touching);
        assert_eq!(level(&found, "Copper to board edge"), Level::Fail);
        assert!(found.iter().any(|check| check.detail.starts_with("1 place under 0.2 mm")), "{found:#?}");
    }

    #[test]
    fn hole_spacing_tells_vias_from_pads() {
        let vias = [via(1, (5.0, 5.0), 0.45, 0.2, "A"), via(2, (5.35, 5.0), 0.45, 0.2, "A")];
        let found = run(House::Jlcpcb, "holes-vias", None, &vias);
        assert_eq!(level(&found, "Via hole spacing"), Level::Fail, "{found:#?}");
        assert_eq!(level(&found, "Pad hole spacing"), Level::Pass, "{found:#?}");
        let through = [pads(1, "through", &[("1", 10.0, 10.0, "A"), ("2", 11.1, 10.0, "A")])];
        let found = run(House::Jlcpcb, "holes-pads", None, &through);
        assert_eq!(level(&found, "Via hole spacing"), Level::Pass, "{found:#?}");
        assert_eq!(level(&found, "Pad hole spacing"), Level::Fail, "{found:#?}");
        let found = run(House::Pcbway, "holes-pads-pcbway", None, &through);
        assert_eq!(level(&found, "Pad hole spacing"), Level::Fail, "{found:#?}");
        let thermal = [pads(1, "heatsink", &[("1", 10.0, 10.0, "A"), ("1", 10.6, 10.0, "A")])];
        let found = run(House::Jlcpcb, "holes-thermal", None, &thermal);
        assert_eq!((level(&found, "Via hole spacing"), level(&found, "Pad hole spacing")), (Level::Pass, Level::Pass), "{found:#?}");
    }

    #[test]
    fn a_pad_beside_a_track_is_held_to_the_pad_to_track_figure() {
        let near = |gap: f64| [pads(1, "smd", &[("1", 10.0, 10.0, "A")]), track(2, (5.0, 10.6 + gap), (15.0, 10.6 + gap), 0.2, "F.Cu", "B")];
        let found = run(House::Jlcpcb, "padtrack-warn", Some("jlcpcb-4-7628"), &near(0.095));
        assert_eq!((level(&found, "Copper spacing"), level(&found, "Pad to track")), (Level::Pass, Level::Warn), "{found:#?}");
        let found = run(House::Jlcpcb, "padtrack-fail", Some("jlcpcb-4-7628"), &near(0.08));
        assert_eq!(level(&found, "Pad to track"), Level::Fail, "{found:#?}");
        let local = [pads(1, "smd", &[("1", 10.0, 10.0, "A")]).replace("(net \"A\")", "(net \"A\") (clearance 0.5)"), track(2, (5.0, 10.9), (15.0, 10.9), 0.2, "F.Cu", "B")];
        let found = run(House::Jlcpcb, "padtrack-local", None, &local);
        assert_eq!((level(&found, "Copper spacing"), level(&found, "Pad to track")), (Level::Pass, Level::Pass), "{found:#?}");
    }

    #[test]
    fn oshpark_keeps_inner_copper_clear_of_plated_drills() {
        let items = [via(1, (10.0, 10.0), 0.5, 0.3, "A"), track(2, (5.0, 10.49), (15.0, 10.49), 0.2, "In1.Cu", "B")];
        let found = run(House::Oshpark, "inner-drill", Some("oshpark-4"), &items);
        assert_eq!((level(&found, "Copper spacing"), level(&found, "Drill to inner copper")), (Level::Pass, Level::Fail), "{found:#?}");
        let outer = [via(1, (10.0, 10.0), 0.5, 0.3, "A"), track(2, (5.0, 10.49), (15.0, 10.49), 0.2, "F.Cu", "B")];
        assert_eq!(level(&run(House::Oshpark, "outer-drill", Some("oshpark-4"), &outer), "Drill to inner copper"), Level::Pass);
    }

}
