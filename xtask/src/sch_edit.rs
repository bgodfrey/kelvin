use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::{env, fs};

use kelvin_engine::core::{Call, DocId, Engine, sch_item};
use kelvin_engine::jobs::SchNetlistFormat;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::{self, GENERATOR_VERSION, SEXPR_SCHEMATIC_FILE_VERSION};
use kelvin_engine::sch::eeschema_helpers::{load_schematic, loaded_from};
use kelvin_engine::sch::netlist::export_loaded;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sexpr;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fs_util::{copy_writable, kicad_ref, oracle_dir};
use crate::core::{Rng, random_calls, unique_ids};
use crate::oracle_run::run_logged;
use crate::netlist::{first_difference, normalize};
use crate::sch::upgrade_written;

const BUILD_SCRIPT: &str = include_str!("../data/sch-build.json");
const KICAD_TIMEOUT: Duration = Duration::from_secs(600);

fn stock_data() -> PathBuf {
    crate::kicad_cli::install().join("share/kicad")
}

fn library_table(kind: &str, libraries: &[String], uri: impl Fn(&str) -> String) -> String {
    let mut table = format!("({kind}_lib_table\n\t(version 7)\n");
    for library in libraries {
        table.push_str(&format!("\t(lib (name \"{library}\") (type \"KiCad\") (uri \"{}\") (options \"\") (descr \"\"))\n", uri(library)));
    }
    table.push_str(")\n");
    table
}

fn write_empty_project(dir: &Path, name: &str, symbols: &[String], footprints: &[String]) -> Result<(), String> {
    let template = stock_data().join("template/kicad.kicad_pro");
    let project = fs::read_to_string(&template).map_err(|error| format!("{}: {error}", template.display()))?;
    let project = project.replace("\"kicad.kicad_pro\"", &format!("\"{name}.kicad_pro\""));
    fs::write(dir.join(format!("{name}.kicad_pro")), project).map_err(|error| error.to_string())?;
    let root = format!(
        "(kicad_sch\n\t(version {SEXPR_SCHEMATIC_FILE_VERSION})\n\t(generator \"eeschema\")\n\t(generator_version \"{GENERATOR_VERSION}\")\n\
         \t(uuid \"{}\")\n\t(paper \"A4\")\n\t(lib_symbols)\n\t(sheet_instances\n\t\t(path \"/\"\n\t\t\t(page \"1\")\n\t\t)\n\t)\n\
         \t(embedded_fonts no)\n)\n",
        Kiid::random()
    );
    fs::write(dir.join(format!("{name}.kicad_sch")), root).map_err(|error| error.to_string())?;
    let stock = stock_data().to_string_lossy().replace('\\', "/");
    let symbol_table = library_table("sym", symbols, |library| format!("{stock}/symbols/{library}.kicad_sym"));
    fs::write(dir.join("sym-lib-table"), symbol_table).map_err(|error| error.to_string())?;
    let footprint_table = library_table("fp", footprints, |library| format!("{stock}/footprints/{library}.pretty"));
    fs::write(dir.join("fp-lib-table"), footprint_table).map_err(|error| error.to_string())
}

pub(crate) fn upgrade_view(text: &str) -> String {
    text.lines().filter(|line| *line != "\t(embedded_fonts no)").map(|line| format!("{line}\n")).collect()
}

fn run_kicad(dir: &Path, args: &[&str], log: &str) -> Result<String, String> {
    let mut command = crate::kicad_cli::command();
    command.args(args).current_dir(dir).env("TMP", env::var("TMP").unwrap_or_default());
    run_logged(&mut command, &dir.join(log), KICAD_TIMEOUT).map_err(|reason| format!("kicad-cli {} {reason}", args.join(" ")))
}

