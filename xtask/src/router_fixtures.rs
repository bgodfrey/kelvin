use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::calc::electrical_spacing_iec60664::{compute, Field, Iec60664Input, InsulationType, MaterialGroup, PollutionDegree};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use serde_json::json;

struct PadSpec {
    number: String,
    dx: i64,
    dy: i64,
    shape: &'static str,
    w: i64,
    h: i64,
    drill: Option<i64>,
    thru: bool,
    net: &'static str,
    bga: bool,
}

struct FpSpec {
    lib: &'static str,
    reference: String,
    value: &'static str,
    at: (i64, i64),
    rot: i64,
    pads: Vec<PadSpec>,
}

struct Spec {
    name: &'static str,
    w: i64,
    h: i64,
    copper: i32,
    nets: Vec<&'static str>,
    footprints: Vec<FpSpec>,
    gnd_layers: &'static [&'static str],
    expected_pre: usize,
    expected_after: usize,
}

struct Ids {
    board: &'static str,
    n: u32,
}

impl Ids {
    fn next(&mut self) -> String {
        self.n += 1;
        Kiid::from_name(&format!("fixture/{}/{}", self.board, self.n)).to_string()
    }
}

fn m(v: i64) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let a = v.abs();
    let whole = a / 1000;
    let frac = a % 1000;
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        let mut digits = format!("{frac:03}");
        while digits.ends_with('0') {
            digits.pop();
        }
        format!("{sign}{whole}.{digits}")
    }
}

fn smd(number: &str, dx: i64, dy: i64, w: i64, h: i64, net: &'static str) -> PadSpec {
    PadSpec { number: number.to_string(), dx, dy, shape: "rect", w, h, drill: None, thru: false, net, bga: false }
}

fn tht(number: &str, dx: i64, dy: i64, size: i64, drill: i64, net: &'static str) -> PadSpec {
    PadSpec { number: number.to_string(), dx, dy, shape: "circle", w: size, h: size, drill: Some(drill), thru: true, net, bga: false }
}

fn fp(lib: &'static str, reference: &str, value: &'static str, at: (i64, i64), rot: i64, pads: Vec<PadSpec>) -> FpSpec {
    FpSpec { lib, reference: reference.to_string(), value, at, rot, pads }
}

