use std::path::{Path, PathBuf};

use super::copper;
use super::input::{make_dir, read, write};
use super::joins::Joins;
use super::referee::{self, Report, count};
use super::trial::completion;

const RULES: &str = r#"{"board":{"design_settings":{"rules":{"min_clearance":0.2},"rule_severities":{"clearance":"ignore"}}},"net_settings":{"classes":[{"name":"Default","clearance":0.2,"track_width":0.2,"via_diameter":0.6,"via_drill":0.3}]}}"#;

struct Drawing {
    items: String,
    made: u32,
}

impl Drawing {
    fn new() -> Drawing {
        Drawing { items: String::new(), made: 0 }
    }

    fn id(&mut self) -> String {
        self.made += 1;
        format!("(uuid \"00000000-0000-4000-8000-{:012}\")", self.made)
    }

    fn pad(&mut self, net: &str, x: f64, y: f64) {
        let (part, pad) = (self.id(), self.id());
        self.items += &format!("(footprint \"P\" (layer \"F.Cu\") {part} (at {x} {y}) (attr smd) (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{net}\") {pad}))\n");
    }

    fn track(&mut self, net: &str, from: (f64, f64), to: (f64, f64)) {
        let id = self.id();
        self.items += &format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net \"{net}\") {id})\n", from.0, from.1, to.0, to.1);
    }

    fn save(&self, dir: &Path, name: &str, custom_rules: &str) -> Result<PathBuf, String> {
        make_dir(dir)?;
        let file = dir.join(name).with_extension("kicad_pcb");
        write(&file, &format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A0\")\n(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (25 \"Edge.Cuts\" user))\n(gr_rect (start 5 5) (end 500 500) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"00000000-0000-4000-9000-000000000000\"))\n{})\n", self.items))?;
        write(&file.with_extension("kicad_pro"), &referee::judged_rules(RULES)?)?;
        if !custom_rules.is_empty() {
            write(&file.with_extension("kicad_dru"), custom_rules)?;
        }
        Ok(file)
    }
}

fn expect(holds: bool, found: String) -> Result<(), String> {
    if holds { Ok(()) } else { Err(found) }
}

fn new_errors(before: &Report, after: &Report) -> String {
    format!("{:?}", count(after.new_since(before), "error"))
}

fn a_moved_error_is_new(dir: &Path) -> Result<(), String> {
    let crowded = |y: f64| {
        let mut drawing = Drawing::new();
        for (net, at) in [("A", 10.0), ("B", 15.0), ("C", 20.0), ("D", 25.0)] {
            drawing.pad(net, 10.0, at);
            drawing.pad(net, 20.0, at);
        }
        drawing.track("A", (10.0, y), (20.0, y));
        drawing.track("B", (10.0, y + 0.3), (20.0, y + 0.3));
        drawing
    };
    let mut moved = Drawing::new();
    moved.items = crowded(50.0).items;
    let split = moved.items.find("(segment").ok_or("no track")?;
    moved.items.truncate(split);
    moved.made = 100;
    moved.track("C", (10.0, 60.0), (20.0, 60.0));
    moved.track("D", (10.0, 60.3), (20.0, 60.3));
    let before = referee::fill_and_check(&crowded(50.0).save(dir, "before", "")?)?;
    let after = referee::fill_and_check(&moved.save(dir, "after", "")?)?;
    let (old, new) = (count(&before.violations, "error"), count(&after.violations, "error"));
    expect(old.get("clearance") == Some(&1) && new.get("clearance") == Some(&1), format!("one clearance error each expected, found {old:?} and {new:?}"))?;
    let found = new_errors(&before, &after);
    expect(found == "{\"clearance\": 1}", found)
}

fn a_new_open_is_not_complete(_: &Path) -> Result<(), String> {
    let found = [completion(0, 0), completion(0, 1), completion(4, 1), completion(2, 3)];
    expect(found == [1.0, 0.0, 0.75, -0.5], format!("{found:?}"))
}