fn netlist_nets(text: &str) -> Result<Vec<(String, BTreeSet<String>)>, String> {
    let root = sexpr::parse(text).map_err(|error| format!("the netlist does not parse: {error:?}"))?;
    let nets = root.child("nets").ok_or("the netlist has no (nets)")?;
    let mut out = Vec::new();
    for net in nets.children().filter(|list| list.name() == "net") {
        let name = net.child("name").and_then(|list| list.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let mut pins = BTreeSet::new();
        for node in net.children().filter(|list| list.name() == "node") {
            let field = |key: &str| node.child(key).and_then(|list| list.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
            let reference = field("ref");
            if !reference.starts_with('#') {
                pins.insert(format!("{reference}:{}", field("pin")));
            }
        }
        out.push((name, pins));
    }
    Ok(out)
}

fn missing_nets(nets: &[(String, BTreeSet<String>)], expected: &Value) -> Vec<String> {
    let mut missing = Vec::new();
    for want in expected.as_array().into_iter().flatten() {
        let pins: BTreeSet<String> = want["pins"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let name = want["name"].as_str();
        let found = nets.iter().find(|(_, net_pins)| *net_pins == pins);
        match (found, name) {
            (Some((found_name, _)), Some(name)) if found_name != name => {
                missing.push(format!("the net of {pins:?} is named {found_name:?}, not {name:?}"))
            }
            (Some(_), _) => {}
            (None, _) => missing.push(format!("no net holds exactly {pins:?}")),
        }
    }
    missing
}

fn erc_violations(report: &str) -> Result<Vec<String>, String> {
    let json: Value = serde_json::from_str(report).map_err(|error| format!("the ERC report does not parse: {error}"))?;
    let mut out = Vec::new();
    for sheet in json["sheets"].as_array().into_iter().flatten() {
        for violation in sheet["violations"].as_array().into_iter().flatten() {
            out.push(format!(
                "{} {}: {} ({})",
                sheet["path"].as_str().unwrap_or_default(),
                violation["severity"].as_str().unwrap_or_default(),
                violation["description"].as_str().unwrap_or_default(),
                violation["type"].as_str().unwrap_or_default()
            ));
        }
    }
    Ok(out)
}

pub fn build() -> ExitCode {
    match run_build() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("sch-build: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_build() -> Result<bool, String> {
    let script: Value = serde_json::from_str(BUILD_SCRIPT).map_err(|error| format!("sch-build.json: {error}"))?;
    let names = |key: &str| -> Vec<String> { script[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect() };
    let calls = Vec::<Call>::deserialize(&script["calls"]).map_err(|error| format!("sch-build.json calls: {error}"))?;
    let dir = oracle_dir("sch-edit").join("build");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    write_empty_project(&dir, "build", &names("symbol_libraries"), &names("footprint_libraries"))?;

    let mut engine = Engine::open(&dir.join("build.kicad_pro")).map_err(|error| error.to_string())?;
    let applied = engine.apply_batch(&calls).map_err(|error| error.to_string())?;
    let written = engine.save().map_err(|error| error.to_string())?;
    println!(
        "batch: {} calls, {} items added, {} files written",
        calls.len(),
        applied.diff.added.len(),
        written.len()
    );

    let root = dir.join("build.kicad_sch");
    let root_arg = root.to_string_lossy().into_owned();
    let mut passed = true;

    let annotation = engine.query("annotation.check", &Value::Object(Default::default())).map_err(|error| error.to_string())?;
    let annotation_errors = annotation.as_array().map_or(0, Vec::len);
    println!("annotation: the port reports {annotation_errors} errors");
    if annotation_errors > 0 {
        passed = false;
        println!("  {annotation}");
    }

    let port = sch::netlist::export_file(&root, SchNetlistFormat::KicadSexpr, &[])?;
    fs::write(dir.join("build.kelvin.net"), &port).map_err(|error| error.to_string())?;
    run_kicad(&dir, &["sch", "export", "netlist", "--format", "kicadsexpr", "--output", "build.kicad.net", &root_arg], "netlist.log")?;
    let kicad = fs::read_to_string(dir.join("build.kicad.net")).map_err(|error| error.to_string())?.replace("\r\n", "\n");
    match first_difference(&normalize(&port, &dir), &normalize(&kicad, &dir)) {
        None => println!("netlist: equal"),
        Some(difference) => {
            passed = false;
            println!("netlist: different, {difference}");
        }
    }
    let missing = missing_nets(&netlist_nets(&kicad)?, &script["nets"]);
    println!("intended nets: {} of {} present", script["nets"].as_array().map_or(0, Vec::len) - missing.len(), script["nets"].as_array().map_or(0, Vec::len));
    for message in &missing {
        passed = false;
        println!("  {message}");
    }

    run_kicad(&dir, &["sch", "erc", "--format", "json", "--output", "build.erc.json", &root_arg], "erc.log")?;
    let report = fs::read_to_string(dir.join("build.erc.json")).map_err(|error| error.to_string())?;
    let violations = erc_violations(&report)?;
    println!("erc: kicad-cli reports {} violations; the port has no ERC on this branch", violations.len());
    for violation in &violations {
        passed = false;
        println!("  {violation}");
    }

    let upgrade = dir.join("upgrade");
    fs::create_dir_all(&upgrade).map_err(|error| error.to_string())?;
    let mut saved = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|error| error.to_string())?.flatten() {
        let path = entry.path();
        if path.is_file() && !path.extension().is_some_and(|extension| extension == "net" || extension == "json") {
            fs::copy(&path, upgrade.join(entry.file_name())).map_err(|error| error.to_string())?;
            if path.extension().is_some_and(|extension| extension == "kicad_sch") {
                saved.push(entry.file_name());
            }
        }
    }
    for file in &saved {
        let target = upgrade.join(file).to_string_lossy().into_owned();
        run_kicad(&upgrade, &["sch", "upgrade", "--force", &target], "upgrade.log")?;
        let ours = upgrade_view(&fs::read_to_string(dir.join(file)).map_err(|error| error.to_string())?);
        let theirs = fs::read_to_string(upgrade.join(file)).map_err(|error| error.to_string())?.replace("\r\n", "\n");
        match first_difference(&ours, &theirs) {
            None => println!("upgrade {}: equal", file.to_string_lossy()),
            Some(difference) => {
                passed = false;
                println!("upgrade {}: different, {difference}", file.to_string_lossy());
            }
        }
    }
    println!("sch-build: {}", if passed { "passed" } else { "failed" });
    Ok(passed)
}

pub fn fuzz_calls(engine: &Engine, doc: DocId, ids: &[Kiid], below: &mut dyn FnMut(usize) -> usize) -> Option<Vec<Call>> {
    const GRID_NM: i64 = 1_270_000;
    let design = engine.design();
    let document = design.name(doc);
    let screen = design.screen(doc);
    let anchors: Vec<[i64; 2]> = screen
        .items
        .iter()
        .filter_map(sch_item::position)
        .map(|at| [i64::from(at.x) * 100 / GRID_NM * GRID_NM, i64::from(at.y) * 100 / GRID_NM * GRID_NM])
        .collect();
    if anchors.is_empty() {
        return None;
    }
    let point = |below: &mut dyn FnMut(usize) -> usize| {
        let [x, y] = anchors[below(anchors.len())];
        let step = |below: &mut dyn FnMut(usize) -> usize| (below(7) as i64 - 3) * GRID_NM;
        json!([x + step(below), y + step(below)])
    };
    let some: Vec<String> = (0..1 + below(3)).map(|_| ids[below(ids.len())].to_string()).collect();
    let call = |command: &str, args: Value| Call { command: command.to_string(), args };
    let symbols: Vec<String> =
        screen.items.iter().filter(|item| matches!(item, SchItem::Symbol(_))).map(|item| item.uuid().to_string()).collect();
    let calls = match below(24) {
        23 => {
            let delta = [1, -1, 2][below(3)];
            let part = ["primary", "secondary"][below(2)];
            vec![call("text.increment", json!({ "ids": some, "delta": delta, "part": part }))]
        }
        22 => {
            let at = if below(2) == 0 { point(below) } else { Value::Null };
            let copied = engine.query("clipboard.copy", &json!({ "ids": some })).ok().and_then(|copy| copy["text"].as_str().map(str::to_owned));
            match (below(3), copied) {
                (0, Some(text)) => {
                    let mode = [Value::Null, json!("unique"), json!("keep"), json!("remove")][below(4)].clone();
                    vec![call("clipboard.paste", json!({ "document": document, "text": text, "mode": mode, "auto_annotate": below(2) == 0, "at": at }))]
                }
                (1, _) => vec![call("clipboard.paste", json!({ "document": document, "text": "FUZZ text", "at": at }))],
                _ => vec![call("item.duplicate", json!({ "ids": some, "auto_annotate": below(2) == 0, "at": at }))],
            }
        }
        21 => {
            let dx = (below(5) as i64 - 2) * GRID_NM;
            let dy = (below(5) as i64 - 2) * GRID_NM;
            let lines: Vec<String> =
                screen.items.iter().filter(|item| matches!(item, SchItem::Line(_))).map(|item| item.uuid().to_string()).collect();
            let buses: Vec<String> = screen
                .items
                .iter()
                .filter(|item| matches!(item, SchItem::Line(line) if line.layer == LineLayer::Bus))
                .map(|item| item.uuid().to_string())
                .collect();
            match below(5) {
                3 => {
                    let off_grid = [0, 254_000, 635_000, -381_000];
                    let mover = ["item.move", "item.drag"][below(2)];
                    vec![
                        call(mover, json!({ "ids": some, "dx": off_grid[below(4)], "dy": off_grid[below(4)] })),
                        call("item.align_to_grid", json!({ "ids": some })),
                    ]
                }
                0 if !lines.is_empty() => {
                    let command = ["wire.break", "wire.slice"][below(2)];
                    let id = &lines[below(lines.len())];
                    let at = if below(2) == 0 { point(below) } else { Value::Null };
                    vec![call(command, json!({ "ids": [id], "at": at, "dx": dx, "dy": dy }))]
                }
                1 if !buses.is_empty() => {
                    let bus = &buses[below(buses.len())];
                    let member = ["D0", "A1", "FUZZ"][below(3)];
                    let points: Vec<Value> = (0..1 + below(2)).map(|_| point(below)).collect();
                    vec![call("bus.unfold", json!({ "bus": bus, "member": member, "at": point(below), "points": points }))]
                }
                _ => vec![call("item.drag", json!({ "ids": some, "dx": dx, "dy": dy }))],
            }
        }
        20 => {
            let find = ["FUZZ", "R", "1", "GND", "?*"][below(5)];
            let replacement = ["FZ", "Q", "9"][below(3)];
            let mode = ["plain", "whole_word", "wildcard"][below(3)];
            let document = if below(2) == 0 { json!(document) } else { Value::Null };
            vec![call(
                "schematic.replace_all",
                json!({ "find": find, "replace": replacement, "mode": mode, "match_case": below(2) == 0,
                        "search_all_fields": below(2) == 0, "replace_references": below(2) == 0, "document": document }),
            )]
        }
        19 if below(3) == 0 => {
            let name = ["MPN", "FUZZ", "value", "${QUANTITY}", "${FOO}"][below(5)];
            let other = ["MPN", "Fuzz", "${DNP}", ""][below(4)];
            vec![match below(4) {
                0 => call("symbol.add_field", json!({ "name": name })),
                1 => call("symbol.rename_field", json!({ "from": name, "to": other })),
                2 => call("symbol.remove_field", json!({ "name": name })),
                _ => {
                    let reference = ["R*", "U?", "C1"][below(3)];
                    call("symbol.update", json!({ "reference": reference, "reset_positions": below(2) == 0, "remove_extra": below(2) == 0 }))
                }
            }]
        }
        19 => {
            let table = engine.query("symbol.fields", &json!({})).ok()?;
            let rows = table["rows"].as_array().filter(|rows| !rows.is_empty())?;
            let reference = rows[below(rows.len())]["reference"].clone();
            let field = ["Value", "Footprint", "Datasheet", "MPN", "${DNP}", "${EXCLUDE_FROM_BOM}"][below(6)];
            let value = ["FUZZ", "", "1", "0"][below(4)];
            vec![call("symbol.set_fields", json!({ "edits": [{ "reference": reference, "field": field, "value": value }] }))]
        }
        18 if below(2) == 0 => {
            let h_justify = ["left", "center", "right"][below(3)];
            let v_justify = ["top", "center", "bottom"][below(3)];
            let text = format!("FUZZ{}", below(4));
            let (vertical, bold) = (below(2) == 0, below(2) == 0);
            vec![call(
                "text.add",
                json!({ "document": document, "text": text, "at": point(below), "h_justify": h_justify, "v_justify": v_justify,
                        "vertical": vertical, "bold": bold }),
            )]
        }
        18 if below(2) == 0 => {
            let text = ["FUZZ", "FUZZ TEXT IN A BOX THAT WRAPS", "TWO\nLINES"][below(3)];
            let (start, end) = (point(below), point(below));
            vec![call("text_box.add", json!({ "document": document, "text": text, "start": start, "end": end, "border": below(4) != 0 }))]
        }
        18 if below(2) == 0 => {
            let polylines: Vec<(String, Vec<[i64; 2]>)> = screen
                .items
                .iter()
                .filter_map(|item| match item {
                    SchItem::Shape(shape) if !shape.points.is_empty() => Some((item.uuid().to_string(), shape.points.clone())),
                    SchItem::RuleArea(area) => Some((item.uuid().to_string(), area.polyline.points.clone())),
                    _ => None,
                })
                .map(|(id, points)| (id, points.iter().map(|p| [i64::from(p.x) * 100, i64::from(p.y) * 100]).collect()))
                .collect();
            if polylines.is_empty() {
                return None;
            }
            let (id, corners) = &polylines[below(polylines.len())];
            if below(2) == 0 {
                vec![call("shape.add_corner", json!({ "id": id, "at": point(below) }))]
            } else {
                vec![call("shape.remove_corner", json!({ "id": id, "at": corners[below(corners.len())] }))]
            }
        }
        18 if below(3) == 0 => {
            if below(2) == 0 {
                let cells = ["A", "B", "${TITLE}"][..below(4).min(3)].to_vec();
                vec![call("table.add", json!({ "document": document, "start": point(below), "end": point(below), "cells": cells }))]
            } else {
                let mut points: Vec<Value> = (0..3 + below(3)).map(|_| point(below)).collect();
                if below(2) == 0 {
                    points.push(points[0].clone());
                }
                vec![call("rule_area.add", json!({ "document": document, "points": points }))]
            }
        }
        18 => {
            let (kind, count) = [("rectangle", 2), ("circle", 2), ("arc", 3), ("bezier", 4)][below(4)];
            let mut points = Vec::new();
            for _ in 0..count {
                points.push(point(below));
            }
            let fill = ["none", "outline", "background"][below(3)];
            vec![call("shape.add", json!({ "document": document, "kind": kind, "points": points, "fill": fill }))]
        }
        17 if below(2) == 0 => {
            let start = point(below);
            let end = point(below);
            vec![call("line.add", json!({ "document": document, "points": [start, end] }))]
        }
        17 => {
            let direction = ["down_right", "up_right", "down_left", "up_left"][below(4)];
            vec![call("bus_entry.add", json!({ "document": document, "at": point(below), "direction": direction }))]
        }
        16 => {
            let dx = (below(5) as i64 - 2) * GRID_NM;
            let dy = (below(5) as i64 - 2) * GRID_NM;
            vec![call("item.repeat", json!({ "ids": some, "dx": dx, "dy": dy, "increment": below(3) as i64 - 1 }))]
        }
        15 => match below(4) {
            0 => {
                let pins: Vec<String> = screen
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        SchItem::Symbol(symbol) => Some(symbol.pins.iter().map(|pin| pin.uuid.to_string())),
                        _ => None,
                    })
                    .flatten()
                    .collect();
                if pins.is_empty() {
                    return None;
                }
                let some_pins: Vec<&String> = (0..2 + below(2)).map(|_| &pins[below(pins.len())]).collect();
                vec![call("pin.swap_labels", json!({ "pins": some_pins }))]
            }
            1 => vec![call("symbol.swap_unit_labels", json!({ "ids": some }))],
            _ => vec![call("item.swap", json!({ "ids": some }))],
        },
        14 => match below(4) {
            0 => vec![call("item.autoplace_fields", json!({ "ids": some }))],
            1 => {
                let justify = ["left", "center", "right"][below(3)];
                let field = [Value::Null, json!("Reference"), json!("Value")][below(3)].clone();
                vec![call("text.justify", json!({ "ids": some, "justify": justify, "field": field }))]
            }
            _ => {
                let edge = ["left", "center_x", "right", "top", "center_y", "bottom"][below(6)];
                vec![call("item.align", json!({ "ids": some, "edge": edge }))]
            }
        },
        13 => {
            let labels: Vec<String> = screen
                .items
                .iter()
                .filter(|item| matches!(item, SchItem::Label(_) | SchItem::Text(_) | SchItem::TextBox(_)))
                .map(|item| item.uuid().to_string())
                .collect();
            if labels.is_empty() {
                return None;
            }
            let kind = ["label", "global_label", "hierarchical_label", "netclass_flag", "text", "text_box"][below(6)];
            let mut some_labels: Vec<&String> = (0..1 + below(2)).map(|_| &labels[below(labels.len())]).collect();
            some_labels.dedup();
            vec![call("label.convert", json!({ "ids": some_labels, "kind": kind }))]
        }
        11 | 12 if symbols.is_empty() => return None,
        11 => {
            let id = &symbols[below(symbols.len())];
            let (field, text) = [("Reference", format!("FZ{}", below(4))), ("Value", format!("FUZZ{}", below(4))), ("Footprint", String::new())]
                [below(3)]
            .clone();
            let at = if below(2) == 0 { point(below) } else { Value::Null };
            let visible = [json!(true), json!(false), Value::Null][below(3)].clone();
            vec![call("field.set", json!({ "id": id, "field": field, "text": text, "at": at, "visible": visible }))]
        }
        12 => {
            let id = &symbols[below(symbols.len())];
            let sheets: Vec<String> =
                screen.items.iter().filter(|item| matches!(item, SchItem::Sheet(_))).map(|item| item.uuid().to_string()).collect();
            match below(3) {
                0 if !sheets.is_empty() => {
                    let sheet = &sheets[below(sheets.len())];
                    match below(3) {
                        0 => vec![call("sheet.set_page_number", json!({ "id": sheet, "page": format!("{}", 2 + below(20)) }))],
                        1 => vec![call("sheet.cleanup_pins", json!({ "id": sheet }))],
                        _ => vec![call("sheet.autoplace_pins", json!({ "id": sheet }))],
                    }
                }
                1 if below(2) == 0 => {
                    let body_style = [json!(1), json!(2), Value::Null][below(3)].clone();
                    vec![call("symbol.set_body_style", json!({ "id": id, "body_style": body_style }))]
                }
                1 => {
                    let unit = [Value::Null, json!(1 + below(4))][below(2)].clone();
                    vec![call("symbol.place_unit", json!({ "id": id, "at": point(below), "unit": unit }))]
                }
                _ => vec![call("symbol.set_unit", json!({ "id": id, "unit": 1 + below(4), "swap": below(2) == 0 }))],
            }
        }
        10 => {
            let attribute = ["dnp", "exclude_from_bom", "exclude_from_board", "exclude_from_sim", "exclude_from_pos_files"][below(5)];
            let value = [json!(true), json!(false), Value::Null][below(3)].clone();
            vec![call("item.set_attribute", json!({ "ids": some, "attribute": attribute, "value": value }))]
        }
        0 | 1 => vec![call("item.rotate", json!({ "ids": some, "clockwise": below(2) == 0 }))],
        2 | 3 => {
            let flip = ["left_right", "top_bottom"][below(2)];
            vec![call("item.mirror", json!({ "ids": some, "flip": flip }))]
        }
        4 => {
            let names: Vec<&String> = screen.lib_symbols.keys().filter(|name| name.contains(':')).collect();
            if names.is_empty() {
                return None;
            }
            let lib_id = names[below(names.len())];
            vec![call("symbol.place", json!({ "document": document, "lib_id": lib_id, "at": point(below), "angle": 90 * below(4) }))]
        }
        5 => {
            let start = point(below);
            let end = point(below);
            vec![call("wire.add", json!({ "document": document, "points": [start, [end[0].clone(), start[1].clone()]] }))]
        }
        6 => {
            let kind = ["label", "global_label", "hierarchical_label", "netclass_flag"][below(4)];
            vec![call("label.add", json!({ "document": document, "kind": kind, "text": format!("FUZZ{}", below(4)), "at": point(below) }))]
        }
        7 => {
            let command = ["junction.add", "no_connect.add"][below(2)];
            vec![call(command, json!({ "document": document, "at": point(below) }))]
        }
        8 => vec![call("wire.connect", json!({ "document": document, "from": point(below), "to": point(below) }))],
        _ if below(2) == 0 => vec![call("schematic.annotate", json!({ "scope": "sheet", "document": document, "reset": below(2) == 0 }))],
        _ if below(2) == 0 => vec![call("annotation.clear", json!({ "scope": "sheet", "document": document }))],
        _ => {
            let first = ["R1", "R?", "C2", "U1", "#PWR01"][below(5)];
            vec![call(
                "annotation.increment",
                json!({ "first": first, "increment": 1 + below(3), "all_sheets": below(2) == 0, "document": document }),
            )]
        }
    };
    Some(calls)
}

const ORACLE_PROJECTS: usize = 30;
const MAX_BATCHES: usize = 6;
const TIE: &str = "R-tree tie";
const SAVED: &str = "netlist port: the same from the saved files";

struct OracleProject {
    name: String,
    files: Vec<PathBuf>,
    screens: usize,
    sheets: usize,
}

#[derive(Default)]
struct Sequence {
    batches: Vec<String>,
    rejected: usize,
    difference: Option<String>,
}

pub fn oracle(args: &[&str]) -> ExitCode {
    let seed = args.first().and_then(|text| text.parse().ok()).unwrap_or(1);
    let count = args.get(1).and_then(|text| text.parse().ok()).unwrap_or(100);
    let first = args.get(2).and_then(|text| text.parse().ok()).unwrap_or(0);
    let outcome = run_oracle(seed, first, count);
    println!("{}", crate::oracle_run::child_process_line());
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("sch-edit-oracle: {error}");
            ExitCode::FAILURE
        }
    }
}

