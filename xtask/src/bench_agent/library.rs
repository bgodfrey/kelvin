use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::grade::Kicad;
use super::prng::Rng;
use super::spec::{Draft, Expect, Job, Seeding};
use crate::fs_util::copy_tree;
use crate::bench_ax::Verdict;
use crate::bench_ax::board::{library_shape, symbol_node, symbol_pin_points, symbol_pins};
use crate::bench_ax::oracle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Package {
    Dip,
    Soic,
    Qfn,
}

#[derive(Serialize, Deserialize)]
pub struct Wanted {
    pub package: Package,
    pub pins: usize,
    pub pitch: f64,
    pub spacing: f64,
    pub pad_size: [f64; 2],
    pub drill: f64,
    pub pin_names: Vec<String>,
    pub library: String,
    pub part: String,
}

const ERC: [&str; 5] = ["sch", "erc", "--format", "json", "--severity-all"];
const DRC: [&str; 6] = ["pcb", "drc", "--format", "json", "--severity-all", "--refill-zones"];
const SHEET_UUID: &str = "a1111111-1111-4111-8111-111111111111";

pub fn expected_pads(wanted: &Wanted) -> Vec<(String, (f64, f64), (f64, f64))> {
    let mut pads = Vec::new();
    match wanted.package {
        Package::Dip | Package::Soic => {
            let half = wanted.pins / 2;
            for index in 0..half {
                let y = -((half - 1) as f64 * wanted.pitch) / 2.0 + index as f64 * wanted.pitch;
                pads.push(((index + 1).to_string(), (-wanted.spacing / 2.0, y), (wanted.pad_size[0], wanted.pad_size[1])));
            }
            for index in 0..half {
                let y = ((half - 1) as f64 * wanted.pitch) / 2.0 - index as f64 * wanted.pitch;
                pads.push(((half + index + 1).to_string(), (wanted.spacing / 2.0, y), (wanted.pad_size[0], wanted.pad_size[1])));
            }
        }
        Package::Qfn => {
            let n = wanted.pins / 4;
            let e = wanted.spacing / 2.0;
            let side = (wanted.pad_size[0], wanted.pad_size[1]);
            let top = (wanted.pad_size[1], wanted.pad_size[0]);
            let mut number = 1;
            let mut push = |x: f64, y: f64, size: (f64, f64)| {
                pads.push((number.to_string(), (x, y), size));
                number += 1;
            };
            for index in 0..n {
                let offset = (index as f64 - (n - 1) as f64 / 2.0) * wanted.pitch;
                push(-e, offset, side);
            }
            for index in 0..n {
                let offset = (index as f64 - (n - 1) as f64 / 2.0) * wanted.pitch;
                push(offset, e, top);
            }
            for index in 0..n {
                let offset = (index as f64 - (n - 1) as f64 / 2.0) * wanted.pitch;
                push(e, -offset, side);
            }
            for index in 0..n {
                let offset = (index as f64 - (n - 1) as f64 / 2.0) * wanted.pitch;
                push(-offset, -e, top);
            }
        }
    }
    pads
}