fn an_empty_report_is_refused(dir: &Path) -> Result<(), String> {
    let board = dir.join("b.kicad_pcb");
    let half = r#"{"source":"b.kicad_pcb","coordinate_units":"mm","violations":[]}"#;
    let other = r#"{"source":"c.kicad_pcb","coordinate_units":"mm","violations":[],"unconnected_items":[]}"#;
    let accepted: Vec<&str> = ["{}", half, other].into_iter().filter(|text| referee::read_report(text, &board).is_ok()).collect();
    expect(accepted.is_empty(), format!("accepted {accepted:?}"))
}

fn six_hundred_opens_are_counted(dir: &Path) -> Result<(), String> {
    let mut drawing = Drawing::new();
    for at in 0..600_u32 {
        let (x, y) = (10.0 + f64::from(at % 30) * 10.0, 10.0 + f64::from(at / 30) * 10.0);
        drawing.pad(&format!("N{at}"), x, y);
        drawing.pad(&format!("N{at}"), x + 4.0, y);
    }
    let file = drawing.save(dir, "many", "")?;
    let (report, joins) = (referee::fill_and_check(&file)?, Joins::of(&file)?);
    expect(report.open.len() == 600 && joins.open == 600 && !report.open_is_a_floor, format!("KiCad in parts {}, second count {}", report.open.len(), joins.open))
}

fn a_custom_rule_reaches_the_check(dir: &Path) -> Result<(), String> {
    let mut drawing = Drawing::new();
    drawing.pad("A", 10.0, 10.0);
    drawing.pad("A", 20.0, 10.0);
    drawing.track("A", (10.0, 10.0), (20.0, 10.0));
    let file = drawing.save(dir, "ruled", "(version 1)\n(rule \"no A\" (condition \"A.NetName == 'A'\") (constraint disallow track))\n")?;
    let found = count(&referee::fill_and_check(&file)?.violations, "error");
    expect(found.get("items_not_allowed") == Some(&1), format!("{found:?}"))
}

fn regrouped_pads_are_a_broken_join(dir: &Path) -> Result<(), String> {
    let joined = |from: f64| {
        let mut drawing = Drawing::new();
        for x in [10.0, 20.0, 30.0] {
            drawing.pad("A", x, 10.0);
        }
        drawing.track("A", (from, 10.0), (from + 10.0, 10.0));
        drawing
    };
    let (before, after) = (Joins::of(&joined(10.0).save(dir, "first", "")?)?, Joins::of(&joined(20.0).save(dir, "second", "")?)?);
    expect((before.open, after.open, before.broken_in(&after)) == (1, 1, 1), format!("opens {} and {}, broken {}", before.open, after.open, before.broken_in(&after)))
}

fn only_copper_leaves_the_router(dir: &Path) -> Result<(), String> {
    let mut honest = Drawing::new();
    honest.pad("A", 10.0, 10.0);
    honest.pad("A", 20.0, 10.0);
    let input = honest.save(dir, "input", "")?;
    let mut cheat = Drawing::new();
    cheat.pad("A", 10.0, 10.0);
    cheat.track("A", (10.0, 10.0), (11.0, 10.0));
    let result = cheat.save(dir, "result", "")?;
    let judged = dir.join("judged.kicad_pcb");
    write(&judged, &copper::transplanted(&read(&input)?, &read(&result)?)?)?;
    write(&judged.with_extension("kicad_pro"), &referee::judged_rules(RULES)?)?;
    let open = referee::fill_and_check(&judged)?.open.len();
    expect(open == 1, format!("{open} open after the router dropped a pad"))
}

fn cutting_a_track_changes_no_looks(dir: &Path) -> Result<(), String> {
    let drawn = |parts: u32| {
        let mut drawing = Drawing::new();
        drawing.pad("A", 10.0, 10.0);
        drawing.pad("A", 40.0, 20.0);
        for part in 0..parts {
            let at = |part: u32| 10.0 + 20.0 * f64::from(part) / f64::from(parts);
            drawing.track("A", (at(part), 10.0), (at(part + 1), 10.0));
        }
        drawing.track("A", (30.0, 10.0), (40.0, 20.0));
        drawing
    };
    let mut found = Vec::new();
    for (name, parts) in [("whole", 1), ("cut", 10)] {
        let file = drawn(parts).save(dir, name, "")?;
        let engine = kelvin_engine::core::Engine::open(&file).map_err(|e| e.to_string())?;
        let board = engine.design().pcb();
        let net = board.find_net_by_name("A").ok_or("no net A")?;
        found.push(serde_json::to_value(super::looks::of(board, &std::collections::BTreeSet::from([net]))).map_err(|e| e.to_string())?);
    }
    let same = ["corners", "jogs", "acute_joints", "straight_runs"].iter().all(|key| found[0][*key] == found[1][*key]);
    expect(same && found[0]["corners"] == 1 && found[0]["straight_runs"] == 2, format!("{} and {}", found[0], found[1]))
}