fn sequence_rng(seed: u64, index: usize) -> Rng {
    Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (index as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9))
}

fn run_oracle(seed: u64, start: usize, count: usize) -> Result<bool, String> {
    let root = oracle_dir("sch-edit").join("oracle");
    let projects = oracle_projects(&root)?;
    println!("projects: {}", projects.len());
    let (mut equal, mut different, mut tied, mut saved, mut rejected) = (0, 0, 0, 0, 0);
    let tie_prefix = format!("netlist ({TIE}");
    let saved_prefix = format!("netlist ({SAVED}");
    let in_netlist_port = |difference: &str| difference.starts_with(&tie_prefix) || difference.starts_with(&saved_prefix);
    let mut first: Option<(usize, String)> = None;
    for index in start..start + count {
        let project = &projects[index % projects.len()];
        let dir = root.join(format!("{seed}-{index}"));
        let mut rng = sequence_rng(seed, index);
        let length = 1 + rng.below(MAX_BATCHES);
        let sequence = run_sequence(project, &dir, &mut rng, length, false)?;
        rejected += sequence.rejected;
        match sequence.difference {
            None => {
                equal += 1;
                fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
            }
            Some(difference) => {
                different += 1;
                tied += usize::from(difference.starts_with(&tie_prefix));
                saved += usize::from(difference.starts_with(&saved_prefix));
                println!("different {seed}-{index} {}: {difference}", project.name);
                for batch in &sequence.batches {
                    println!("  {batch}");
                }
                match &first {
                    Some((_, found)) if in_netlist_port(&difference) || !in_netlist_port(found.as_str()) => {}
                    _ => first = Some((index, difference)),
                }
            }
        }
    }
    println!(
        "sequences: {count}, equal: {equal}, different: {different} ({tied} of them only in an R-tree tie, {saved} the same in the port's \
         netlist of the saved files), rejected batches: {rejected}"
    );
    if let Some((index, difference)) = first {
        let project = &projects[index % projects.len()];
        let dir = root.join(format!("{seed}-{index}-stepwise"));
        let mut rng = sequence_rng(seed, index);
        let length = 1 + rng.below(MAX_BATCHES);
        let stepwise = run_sequence(project, &dir, &mut rng, length, true)?;
        println!("first difference: {seed}-{index} {}: {difference}", project.name);
        match (stepwise.difference, stepwise.batches.last()) {
            (Some(found), Some(batch)) => println!("  checked after each batch, it appears after batch {}: {batch}\n  {found}", stepwise.batches.len()),
            _ => println!("  checked after each batch, the difference does not appear again"),
        }
    }
    Ok(different == 0)
}