fn soic_pads<const N: usize>(half_x: i64, nets: [&'static str; N]) -> Vec<PadSpec> {
    let half_pitch = 635;
    let mut pads = Vec::new();
    for (i, net) in nets.iter().enumerate() {
        let (number, dx, dy) = if i < N / 2 {
            (format!("{}", i + 1), -half_x, -half_pitch * (N / 2 - 1) as i64 + 1270 * i as i64)
        } else {
            (format!("{}", i + 1), half_x, half_pitch * (N / 2 - 1) as i64 - 1270 * (i - N / 2) as i64)
        };
        pads.push(PadSpec { number, dx, dy, shape: "rect", w: 1500, h: 600, drill: None, thru: false, net, bga: false });
    }
    pads
}

fn hv_board() -> Spec {
    Spec {
        name: "synth_hv_creepage",
        w: 50000,
        h: 40000,
        copper: 2,
        nets: vec!["+230V", "MAINS_N", "SENSE", "GND"],
        footprints: vec![
            fp("TerminalBlock2", "J1", "TB2", (6000, 14500), 0, vec![tht("1", 0, 0, 3000, 1500, "+230V"), tht("2", 0, 5000, 3000, 1500, "MAINS_N")]),
            fp("R1206", "R1", "R_1206", (22000, 14500), 0, vec![smd("1", -1600, 0, 1700, 1800, "+230V"), smd("2", 1600, 0, 1700, 1800, "SENSE")]),
            fp("R1206", "R2", "R_1206", (22000, 19500), 0, vec![smd("1", -1600, 0, 1700, 1800, "MAINS_N"), smd("2", 1600, 0, 1700, 1800, "GND")]),
            fp("C0805", "C1", "C_0805", (30000, 17000), 0, vec![smd("1", -1000, 0, 1000, 1300, "SENSE"), smd("2", 1000, 0, 1000, 1300, "GND")]),
            fp("Header2", "J2", "HDR2", (44000, 15730), 0, vec![tht("1", 0, 0, 1700, 1000, "SENSE"), tht("2", 0, 2540, 1700, 1000, "GND")]),
        ],
        gnd_layers: &["F.Cu", "B.Cu"],
        expected_pre: 6,
        expected_after: 4,
    }
}

fn mixed_board() -> Spec {
    let u1 = soic_pads(1905, ["/SPI_CLK", "/AIN0", "", "GND", "", "", "", "+3V3"]);
    let u2 = soic_pads(1905, ["/CLK", "", "", "GND", "", "", "", "+3V3"]);
    Spec {
        name: "synth_mixed_analog",
        w: 60000,
        h: 40000,
        copper: 2,
        nets: vec!["/AIN0", "/CLK", "/SPI_CLK", "GND", "+3V3"],
        footprints: vec![
            fp("TestPoint", "J1", "TP", (6000, 20000), 0, vec![smd("1", 0, 0, 1500, 400, "/AIN0")]),
            fp("TestPoint", "J1b", "TP", (6000, 20500), 0, vec![smd("1", 0, 0, 500, 300, "/CLK")]),
            fp("SOIC8", "U1", "SOIC8", (44000, 20000), 0, u1),
            fp("CrystalOsc", "Y1", "OSC", (6000, 30000), 0, vec![
                smd("1", -1100, -950, 1400, 1000, ""),
                smd("2", 1100, -950, 1400, 1000, "GND"),
                smd("3", -1100, 950, 1400, 1000, "/CLK"),
                smd("4", 1100, 950, 1400, 1000, "+3V3"),
            ]),
            fp("SOIC8", "U2", "SOIC8", (44000, 30000), 0, u2),
            fp("TestPoint", "TP1", "TP", (41200, 20000), 0, vec![smd("1", 0, 0, 500, 300, "/AIN0")]),
            fp("TestPoint", "U1b", "TP", (41000, 20500), 0, vec![smd("1", 0, 0, 300, 300, "/CLK")]),
        ],
        gnd_layers: &["F.Cu"],
        expected_pre: 9,
        expected_after: 7,
    }
}

fn flipped_board(u2_rot: i64) -> Spec {
    let nets: Vec<&'static str> = (0..8).map(|i| Box::leak(format!("/D{i}").into_boxed_str()) as &'static str).chain(std::iter::once("GND")).collect();
    Spec {
        name: "synth_flipped_ic",
        w: 60000,
        h: 30000,
        copper: 2,
        nets,
        footprints: vec![
            fp("SOIC16", "U1", "SOIC16", (14000, 15000), 0, soic_pads(1905, ["/D0", "/D1", "/D2", "/D3", "/D4", "/D5", "/D6", "/D7", "GND", "GND", "GND", "GND", "GND", "GND", "GND", "GND"])),
            fp("SOIC16", "U2", "SOIC16", (46000, 15000), u2_rot, soic_pads(1905, ["/D0", "/D1", "/D2", "/D3", "/D4", "/D5", "/D6", "/D7", "GND", "GND", "GND", "GND", "GND", "GND", "GND", "GND"])),
        ],
        gnd_layers: &["F.Cu"],
        expected_pre: 23,
        expected_after: 8,
    }
}

fn planar_board() -> Spec {
    Spec {
        name: "synth_1l_planar",
        w: 40000,
        h: 20000,
        copper: 1,
        nets: vec!["A", "B", "C", "D"],
        footprints: vec![
            fp("Header2", "J1", "HDR2", (5000, 5000), 0, vec![tht("1", 0, 0, 1700, 1000, "A"), tht("2", 0, 10000, 1700, 1000, "B")]),
            fp("Axial", "R1", "R_AX", (15000, 5000), 0, vec![tht("1", 0, 0, 1800, 800, "A"), tht("2", 6000, 0, 1800, 800, "C")]),
            fp("Axial", "R2", "R_AX", (15000, 15000), 0, vec![tht("1", 0, 0, 1800, 800, "B"), tht("2", 6000, 0, 1800, 800, "D")]),
            fp("Header2", "J2", "HDR2", (35000, 5000), 0, vec![tht("1", 0, 0, 1700, 1000, "C"), tht("2", 0, 10000, 1700, 1000, "D")]),
        ],
        gnd_layers: &[],
        expected_pre: 4,
        expected_after: 4,
    }
}