fn a_bridge_is_counted_once_per_opening(dir: &Path) -> Result<(), String> {
    let mut drawing = Drawing::new();
    for (net, y) in [("A", 10.0), ("B", 11.0), ("C", 12.0), ("D", 13.0)] {
        drawing.pad(net, 10.0, y);
        drawing.pad(net, 40.0, y);
        drawing.track(net, (10.0, y), (25.0, y));
        drawing.track(net, (25.0, y), (40.0, y));
    }
    for x in [15.0, 25.0, 35.0] {
        let id = drawing.id();
        drawing.items += &format!("(gr_circle (center {x} 11.5) (end {x} 14) (stroke (width 0.1) (type solid)) (fill yes) (layer \"F.Mask\") {id})\n");
    }
    let mut found = Vec::new();
    for at in 0..4 {
        let report = referee::fill_and_check(&drawing.save(dir, &format!("again{at}"), "")?)?;
        found.push(count(&report.violations, "error").get("solder_mask_bridge").copied().unwrap_or(0));
    }
    expect(found == [3; 4], format!("{found:?} bridges at three openings"))
}

fn an_old_error_stays_old_beside_new_copper(dir: &Path) -> Result<(), String> {
    let drawn = |routed: bool| {
        let mut drawing = Drawing::new();
        for (net, y) in [("A", 10.0), ("B", 10.6), ("C", 11.2), ("D", 20.0)] {
            drawing.pad(net, 10.0, y);
            drawing.pad(net, 40.0, y);
        }
        drawing.track("A", (10.0, 10.0), (40.0, 10.9));
        if routed {
            drawing.track("D", (10.0, 20.0), (40.0, 20.0));
        }
        drawing
    };
    let mut reports = Vec::new();
    for (name, routed) in [("before", false), ("after", true)] {
        reports.push(referee::fill_and_check(&drawn(routed).save(dir, name, "")?)?);
    }
    let old = count(&reports[0].violations, "error").values().sum::<usize>();
    let found = new_errors(&reports[0], &reports[1]);
    expect(old > 1 && found == "{}", format!("{old} before, new {found}"))
}

pub(super) fn run() -> Result<bool, String> {
    type Check = (&'static str, fn(&Path) -> Result<(), String>);
    let checks: [Check; 10] = [
        ("an error that moved to other items is new, also when the count stays equal", a_moved_error_is_new),
        ("a board that had nothing open and now has one open is not complete", a_new_open_is_not_complete),
        ("an empty, cut or foreign report is refused", an_empty_report_is_refused),
        ("600 open connections are counted past KiCad's limit of 499", six_hundred_opens_are_counted),
        ("a custom rule of the board reaches KiCad's check", a_custom_rule_reaches_the_check),
        ("joining pad C by cutting pad A off counts as a broken join", regrouped_pads_are_a_broken_join),
        ("a router that drops a pad gains nothing", only_copper_leaves_the_router),
        ("a solder mask bridge counts once for each opening, in every one of four checks", a_bridge_is_counted_once_per_opening),
        ("errors of fixed copper stay old when the router adds copper elsewhere", an_old_error_stays_old_beside_new_copper),
        ("a straight track cut into ten pieces scores like one piece", cutting_a_track_changes_no_looks),
    ];
    let root = std::env::temp_dir().join(format!("arena-check-{}", std::process::id()));
    let mut held = true;
    for (at, (name, check)) in checks.iter().enumerate() {
        let dir = root.join(at.to_string());
        make_dir(&dir)?;
        match check(&dir) {
            Ok(()) => println!("holds: {name}"),
            Err(found) => {
                held = false;
                println!("FAILS: {name}: {found}");
            }
        }
    }
    std::fs::remove_dir_all(&root).map_err(|e| format!("remove {}: {e}", root.display()))?;
    Ok(held)
}