fn oracle_projects(root: &Path) -> Result<Vec<OracleProject>, String> {
    let list = root.join("projects.txt");
    let names: Vec<String> = match fs::read_to_string(&list) {
        Ok(text) => text.lines().map(str::to_owned).collect(),
        Err(_) => select_projects(root, &list)?,
    };
    names.iter().map(|name| oracle_project(name)).collect()
}

fn select_projects(root: &Path, list: &Path) -> Result<Vec<String>, String> {
    let mut log = String::new();
    let mut candidates = Vec::new();
    for pro in super::corpus(&["kicad_pro"]) {
        let name = pro.strip_prefix(kicad_ref()).map_err(|_| "a corpus file lies under the reference root")?.to_string_lossy().replace('\\', "/");
        match oracle_project(&name) {
            Ok(project) => candidates.push(project),
            Err(reason) => log.push_str(&format!("{name}: not loaded: {reason}\n")),
        }
    }
    candidates.sort_by(|a, b| (b.sheets > b.screens, b.screens).cmp(&(a.sheets > a.screens, a.screens)).then_with(|| a.name.cmp(&b.name)));
    let mut accepted = Vec::new();
    for project in &candidates {
        if accepted.len() == ORACLE_PROJECTS {
            break;
        }
        let dir = root.join("baseline").join(accepted.len().to_string());
        match run_sequence(project, &dir, &mut Rng::new(1), 0, false) {
            Ok(Sequence { difference: None, .. }) => {
                log.push_str(&format!("{}: accepted, {} screens, {} sheets\n", project.name, project.screens, project.sheets));
                accepted.push(project.name.clone());
                fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
            }
            Ok(Sequence { difference: Some(reason), .. }) | Err(reason) => log.push_str(&format!("{}: unedited: {reason}\n", project.name)),
        }
    }
    fs::write(root.join("baseline.txt"), &log).map_err(|error| error.to_string())?;
    fs::write(list, accepted.join("\n")).map_err(|error| error.to_string())?;
    Ok(accepted)
}