fn fmt(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

pub fn empty_schematic(name: &str) -> String {
    format!("(kicad_sch\n\t(version 20260101)\n\t(generator \"eeschema\")\n\t(generator_version \"10.0\")\n\t(uuid \"{SHEET_UUID}\")\n\t(paper \"A4\")\n\t(title_block\n\t\t(title \"{name}\")\n\t)\n\t(lib_symbols)\n\t(sheet_instances\n\t\t(path \"/\" (page \"{SHEET_UUID}\"))\n\t)\n)\n")
}

pub fn empty_board(name: &str) -> String {
    format!(
        "(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n\t(generator_version \"10.0\")\n\t(general\n\t\t(thickness 1.6)\n\t\t(legacy_teardrops no)\n\t)\n\t(paper \"A4\")\n\t(title_block\n\t\t(title \"{name}\")\n\t)\n\t(layers\n\t\t(0 \"F.Cu\" signal \"top_layer\")\n\t\t(2 \"B.Cu\" signal \"bottom_layer\")\n\t\t(9 \"F.Adhes\" user \"F.Adhesive\")\n\t\t(11 \"B.Adhes\" user \"B.Adhesive\")\n\t\t(13 \"F.Paste\" user)\n\t\t(15 \"B.Paste\" user)\n\t\t(5 \"F.SilkS\" user \"F.Silkscreen\")\n\t\t(7 \"B.SilkS\" user \"B.Silkscreen\")\n\t\t(1 \"F.Mask\" user)\n\t\t(3 \"B.Mask\" user)\n\t\t(25 \"Edge.Cuts\" user)\n\t\t(31 \"F.CrtYd\" user \"F.Courtyard\")\n\t\t(29 \"B.CrtYd\" user \"B.Courtyard\")\n\t\t(35 \"F.Fab\" user)\n\t\t(33 \"B.Fab\" user)\n\t)\n\t(setup\n\t\t(stackup\n\t\t\t(layer \"F.SilkS\"\n\t\t\t\t(type \"Top Silk Screen\")\n\t\t\t)\n\t\t\t(layer \"F.Paste\"\n\t\t\t\t(type \"Top Solder Paste\")\n\t\t\t)\n\t\t\t(layer \"F.Mask\"\n\t\t\t\t(type \"Top Solder Mask\")\n\t\t\t\t(thickness 0.01)\n\t\t\t)\n\t\t\t(layer \"F.Cu\"\n\t\t\t\t(type \"copper\")\n\t\t\t\t(thickness 0.035)\n\t\t\t)\n\t\t\t(layer \"dielectric 1\"\n\t\t\t\t(type \"core\")\n\t\t\t\t(thickness 1.51)\n\t\t\t\t(material \"FR4\")\n\t\t\t)\n\t\t\t(layer \"B.Cu\"\n\t\t\t\t(type \"copper\")\n\t\t\t\t(thickness 0.035)\n\t\t\t)\n\t\t\t(layer \"B.Mask\"\n\t\t\t\t(type \"Bottom Solder Mask\")\n\t\t\t\t(thickness 0.01)\n\t\t\t)\n\t\t\t(layer \"B.Paste\"\n\t\t\t\t(type \"Bottom Solder Paste\")\n\t\t\t)\n\t\t\t(layer \"B.SilkS\"\n\t\t\t\t(type \"Bottom Silk Screen\")\n\t\t\t)\n\t\t)\n\t\t(pad_to_mask_clearance 0)\n\t)\n\t(net 0 \"\")\n\t(gr_line\n\t\t(start 90 90)\n\t\t(end 150 90)\n\t\t(stroke (width 0.1) (type default))\n\t\t(layer \"Edge.Cuts\")\n\t\t(uuid \"{uuid1}\")\n\t)\n\t(gr_line\n\t\t(start 150 90)\n\t\t(end 150 140)\n\t\t(stroke (width 0.1) (type default))\n\t\t(layer \"Edge.Cuts\")\n\t\t(uuid \"{uuid2}\")\n\t)\n\t(gr_line\n\t\t(start 150 140)\n\t\t(end 90 140)\n\t\t(stroke (width 0.1) (type default))\n\t\t(layer \"Edge.Cuts\")\n\t\t(uuid \"{uuid3}\")\n\t)\n\t(gr_line\n\t\t(start 90 140)\n\t\t(end 90 90)\n\t\t(stroke (width 0.1) (type default))\n\t\t(layer \"Edge.Cuts\")\n\t\t(uuid \"{uuid4}\")\n\t)\n)\n",
        uuid1 = uuid(101),
        uuid2 = uuid(102),
        uuid3 = uuid(103),
        uuid4 = uuid(104)
    )
}

fn empty_project(name: &str) -> String {
    format!(
        "{{\n  \"meta\": {{ \"filename\": \"{name}.kicad_pro\", \"version\": 3 }},\n  \"net_settings\": {{\n    \"classes\": [{{ \"bus_width\": 12, \"clearance\": 0.15, \"diff_pair_gap\": 0.25, \"diff_pair_via_gap\": 0.25, \"diff_pair_width\": 0.25, \"line_style\": 0, \"microvia_diameter\": 0.508, \"microvia_drill\": 0.127, \"name\": \"Default\", \"pcb_color\": \"rgba(0, 0, 0, 0.000)\", \"priority\": 2147483647, \"schematic_color\": \"rgba(0, 0, 0, 0.000)\", \"track_width\": 0.25, \"tuning_profile\": \"\", \"via_diameter\": 0.8, \"via_drill\": 0.4, \"wire_width\": 6 }}],\n    \"meta\": {{ \"version\": 5 }},\n    \"net_colors\": {{}},\n    \"netclass_assignments\": {{}},\n    \"netclass_patterns\": []\n  }},\n  \"text_variables\": {{}}\n}}\n"
    )
}

fn package_name(package: Package) -> &'static str {
    match package {
        Package::Dip => "DIP",
        Package::Soic => "SOIC",
        Package::Qfn => "QFN",
    }
}