fn so8_board() -> Spec {
    let mut pads = soic_pads(2100, ["/S1", "/S2", "/S3", "/S4", "/S5", "/S6", "/S7", "/S8"]);
    pads.push(smd("9", 0, 0, 2400, 3100, "GND"));
    let mut footprints = vec![fp("SOIC8EP", "U1", "SOIC8EP", (15000, 10000), 0, pads)];
    let signals: [&'static str; 8] = ["/S1", "/S2", "/S3", "/S4", "/S5", "/S6", "/S7", "/S8"];
    for (k, net) in signals.iter().enumerate() {
        footprints.push(fp("TestPoint", &format!("TP{}", k + 1), "TP", (3000, 4000 + 1000 * k as i64), 0, vec![smd("1", 0, 0, 1200, 800, net)]));
    }
    Spec {
        name: "synth_so8_powerpad",
        w: 30000,
        h: 20000,
        copper: 2,
        nets: vec!["/S1", "/S2", "/S3", "/S4", "/S5", "/S6", "/S7", "/S8", "GND"],
        footprints,
        gnd_layers: &["F.Cu"],
        expected_pre: 8,
        expected_after: 8,
    }
}

fn bga_board() -> Spec {
    let rows = ['A', 'B', 'C', 'D'];
    let mut balls: Vec<PadSpec> = Vec::new();
    let outer_order: [(usize, usize); 12] = [(0, 0), (0, 1), (0, 2), (0, 3), (3, 0), (3, 1), (3, 2), (3, 3), (1, 0), (2, 0), (1, 3), (2, 3)];
    let ball_name = |r: usize, c: usize| format!("{}{}", rows[r], c + 1);
    let mut net_of: std::collections::HashMap<(usize, usize), String> = std::collections::HashMap::new();
    for (i, &(r, c)) in outer_order.iter().enumerate() {
        net_of.insert((r, c), format!("/O{}", i + 1));
    }
    for (i, &(r, c)) in [(1usize, 1usize), (1, 2), (2, 1), (2, 2)].iter().enumerate() {
        net_of.insert((r, c), format!("/I{}", i + 1));
    }
    let mut nets: Vec<&'static str> = (1..=12).map(|i| Box::leak(format!("/O{i}").into_boxed_str()) as &'static str).collect();
    nets.extend((1..=4).map(|i| Box::leak(format!("/I{i}").into_boxed_str()) as &'static str));
    for r in 0..4 {
        for c in 0..4 {
            let net: &'static str = Box::leak(net_of[&(r, c)].clone().into_boxed_str());
            balls.push(PadSpec { number: ball_name(r, c), dx: -1500 + 1000 * c as i64, dy: -1500 + 1000 * r as i64, shape: "circle", w: 500, h: 500, drill: None, thru: false, net, bga: true });
        }
    }
    let mut footprints = vec![fp("BGA16", "U1", "BGA16", (20000, 15000), 0, balls)];
    let tp = |reference: String, at: (i64, i64), net: &'static str| fp("TestPoint", &reference, "TP", at, 0, vec![smd("1", 0, 0, 1200, 1200, net)]);
    footprints.push(tp("TP_L1".into(), (5000, 12750), "/O1"));
    footprints.push(tp("TP_L2".into(), (5000, 14250), "/O9"));
    footprints.push(tp("TP_L3".into(), (5000, 15750), "/O10"));
    footprints.push(tp("TP_L4".into(), (5000, 17250), "/O5"));
    footprints.push(tp("TP_R1".into(), (35000, 12750), "/O4"));
    footprints.push(tp("TP_R2".into(), (35000, 14250), "/O11"));
    footprints.push(tp("TP_R3".into(), (35000, 15750), "/O12"));
    footprints.push(tp("TP_R4".into(), (35000, 17250), "/O8"));
    footprints.push(tp("TP_T1".into(), (19250, 5000), "/O2"));
    footprints.push(tp("TP_T2".into(), (20750, 5000), "/O3"));
    footprints.push(tp("TP_B1".into(), (19250, 25000), "/O6"));
    footprints.push(tp("TP_B2".into(), (20750, 25000), "/O7"));
    for (k, net) in ["/I1", "/I2", "/I3", "/I4"].iter().enumerate() {
        footprints.push(tp(format!("TP_I{}", k + 1), (3000, 12000 + 2000 * k as i64), net));
    }
    Spec { name: "synth_bga16", w: 40000, h: 30000, copper: 2, nets, footprints, gnd_layers: &[], expected_pre: 16, expected_after: 16 }
}

fn boards() -> Vec<Spec> {
    vec![hv_board(), mixed_board(), flipped_board(180), planar_board(), so8_board(), bga_board()]
}

fn pad_text(pad: &PadSpec, ids: &mut Ids) -> String {
    let kind = if pad.thru { "thru_hole" } else { "smd" };
    let layers = if pad.thru { "\"*.Cu\" \"*.Mask\"" } else { "\"F.Cu\"" };
    let drill = pad.drill.map_or_else(String::new, |d| format!(" (drill {})", m(d)));
    let prop = if pad.bga { " (property pad_prop_bga)" } else { "" };
    let net = if pad.net.is_empty() { String::new() } else { format!(" (net \"{}\")", pad.net) };
    format!(
        "(pad \"{}\" {kind} {} (at {} {}) (size {} {}){drill} (layers {layers}){net} (pintype \"passive\"){prop} (uuid \"{}\"))",
        pad.number,
        pad.shape,
        m(pad.dx),
        m(pad.dy),
        m(pad.w),
        m(pad.h),
        ids.next()
    )
}

fn fp_text(f: &FpSpec, ids: &mut Ids) -> String {
    let at = if f.rot == 0 { format!("{} {}", m(f.at.0), m(f.at.1)) } else { format!("{} {} {}", m(f.at.0), m(f.at.1), f.rot) };
    let ref_id = ids.next();
    let val_id = ids.next();
    let fp_id = ids.next();
    let pads: Vec<String> = f.pads.iter().map(|pad| pad_text(pad, ids)).collect();
    format!(
        "(footprint \"{}\" (layer \"F.Cu\") (uuid \"{fp_id}\") (at {at}) (property \"Reference\" \"{}\" (at 0 0 0) (layer \"F.SilkS\") (hide yes) (uuid \"{ref_id}\") (effects (font (size 1 1) (thickness 0.15)))) (property \"Value\" \"{}\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"{val_id}\") (effects (font (size 1 1) (thickness 0.15)))) {})",
        f.lib,
        f.reference,
        f.value,
        pads.join(" ")
    )
}

fn build_text(spec: &Spec) -> String {
    let mut board = Board::default();
    if spec.copper == 1 {
        use kelvin_engine::pcb::layer::{F_CU, F_MASK, F_PASTE, F_SILKS};
        use kelvin_engine::pcb::setup::{DielectricPrms, Stackup, StackupItem, StackupItemType};
        let item = |item_type: StackupItemType, layer: kelvin_engine::pcb::layer::PcbLayerId, type_name: &str, thickness: i32, color: &str| StackupItem {
            item_type,
            layer,
            dielectric_layer_id: 0,
            type_name: type_name.to_string(),
            sublayers: vec![DielectricPrms { thickness, color: color.to_string(), ..DielectricPrms::default() }],
        };
        board.design.has_stackup = true;
        board.design.stackup = Stackup {
            items: vec![
                item(StackupItemType::Silkscreen, F_SILKS, "Top Silk Screen", 0, "White"),
                item(StackupItemType::SolderPaste, F_PASTE, "Top Solder Paste", 0, ""),
                item(StackupItemType::SolderMask, F_MASK, "Top Solder Mask", 10000, "Green"),
                item(StackupItemType::Copper, F_CU, "copper", 35000, ""),
            ],
            ..Stackup::default()
        };
    }
    board.nets = std::iter::once(String::new()).chain(spec.nets.iter().map(std::string::ToString::to_string)).collect();
    let skeleton = kelvin_engine::pcb::write_board(&board);
    let end = skeleton.trim_end().rfind(')').expect("a board file ends with a parenthesis");
    let mut ids = Ids { board: spec.name, n: 0 };
    let mut items: Vec<String> = Vec::new();
    let corners = [(0, 0), (spec.w, 0), (spec.w, spec.h), (0, spec.h)];
    for i in 0..4 {
        let (x1, y1) = corners[i];
        let (x2, y2) = corners[(i + 1) % 4];
        items.push(format!("(gr_line (start {} {}) (end {} {}) (stroke (width 0.127) (type solid)) (layer \"Edge.Cuts\") (uuid \"{}\"))", m(x1), m(y1), m(x2), m(y2), ids.next()));
    }
    for f in &spec.footprints {
        items.push(fp_text(f, &mut ids));
    }
    if !spec.gnd_layers.is_empty() {
        for layer in spec.gnd_layers {
            items.push(format!(
                "(zone (net \"GND\") (net_name \"GND\") (layer \"{layer}\") (uuid \"{}\") (hatch edge 0.508) (connect_pads (clearance 0.15)) (min_thickness 0.15) (filled_areas_thickness no) (fill yes (thermal_gap 0.15) (thermal_bridge_width 0.2)) (polygon (pts (xy 0 0) (xy {} 0) (xy {} {}) (xy 0 {}))))",
                ids.next(),
                m(spec.w),
                m(spec.w),
                m(spec.h),
                m(spec.h)
            ));
        }
    }
    format!("{}\n{}\n)\n", &skeleton[..end], items.join("\n"))
}

fn project_text() -> String {
    let class = json!({
        "bus_width": 12,
        "clearance": 0.15,
        "diff_pair_gap": 0.15,
        "diff_pair_via_gap": 0.25,
        "diff_pair_width": 0.2,
        "line_style": 0,
        "microvia_diameter": 0.3,
        "microvia_drill": 0.1,
        "name": "Default",
        "pcb_color": "rgba(0, 0, 0, 0.000)",
        "priority": 2147483647,
        "schematic_color": "rgba(0, 0, 0, 0.000)",
        "track_width": 0.2,
        "via_diameter": 0.6,
        "via_drill": 0.3,
        "wire_width": 6
    });
    json!({
        "meta": { "filename": "", "version": 1 },
        "net_settings": {
            "classes": [class],
            "meta": { "version": 3 },
            "net_colors": null,
            "netclass_assignments": null,
            "netclass_patterns": []
        }
    })
    .to_string()
}

fn open_count(engine: &Engine) -> Result<usize, String> {
    engine
        .design()
        .connectivity()
        .map(|data| data.unconnected_count(false))
        .ok_or_else(|| "the engine built no connectivity".to_string())
}

fn write_board(spec: &Spec, out: &Path) -> Result<(usize, usize), String> {
    fs::create_dir_all(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    let board_path = out.join(format!("{}.kicad_pcb", spec.name));
    let pro_path = out.join(format!("{}.kicad_pro", spec.name));
    fs::write(&pro_path, project_text()).map_err(|e| format!("write {}: {e}", pro_path.display()))?;
    fs::write(&board_path, build_text(spec)).map_err(|e| format!("write {}: {e}", board_path.display()))?;
    let mut engine = Engine::open(&board_path).map_err(|e| format!("open {}: {e}", board_path.display()))?;
    let pre = open_count(&engine)?;
    if !spec.gnd_layers.is_empty() {
        engine
            .apply_batch(&[Call { command: "zone.fill".to_string(), args: json!({}) }])
            .map_err(|e| format!("zone.fill {}: {}", spec.name, e.error))?;
    }
    engine.save_board_copy(&board_path, false).map_err(|e| format!("save {}: {}", board_path.display(), e.error))?;
    let reopened = Engine::open(&board_path).map_err(|e| format!("reopen {}: {e}", board_path.display()))?;
    let after = open_count(&reopened)?;
    if pre != spec.expected_pre || after != spec.expected_after {
        let mut detail = String::new();
        if let Some(data) = reopened.design().connectivity() {
            let board = reopened.design().pcb();
            let mut edges: Vec<String> = data.unconnected_edges().iter().map(|edge| format!("{} {:?}->{:?}", board.nets.get(edge.net as usize).cloned().unwrap_or_default(), edge.source_pos, edge.target_pos)).collect();
            edges.sort();
            detail = format!(" edges: {}", edges.join("; "));
        }
        return Err(format!("{}: unconnected pre {pre} (want {}), after {after} (want {}){detail}", spec.name, spec.expected_pre, spec.expected_after));
    }
    Ok((pre, after))
}

fn drc_check(board_path: &Path, expected_open: usize) -> Result<String, String> {
    let report = board_path.with_extension("drc.json");
    let found = crate::route_bench::kicad_drc_report(board_path, &report, std::time::Duration::from_secs(300))?;
    let violations: Vec<String> = found["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"].as_str() != Some("unconnected_items"))
        .map(|item| {
            let items: Vec<String> = item["items"].as_array().into_iter().flatten().map(|part| format!("{} @ {},{}", part["description"].as_str().unwrap_or(""), part["pos"]["x"], part["pos"]["y"])).collect();
            format!("{}: {} [{}]", item["type"].as_str().unwrap_or("unknown"), item["description"].as_str().unwrap_or(""), items.join("; "))
        })
        .collect();
    let open = found["unconnected_items"].as_array().map_or(0, Vec::len);
    let _ = fs::remove_file(&report);
    let _ = fs::remove_file(board_path.with_extension("kicad_prl"));
    if !violations.is_empty() {
        return Err(format!("{}: {} DRC violations {violations:?}", board_path.display(), violations.len()));
    }
    if open != expected_open {
        return Err(format!("{}: {} unconnected items (want {expected_open})", board_path.display(), open));
    }
    Ok(format!("drc violations 0, unconnected {open}"))
}

pub fn run(args: &[&str]) -> ExitCode {
    match run_inner(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("router-fixtures: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run_inner(args: &[&str]) -> Result<(), String> {
    let mut out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/router");
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match *arg {
            "--out" => out = PathBuf::from(iter.next().ok_or("--out needs a directory")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let spacing = compute(&Iec60664Input {
        pollution_degree: PollutionDegree::Pd2,
        material_group: MaterialGroup::MgIIIa,
        insulation_type: InsulationType::Basic,
        field: Field::Inhomogeneous,
        altitude_m: 2000.0,
        transient_overvoltage_kv: 2.5,
        peak_voltage_kv: 0.325,
        rms_voltage_v: 250.0,
        pcb_material: false,
    });
    let creepage = spacing.creepage_mm.ok_or("the spacing function gave no creepage")?;
    if (creepage - 2.5).abs() > 1e-9 {
        return Err(format!("creepage at 250 V PD2 IIIa basic is {creepage} mm, want 2.5"));
    }
    let volts = kelvin_engine::ax::review::volts_of("+230V");
    if volts != Some(230.0) {
        return Err(format!("volts_of of +230V is {volts:?}, want 230"));
    }
    println!("synth_hv_creepage spacing: creepage {creepage} mm, clearance {:?} mm at 250 V PD2 IIIa basic", spacing.clearance_mm);
    for spec in boards() {
        let (pre, after) = write_board(&spec, &out)?;
        let board_path = out.join(format!("{}.kicad_pcb", spec.name));
        let drc = drc_check(&board_path, after)?;
        println!("{}: unconnected pre {pre}, after {after}; {drc}", spec.name);
    }
    Ok(())
}