fn oracle_project(name: &str) -> Result<OracleProject, String> {
    let pro = kicad_ref().join(name);
    let dir = pro.parent().ok_or("a project file has a directory")?;
    let project_name = pro.file_stem().ok_or("a project file has a name")?.to_string_lossy().into_owned();
    let json = fs::read_to_string(&pro).map_err(|error| error.to_string())?;
    let sheets: Vec<(PathBuf, Kiid)> = sch::project_top_level_sheets(&json, dir, &project_name)
        .iter()
        .map(|sheet| (dir.join(&sheet.file_name), sheet.uuid))
        .filter(|(file, _)| file.is_file())
        .collect();
    if sheets.is_empty() {
        return Err("the project has no schematic".to_string());
    }
    let schematic = sch::load_top_level_sheets(&sheets, &project_name).map_err(|error| error.to_string())?;
    if let Some(error) = schematic.errors.first() {
        return Err(error.clone());
    }
    let mut files = vec![PathBuf::from(pro.file_name().ok_or("a project file has a name")?)];
    for loaded in schematic.screens.iter().filter(|loaded| !loaded.file.as_os_str().is_empty()) {
        let file = std::path::absolute(&loaded.file).map_err(|error| error.to_string())?;
        let relative = file.strip_prefix(std::path::absolute(dir).map_err(|error| error.to_string())?);
        files.push(relative.map_err(|_| format!("{} lies outside the project directory", loaded.file.display()))?.to_path_buf());
    }
    for entry in fs::read_dir(dir).map_err(|error| error.to_string())?.flatten() {
        let file = entry.file_name();
        if file == "sym-lib-table" || file == "fp-lib-table" || entry.path().extension().is_some_and(|extension| extension == "kicad_sym") {
            files.push(PathBuf::from(file));
        }
    }
    Ok(OracleProject { name: name.to_string(), files, screens: schematic.screens.len(), sheets: schematic.hierarchy.len() })
}