pub fn generate(rng: &mut Rng) -> Result<Draft, String> {
    let package = [Package::Dip, Package::Soic, Package::Qfn][rng.below(3)];
    let (pins, pitch, spacing, pad_size, drill) = match package {
        Package::Dip => (*rng.pick(&[8usize, 10, 12, 14, 16, 20, 24]), 2.54, 7.62, [1.7, 1.7], 0.8),
        Package::Soic => (*rng.pick(&[8usize, 14, 16, 24]), 1.27, 3.81, [1.9, 0.6], 0.0),
        Package::Qfn => {
            let pins = *rng.pick(&[8usize, 12, 16, 20, 24]);
            let n = pins / 4;
            let pitch = *rng.pick(&[0.5, 0.65, 0.8]);
            (pins, pitch, (n - 1) as f64 * pitch + 1.6, [0.8, 0.3], 0.0)
        }
    };
    let prefix = *rng.pick(&["ALPHA", "BRAVO", "CHIP", "DEV", "NODE", "SIG"]);
    let pin_names: Vec<String> = (1..=pins).map(|index| format!("{prefix}{index}")).collect();
    let library = rng.pick(&["BenchLib", "ProjectLib", "CustomLib", "LabLib"]).to_string();
    let part = format!("{}{}", rng.pick(&["SensorDev", "IoChip", "SignalHub", "WaveCore"]), rng.between(10, 99));
    let name = format!("{}-{}", rng.pick(&["dev-board", "lab-fixture", "io-carrier", "sensor-pod"]), rng.between(2, 9));
    let wanted = Wanted { package, pins, pitch, spacing, pad_size, drill, pin_names, library: library.clone(), part: part.clone() };
    let pads = expected_pads(&wanted);
    let (pin1, pin2) = (pads[0].1, pads[1].1);
    let drill_text = if drill > 0.0 { format!(", with a {} mm drill in every pad", fmt(drill)) } else { ", with no drill".to_string() };
    let layout = match package {
        Package::Dip | Package::Soic => format!("in two columns {} mm apart: pins 1 to {} down the left column, then pins {} to {} up the right column", fmt(spacing), pins / 2, pins / 2 + 1, pins),
        Package::Qfn => {
            let n = pins / 4;
            format!("round the four sides of a square {} mm across (half-width e = {} mm), {} pads per side, each row centred on its side: with offset(i) = (i - ({}-1)/2) * {} mm for i = 0 to {}, pins 1 to {} sit at (-e, offset(i)), pins {} to {} at (offset(i), e), pins {} to {} at (e, -offset(i)) and pins {} to {} at (-offset(i), -e); the long side of every pad points at the centre", fmt(spacing), fmt(spacing / 2.0), n, n, fmt(pitch), n - 1, n, n + 1, 2 * n, 2 * n + 1, 3 * n, 3 * n + 1, 4 * n)
        }
    };
    let pin_list = wanted.pin_names.iter().enumerate().map(|(index, pin)| format!("{} = {}", index + 1, pin)).collect::<Vec<_>>().join(", ");
    let prompt = format!(
        "In this empty project, make a new part and its footprint in the project libraries, and use them nowhere else. The part is a {}-pin device in a {} package.\n\nLibrary: a symbol named `{part}` in `libs/{library}.kicad_sym`, and a footprint named `{part}` in `libs/{library}.pretty/{part}.kicad_mod`. The library tables in the project already point at those files.\n\nSymbol: one unit, {pins} pins numbered 1 to {pins}, named: {pin_list}. Draw the pins sensibly around the body.\n\nFootprint: origin at the centre of the part, x to the right, y down the page as KiCad writes it. Pads {layout}. Pad pitch {pitch} mm, every pad {} by {} mm{drill_text}. Pin 1 sits at ({}, {}), pin 2 at ({}, {}) in millimetres from the origin. Pad numbers are the pin numbers as text.\n\nSave both library files. Finish with a short report naming the package, the pin count and the pitch.",
        pins,
        package_name(package),
        fmt(pad_size[0]),
        fmt(pad_size[1]),
        fmt(pin1.0),
        fmt(pin1.1),
        fmt(pin2.0),
        fmt(pin2.1)
    );
    let seeding = Seeding {
        copy: None,
        write: vec![
            (format!("{name}.kicad_pro"), empty_project(&name)),
            (format!("{name}.kicad_sch"), empty_schematic(&name)),
            (format!("{name}.kicad_pcb"), empty_board(&name)),
            ("sym-lib-table".to_string(), format!("(sym_lib_table\n\t(version 7)\n\t(lib (name \"{library}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/libs/{library}.kicad_sym\") (options \"\") (descr \"\"))\n)\n")),
            ("fp-lib-table".to_string(), format!("(fp_lib_table\n\t(version 7)\n\t(lib (name \"{library}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/libs/{library}.pretty\") (options \"\") (descr \"\"))\n)\n")),
            (format!("libs/{library}.kicad_sym"), "(kicad_symbol_lib\n\t(version 20250114)\n\t(generator \"eeschema\")\n\t(generator_version \"10.0\")\n)\n".to_string()),
        ],
    };
    Ok(Draft { name, prompt, expect: Expect::Library(wanted), seeding })
}