fn copy_project(project: &OracleProject, dir: &Path) -> Result<PathBuf, String> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    let pro = kicad_ref().join(&project.name);
    let source = pro.parent().ok_or("a project file has a directory")?;
    for file in &project.files {
        let to = dir.join(file);
        fs::create_dir_all(to.parent().ok_or("a file has a directory")?).map_err(|error| error.to_string())?;
        copy_writable(&source.join(file), &to).map_err(|error| format!("{}: {error}", source.join(file).display()))?;
    }
    Ok(dir.join(&project.files[0]))
}

fn run_sequence(project: &OracleProject, dir: &Path, rng: &mut Rng, length: usize, stepwise: bool) -> Result<Sequence, String> {
    let pro = copy_project(project, dir)?;
    let mut engine = Engine::open(&pro).map_err(|error| error.to_string())?;
    let schematic = engine.design().schematic();
    let top_names = load_schematic(&schematic.screens[schematic.top_levels[0].screen].file).map_err(|error| error.to_string())?.top_names;
    let mut sequence = Sequence::default();
    for _ in 0..length {
        let screens: Vec<DocId> = engine.design().documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))).collect();
        let doc = screens[rng.below(screens.len())];
        let calls = if rng.below(2) == 0 {
            let ids = unique_ids(&engine, doc);
            if ids.is_empty() { None } else { fuzz_calls(&engine, doc, &ids, &mut |n| rng.below(n)) }
        } else {
            random_calls(&engine, doc, rng)
        };
        let Some(calls) = calls else { continue };
        match engine.apply_batch(&calls) {
            Ok(_) => sequence.batches.push(serde_json::to_string(&calls).map_err(|error| error.to_string())?),
            Err(_) => sequence.rejected += 1,
        }
        if stepwise {
            sequence.difference = compare_with_kicad(&mut engine, dir, &top_names)?;
            if sequence.difference.is_some() {
                return Ok(sequence);
            }
        }
    }
    if length == 0 {
        let design = engine.design();
        for doc in design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_))) {
            fs::write(design.file(doc), design.render(doc)).map_err(|error| error.to_string())?;
        }
    }
    if !stepwise {
        sequence.difference = compare_with_kicad(&mut engine, dir, &top_names)?;
    }
    Ok(sequence)
}

fn as_saved(mut schematic: sch::Schematic) -> sch::Schematic {
    let root = schematic.top_levels[0].screen;
    if schematic.screens[root].screen.version < sch::SEXPR_SCHEMATIC_FILE_VERSION {
        for loaded in &mut schematic.screens {
            loaded.screen.version = sch::SEXPR_SCHEMATIC_FILE_VERSION;
            loaded.screen.legacy_symbol_instances.clear();
            loaded.screen.legacy_sheet_instances.clear();
        }
    }
    schematic
}

fn in_file_order(mut schematic: sch::Schematic) -> sch::Schematic {
    for (index, loaded) in schematic.screens.iter_mut().enumerate() {
        let before: Vec<Kiid> = loaded.screen.sheets().map(|sheet| sheet.uuid).collect();
        loaded.screen.items.sort_by_key(|item| (item.type_rank(), item.uuid()));
        let screens = &schematic.sheet_screens[index];
        let after: Vec<usize> = loaded
            .screen
            .sheets()
            .map(|sheet| screens[before.iter().position(|&uuid| uuid == sheet.uuid).expect("sorting keeps every sheet")])
            .collect();
        schematic.sheet_screens[index] = after;
    }
    schematic
}

fn canonical_text(list: &sexpr::List, without_nets: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    for item in &list.items {
        match item {
            sexpr::Node::Atom(atom) => parts.push(atom.raw.to_string()),
            sexpr::Node::List(child) if without_nets && child.name() == "nets" => {}
            sexpr::Node::List(child) => parts.push(canonical_text(child, without_nets)),
        }
    }
    if list.name() == "tstamps" {
        parts[1..].sort();
    }
    format!("({})", parts.join(" "))
}