fn placed_footprint(text: &str, wanted: &Wanted) -> Option<String> {
    let start = text.find("(footprint")?;
    let open = text[start..].find('"')? + start;
    let close = text[open + 1..].find('"')? + open + 1;
    let insert = format!(
        "\n\t(layer \"F.Cu\")\n\t(uuid \"{}\")\n\t(at 120 115)\n\t(path \"/{SHEET_UUID}\")\n\t(property \"Reference\" \"U1\"\n\t\t(at 120 108)\n\t\t(layer \"F.SilkS\")\n\t\t(uuid \"{}\")\n\t\t(effects (font (size 1 1) (thickness 0.15)))\n\t)\n\t(property \"Value\" \"{}\"\n\t\t(at 120 122)\n\t\t(layer \"F.Fab\")\n\t\t(uuid \"{}\")\n\t\t(effects (font (size 1 1) (thickness 0.15)))\n\t)\n\t(property \"Footprint\" \"{}:{}\"\n\t\t(at 120 115)\n\t\t(layer \"F.Fab\")\n\t\t(hide yes)\n\t\t(uuid \"{}\")\n\t\t(effects (font (size 1 1) (thickness 0.15)))\n\t)\n\t(property \"Datasheet\" \"\"\n\t\t(at 120 115)\n\t\t(layer \"F.Fab\")\n\t\t(hide yes)\n\t\t(uuid \"{}\")\n\t\t(effects (font (size 1 1) (thickness 0.15)))\n\t)",
        uuid(201),
        uuid(202),
        wanted.part,
        uuid(203),
        wanted.library,
        wanted.part,
        uuid(204),
        uuid(205)
    );
    Some(format!("{}{}{}", &text[..=close], insert, &text[close + 1..]))
}

fn test_schematic(name: &str, wanted: &Wanted, symbol_text: &str, points: &[(String, f64, f64)]) -> String {
    let mut placed = format!(
        "\t(symbol\n\t\t(lib_id \"{}:{}\")\n\t\t(at 120 100 0)\n\t\t(unit 1)\n\t\t(body_style 1)\n\t\t(exclude_from_sim no)\n\t\t(in_bom yes)\n\t\t(on_board yes)\n\t\t(in_pos_files yes)\n\t\t(dnp no)\n\t\t(uuid \"{}\")\n\t\t(property \"Reference\" \"U1\"\n\t\t\t(at 120 92 0)\n\t\t\t(show_name no)\n\t\t\t(do_not_autoplace no)\n\t\t\t(effects (font (size 1.27 1.27)))\n\t\t)\n\t\t(property \"Value\" \"{}\"\n\t\t\t(at 120 108 0)\n\t\t\t(show_name no)\n\t\t\t(do_not_autoplace no)\n\t\t\t(effects (font (size 1.27 1.27)))\n\t\t)\n\t\t(property \"Footprint\" \"{}:{}\"\n\t\t\t(at 120 100 0)\n\t\t\t(show_name no)\n\t\t\t(do_not_autoplace no)\n\t\t\t(hide yes)\n\t\t\t(effects (font (size 1.27 1.27)))\n\t\t)\n\t\t(property \"Datasheet\" \"\"\n\t\t\t(at 120 100 0)\n\t\t\t(show_name no)\n\t\t\t(do_not_autoplace no)\n\t\t\t(hide yes)\n\t\t\t(effects (font (size 1.27 1.27)))\n\t\t)\n",
        wanted.library, wanted.part, uuid(301), wanted.part, wanted.library, wanted.part
    );
    for (index, _) in points.iter().enumerate() {
        placed.push_str(&format!("\t\t(pin \"{}\" (uuid \"{}\"))\n", index + 1, uuid(501 + index as u32)));
    }
    placed.push_str(&format!(
        "\t\t(instances\n\t\t\t(project \"{name}\"\n\t\t\t\t(path \"/{SHEET_UUID}\"\n\t\t\t\t\t(reference \"U1\")\n\t\t\t\t\t(unit 1)\n\t\t\t\t\t(value \"{}\")\n\t\t\t\t\t(footprint \"{}:{}\")\n\t\t\t\t)\n\t\t\t)\n\t\t)\n\t)\n",
        wanted.part, wanted.library, wanted.part
    ));
    for (index, (_, x, y)) in points.iter().enumerate() {
        placed.push_str(&format!("\t(no_connect\n\t\t(at {:.4} {:.4})\n\t\t(uuid \"{}\")\n\t)\n", 120.0 + x, 100.0 - y, uuid(310 + index as u32)));
    }
    let base = empty_schematic(name);
    let with_lib = base.replacen("\t(lib_symbols)", &format!("\t(lib_symbols\n{symbol_text}\n\t)"), 1);
    with_lib.replacen("\t(sheet_instances", &format!("{placed}\t(sheet_instances"), 1)
}

fn errors_of(report: &Value) -> usize {
    report["violations"].as_array().into_iter().flatten().chain(report["sheets"].as_array().into_iter().flatten().flat_map(|sheet| sheet["violations"].as_array().into_iter().flatten())).filter(|violation| violation["severity"] == "error").count()
}

pub fn grade(kicad: &Kicad, work: &Path, _seed: &Path, job: &Job, wanted: &Wanted) -> Result<(Vec<Verdict>, Value), String> {
    let mut verdicts = Vec::new();
    let symbol_file = work.join("libs").join(format!("{}.kicad_sym", wanted.library));
    let pins = symbol_pins(&symbol_file, &wanted.part).unwrap_or_default();
    let symbol_ok = pins.len() == wanted.pins && pins.iter().enumerate().all(|(index, (number, label))| number == &(index + 1).to_string() && label == &wanted.pin_names[index]);
    verdicts.push(Verdict::new("symbol pins", symbol_ok, format!("{} pins found, wanted {} named {}..", pins.len(), wanted.pins, wanted.pin_names.first().map_or("none", String::as_str))));
    let footprint_file = work.join("libs").join(format!("{}.pretty", wanted.library)).join(format!("{}.kicad_mod", wanted.part));
    let shape = library_shape(&footprint_file);
    match &shape {
        Err(reason) => {
            verdicts.push(Verdict::new("footprint pads", false, format!("{} does not load as a footprint: {reason}", footprint_file.display())));
        }
        Ok(shape) => {
            let mut problems = Vec::new();
            if shape.pads.len() != wanted.pins {
                problems.push(format!("{} pads, wanted {}", shape.pads.len(), wanted.pins));
            }
            for (number, at, size) in expected_pads(wanted) {
                match shape.pads.iter().find(|pad| pad.number == number) {
                    None => problems.push(format!("pad {number} is missing")),
                    Some(pad) => {
                        if (pad.at.0 - at.0).abs() > 0.02 || (pad.at.1 - at.1).abs() > 0.02 || (pad.size.0 - size.0).abs() > 0.05 || (pad.size.1 - size.1).abs() > 0.05 || (pad.drill - wanted.drill).abs() > 0.02 {
                            problems.push(format!("pad {number} at ({:.2}, {:.2}) size {:.2} by {:.2} drill {:.2}, wanted ({:.2}, {:.2}) size {:.2} by {:.2} drill {:.2}", pad.at.0, pad.at.1, pad.size.0, pad.size.1, pad.drill, at.0, at.1, size.0, size.1, wanted.drill));
                        }
                    }
                }
            }
            if problems.is_empty() {
                verdicts.push(Verdict::new("footprint pads", true, format!("{} pads at the specified pitch and size", wanted.pins)));
            } else {
                verdicts.push(Verdict::new("footprint pads", false, problems.join("; ")));
            }
        }
    }
    load_check(kicad, work, job, wanted, &mut verdicts);
    Ok((verdicts, json!({"pins": wanted.pins, "package": package_name(wanted.package)})))
}