fn anonymous_nets(root: &sexpr::List) -> Vec<String> {
    let mut nets: Vec<String> = root
        .child("nets")
        .into_iter()
        .flat_map(kelvin_engine::sexpr::List::children)
        .filter(|net| net.name() == "net")
        .map(|net| {
            let mut parts: Vec<String> =
                net.children().filter(|child| !matches!(child.name(), "code" | "name")).map(|child| canonical_text(child, false)).collect();
            parts.sort();
            parts.join(" ")
        })
        .collect();
    nets.sort();
    nets
}

fn tie_order(ours: &str, theirs: &str) -> Option<&'static str> {
    let (Ok(ours), Ok(theirs)) = (sexpr::parse(ours), sexpr::parse(theirs)) else { return None };
    if canonical_text(&ours, false) == canonical_text(&theirs, false) {
        Some("tstamps order")
    } else if canonical_text(&ours, true) == canonical_text(&theirs, true) && anonymous_nets(&ours) == anonymous_nets(&theirs) {
        Some("net codes and names")
    } else {
        None
    }
}

fn compare_with_kicad(engine: &mut Engine, dir: &Path, top_names: &[String]) -> Result<Option<String>, String> {
    let written = engine.save().map_err(|error| error.to_string())?;
    let schematic = engine.design().schematic();
    let root = schematic.screens[schematic.top_levels[0].screen].file.to_string_lossy().into_owned();
    let project = engine.project.as_ref().map(|project| project.file.clone());
    let loaded = loaded_from(as_saved(in_file_order(schematic.clone())), top_names.to_vec(), &schematic.project_name, project, dir.to_path_buf(), true);
    let port = export_loaded(&loaded, SchNetlistFormat::KicadSexpr)?;
    if let Err(error) = run_kicad(dir, &["sch", "export", "netlist", "--format", "kicadsexpr", "--output", "kicad.net", &root], "netlist.log") {
        return Ok(Some(error));
    }
    let kicad = fs::read_to_string(dir.join("kicad.net")).map_err(|error| error.to_string())?.replace("\r\n", "\n");
    let (ours, theirs) = (normalize(&port, dir), normalize(&kicad, dir));
    let mut tie = None;
    if let Some(difference) = first_difference(&ours, &theirs) {
        fs::write(dir.join("kelvin.net"), &port).map_err(|error| error.to_string())?;
        match tie_order(&ours, &theirs) {
            Some(class) => tie = Some(format!("netlist ({TIE}: {class}): {difference}")),
            None => {
                let saved = sch::netlist::export_file(Path::new(&root), SchNetlistFormat::KicadSexpr, &[])?;
                if normalize(&saved, dir) != ours {
                    return Ok(Some(format!("netlist: {difference}")));
                }
                tie = Some(format!("netlist ({SAVED}): {difference}"));
            }
        }
    }
    let mut expected = Vec::new();
    for path in &written {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let upgraded = upgrade_written(path, &text)?;
        expected.push((path, text, upgraded));
    }
    for (path, text, upgraded) in expected {
        let target = path.to_string_lossy().into_owned();
        let result = run_kicad(dir, &["sch", "upgrade", "--force", &target], "upgrade.log");
        let theirs = fs::read_to_string(path).map_err(|error| error.to_string())?.replace("\r\n", "\n");
        fs::write(path, &text).map_err(|error| error.to_string())?;
        let relative = path.strip_prefix(dir).unwrap_or(path).to_string_lossy().into_owned();
        if let Err(error) = result {
            return Ok(Some(format!("upgrade {relative}: {error}")));
        }
        if let Some(difference) = first_difference(&upgraded, &theirs) {
            return Ok(Some(format!("upgrade {relative}: {difference}")));
        }
    }
    Ok(tie)
}