fn load_check(kicad: &Kicad, work: &Path, job: &Job, wanted: &Wanted, verdicts: &mut Vec<Verdict>) {
    let symbol_file = work.join("libs").join(format!("{}.kicad_sym", wanted.library));
    let footprint_file = work.join("libs").join(format!("{}.pretty", wanted.library)).join(format!("{}.kicad_mod", wanted.part));
    let node = symbol_node(&symbol_file, &wanted.part).ok().flatten();
    let footprint_text = fs::read_to_string(&footprint_file).unwrap_or_default();
    let points = symbol_pin_points(&symbol_file, &wanted.part).unwrap_or_default();
    let (Some(node), Some(placed)) = (node, placed_footprint(&footprint_text, wanted)) else {
        verdicts.push(Verdict::new("loads in KiCad", false, "the symbol or footprint cannot be placed in a test project"));
        return;
    };
    let node = node.replacen(&format!("\"{}\"", wanted.part), &format!("\"{}:{}\"", wanted.library, wanted.part), 1);
    let scratch = work.parent().map_or_else(|| work.join("lib-scratch"), |parent| parent.join("lib-scratch"));
    if scratch.exists() {
        let _ = fs::remove_dir_all(&scratch);
    }
    let project = scratch.join("project");
    let build = copy_tree(work, &project).map_err(|e| e.to_string()).and_then(|()| {
        fs::write(project.join(format!("{}.kicad_sch", job.name)), test_schematic(&job.name, wanted, &node, &points)).map_err(|e| e.to_string())?;
        let board = empty_board(&job.name);
        let at = board.rfind(')').ok_or("the board template has no end")?;
        let full = format!("{}{}\n{}", &board[..at], placed, &board[at..]);
        fs::write(project.join(format!("{}.kicad_pcb", job.name)), full).map_err(|e| e.to_string())
    });
    if let Err(reason) = build {
        verdicts.push(Verdict::new("loads in KiCad", false, reason));
        return;
    }
    let erc = kicad.json(&ERC, &project, &format!("{}.kicad_sch", job.name), "lib-erc");
    let drc = kicad.json(&DRC, &project, &format!("{}.kicad_pcb", job.name), "lib-drc");
    match erc {
        Ok(report) => {
            let report = oracle::report(report, "unconnected_items");
            let errors = report.violations.iter().filter(|violation| violation["severity"] == "error").count();
            verdicts.push(Verdict::new("loads in a schematic", errors == 0 && report.unconnected == 0, format!("{errors} ERC errors, {} unconnected", report.unconnected)));
        }
        Err(reason) => {
            verdicts.push(Verdict::new("loads in a schematic", false, reason));
        }
    }
    match drc {
        Ok(report) => {
            let errors = errors_of(&report);
            verdicts.push(Verdict::new("loads on a board", errors == 0, format!("{errors} DRC errors")));
        }
        Err(reason) => {
            verdicts.push(Verdict::new("loads on a board", false, reason));
        }
    }
    let _ = fs::remove_dir_all(&scratch);
}
