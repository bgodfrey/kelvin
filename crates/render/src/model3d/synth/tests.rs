use std::fmt::Write as _;
use std::fs;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::s3d_model::S3dModel;
use kelvin_engine::pcb::parse_board;

use super::mesh::{cross, dot, sub};
use super::{is_missing, stand_in, synthesize, Package, Synthesized};

type Pads<'a> = &'a [(&'a str, f32, f32, f32, f32, f32)];

pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("kelvin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn footprint(name: &str, reference: &str, value: &str, flipped: bool, angle: f32, pads: Pads, body: (f32, f32), extra: &str) -> String {
    let side = if flipped { "B" } else { "F" };
    let mirror = if flipped { -1.0 } else { 1.0 };
    let mut text = format!("(footprint \"lib:{name}\" (layer \"{side}.Cu\") (at 100 100 {angle})\n");
    for (key, content) in [("Reference", reference), ("Value", value)] {
        let _ = writeln!(text, "(property \"{key}\" \"{content}\" (at 0 0 0) (layer \"{side}.Fab\") (effects (font (size 1 1) (thickness 0.15))))");
    }
    let (w, h) = (body.0 / 2.0, body.1 / 2.0);
    let _ = writeln!(text, "(fp_rect (start {} {}) (end {w} {h}) (stroke (width 0.1) (type solid)) (fill no) (layer \"{side}.Fab\"))", -w, -h);
    for &(number, x, y, width, height, drill) in pads {
        let y = y * mirror;
        if drill > 0.0 {
            let _ = writeln!(text, "(pad \"{number}\" thru_hole circle (at {x} {y} {angle}) (size {width} {height}) (drill {drill}) (layers \"*.Cu\" \"*.Mask\"))");
        } else {
            let _ = writeln!(text, "(pad \"{number}\" smd rect (at {x} {y} {angle}) (size {width} {height}) (layers \"{side}.Cu\" \"{side}.Mask\" \"{side}.Paste\"))");
        }
    }
    text.push_str(extra);
    text.push_str(")\n");
    text
}

fn board(footprints: &[String]) -> Board {
    let layers = "(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (13 \"F.Paste\" user) (15 \"B.Paste\" user) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user) (35 \"F.Fab\" user) (33 \"B.Fab\" user) (31 \"F.CrtYd\" user))";
    let text = format!("(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n(general (thickness 1.6))\n{layers}\n{})\n", footprints.concat());
    parse_board(&text).expect("the test board parses")
}

fn only(text: String) -> Synthesized {
    let board = board(&[text]);
    synthesize(&board, &board.footprints[0]).expect("a part is synthesized")
}

fn bounds(model: &S3dModel) -> ([f32; 3], [f32; 3]) {
    model.meshes.iter().flat_map(|mesh| &mesh.positions).fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), p| (std::array::from_fn(|i| low[i].min(p[i])), std::array::from_fn(|i| high[i].max(p[i]))))
}

fn assert_normals_follow_winding(model: &S3dModel) {
    for mesh in &model.meshes {
        for triangle in mesh.face_idx.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.positions[triangle[i] as usize]);
            let face = cross(sub(b, a), sub(c, a));
            for &index in triangle {
                assert!(dot(face, mesh.normals[index as usize]) > 0.0, "a normal faces against its triangle");
            }
        }
    }
}

const CHIP: Pads = &[("1", -0.825, 0.0, 0.8, 0.95, 0.0), ("2", 0.825, 0.0, 0.8, 0.95, 0.0)];
const SOT23: Pads = &[("1", -0.9375, -0.95, 1.475, 0.6, 0.0), ("2", -0.9375, 0.95, 1.475, 0.6, 0.0), ("3", 0.9375, 0.0, 1.475, 0.6, 0.0)];
const AXIAL: Pads = &[("1", 0.0, 0.0, 1.6, 1.6, 0.8), ("2", 10.16, 0.0, 1.6, 1.6, 0.8)];

#[test]
fn a_chip_resistor_has_its_metric_size_and_sits_on_the_board() {
    let part = only(footprint("R_0603_1608Metric", "R1", "10k", false, 0.0, CHIP, (1.6, 0.8), ""));
    assert_eq!(part.package.label(), "chip resistor");
    let (low, high) = bounds(&part.model);
    assert!((high[0] - low[0] - 1.6).abs() < 0.1, "length {}", high[0] - low[0]);
    assert!((high[1] - low[1] - 0.8).abs() < 0.1, "width {}", high[1] - low[1]);
    assert!(low[2] >= -0.001 && high[2] > 0.35 && high[2] < 0.65, "height {low:?} {high:?}");
    assert_normals_follow_winding(&part.model);
}

#[test]
fn the_back_side_and_the_rotation_do_not_change_the_part() {
    let front = only(footprint("SOT-23", "Q1", "BSS138", false, 0.0, SOT23, (1.3, 2.9), ""));
    let (low, high) = bounds(&front.model);
    for (flipped, angle) in [(false, 90.0), (true, 0.0), (true, 135.0)] {
        let other = only(footprint("SOT-23", "Q1", "BSS138", flipped, angle, SOT23, (1.3, 2.9), ""));
        let (other_low, other_high) = bounds(&other.model);
        for i in 0..3 {
            assert!((low[i] - other_low[i]).abs() < 0.02 && (high[i] - other_high[i]).abs() < 0.02, "flipped {flipped} angle {angle}: {low:?} {high:?} against {other_low:?} {other_high:?}");
        }
        assert_normals_follow_winding(&other.model);
    }
}


#[test]
fn through_hole_leads_pass_the_board_at_their_pads() {
    let part = only(footprint("R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal", "R2", "4k7", false, 0.0, AXIAL, (6.3, 2.5), ""));
    let (low, high) = bounds(&part.model);
    assert!(low[2] < -2.5, "the leads stop at {}", low[2]);
    assert!(high[2] > 2.0 && high[2] < 3.2);
    assert!(low[0] > -0.5 && high[0] < 10.66);
    assert_normals_follow_winding(&part.model);
}

#[test]
fn every_package_builds_closed_normals() {
    let two = |name: &str, reference: &str, pads: Pads, body: (f32, f32)| {
        let part = only(footprint(name, reference, "100n", false, 0.0, pads, body, ""));
        assert_normals_follow_winding(&part.model);
        part.package
    };
    assert_eq!(two("D_SOD-123", "D1", &[("1", -1.65, 0.0, 0.9, 1.2, 0.0), ("2", 1.65, 0.0, 0.9, 1.2, 0.0)], (2.8, 1.8)), Package::Diode);
    assert_eq!(two("CP_Radial_D8.0mm_P3.50mm", "C1", &[("1", 0.0, 0.0, 1.6, 1.6, 0.8), ("2", 3.5, 0.0, 1.6, 1.6, 0.8)], (8.0, 8.0)), Package::Electrolytic);
    assert_eq!(two("Crystal_SMD_3225-4Pin_3.2x2.5mm", "Y1", &[("1", -1.1, 0.85, 1.4, 1.2, 0.0), ("2", 1.1, 0.85, 1.4, 1.2, 0.0)], (3.2, 2.5)), Package::SurfaceCrystal);
    assert_eq!(two("PinHeader_1x02_P2.54mm_Vertical", "J1", &[("1", 0.0, 0.0, 1.7, 1.7, 1.0), ("2", 0.0, 2.54, 1.7, 1.7, 1.0)], (2.54, 5.08)), Package::PinHeader);
    assert_eq!(two("PinHeader_1x02_P2.54mm_Horizontal", "J2", &[("1", 0.0, 0.0, 1.7, 1.7, 1.0), ("2", 0.0, 2.54, 1.7, 1.7, 1.0)], (2.54, 5.08)), Package::PinHeader);
    assert_eq!(two("TO-92_Inline", "Q2", &[("1", 0.0, 0.0, 1.05, 1.5, 0.75), ("2", 1.27, 0.0, 1.05, 1.5, 0.75)], (4.8, 3.6)), Package::To92);
    assert_eq!(two("Unknown_Widget", "X1", CHIP, (3.0, 2.0)), Package::Block);
}

#[test]
fn an_imported_footprint_without_outlines_takes_its_dimensions_from_the_name() {
    let text = footprint("BAT-SMD_L12.0-W6.0-H4.0", "BAT1", "cell", false, 0.0, &[("1", -7.0, 0.0, 2.0, 3.0, 0.0), ("2", 7.0, 0.0, 2.0, 3.0, 0.0)], (1.0, 1.0), "(model \"gone.wrl\")\n").replace("F.Fab\"))\n(pad", "F.SilkS\"))\n(pad");
    let part = only(text);
    let (low, high) = bounds(&part.model);
    assert!((high[2] - 4.0).abs() < 0.1 && (high[0] - low[0] - 16.0).abs() < 2.5 && (high[1] - low[1] - 6.0).abs() < 0.5, "{low:?} {high:?}");
}

#[test]
fn a_plug_etched_into_the_board_edge_gets_no_body() {
    let text = footprint("USB_A_PCB_traces", "J1", "USB", false, 0.0, CHIP, (3.0, 2.0), "").replace(" \"F.Paste\"))", "))");
    let board = board(&[text]);
    assert!(synthesize(&board, &board.footprints[0]).is_none());
}

#[test]
fn a_single_right_angle_pin_runs_where_the_fab_outline_goes() {
    let pin: Pads = &[("1", 0.0, 0.0, 1.7, 1.7, 1.0)];
    let part = only(footprint("PinHeader_1x01_P2.54mm_Horizontal", "J1", "Conn", false, 0.0, pin, (3.0, 2.54), "(fp_line (start 4 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer \"F.Fab\"))\n"));
    let (low, high) = bounds(&part.model);
    assert!(high[0] > 9.0 && high[1] < 2.0 && low[1] > -2.0, "{low:?} {high:?}");
}

#[test]
fn holes_test_points_and_hidden_models_stay_empty() {
    let board = board(&[
        footprint("MountingHole_3.2mm_M3_Pad", "H1", "MountingHole", false, 0.0, &[("1", 0.0, 0.0, 6.0, 6.0, 3.2)], (6.0, 6.0), ""),
        footprint("TestPoint_Pad_D1.0mm", "TP1", "TestPoint", false, 0.0, &[("1", 0.0, 0.0, 1.0, 1.0, 0.0)], (1.0, 1.0), ""),
        footprint("R_0603_1608Metric", "R3", "1k", false, 0.0, CHIP, (1.6, 0.8), "(model \"gone.step\" (hide yes))\n"),
        footprint("R_0603_1608Metric", "R4", "1k", false, 0.0, CHIP, (1.6, 0.8), "(model \"gone.step\")\n"),
    ]);
    assert!(synthesize(&board, &board.footprints[0]).is_none());
    assert!(synthesize(&board, &board.footprints[1]).is_none());
    let dir = std::env::temp_dir();
    let mut cache = ModelCache::new(None, &dir);
    assert!(!is_missing(&board.footprints[2], "", &mut cache));
    assert!(is_missing(&board.footprints[3], "", &mut cache));
}

#[test]
fn a_written_stand_in_loads_as_the_same_solid() {
    let board = board(&[footprint("SOT-23", "Q1", "BSS138", false, 0.0, SOT23, (1.3, 2.9), "")]);
    let dir = scratch("synth");
    let mut cache = ModelCache::new(None, &dir);
    let (display, made) = stand_in::stand_ins_in(&dir, &board, &mut cache).expect("the stand-in is written");
    assert_eq!(made.len(), 1);
    assert_eq!(board.footprints[0].models.len(), 0);
    let filename = display.footprints[0].models[0].filename.clone();
    let loaded = cache.get_model(&filename, "").expect("the stand-in loads").clone();
    let original = synthesize(&board, &board.footprints[0]).expect("a part").model;
    let (low, high) = bounds(&original);
    let (loaded_low, loaded_high) = bounds(&loaded);
    for i in 0..3 {
        assert!((low[i] - loaded_low[i]).abs() < 0.001 && (high[i] - loaded_high[i]).abs() < 0.001);
    }
    let colours = |model: &S3dModel| model.meshes.iter().map(|mesh| model.materials[mesh.material_idx as usize].diffuse).collect::<Vec<_>>();
    assert_eq!(colours(&loaded), colours(&original));
    assert_normals_follow_winding(&loaded);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "release: Degenerate-geometry sweep over ~45 names x pads x bodies x flips asserting finite vertices"]
fn degenerate_geometry_of_every_package_name_builds_or_stays_empty() {
    let names = [
        "R_0402_1005Metric", "C_0805_2012Metric", "L_1210_3225Metric", "LED_0603_1608Metric", "D_SOD-123", "D_SMA", "SOT-23", "SOIC-8_3.9x4.9mm_P1.27mm", "TO-252-2", "QFN-32-1EP_5x5mm_P0.5mm", "BGA-100_10x10mm_P1mm",
        "DIP-8_W7.62mm", "DIP-8_W7.62mm_Socket", "PinHeader_2x05_P2.54mm_Vertical", "PinSocket_1x04_P2.54mm_Horizontal", "R_Axial_DIN0207", "CP_Radial_D8.0mm_P3.50mm", "CP_Elec_8x10", "C_Disc_D5.0mm_W2.5mm_P5.00mm",
        "C_Rect_L7.0mm_W2.5mm_P5.00mm", "LED_D5.0mm", "TO-92_Inline", "TO-220-3_Vertical", "Crystal_SMD_3225-4Pin", "Oscillator_SMD_5x3.2", "Crystal_HC49-U_Vertical", "L_12x12mm_H8mm", "SW_PUSH_6mm", "USB_C_Receptacle",
        "USB_Micro-B", "JST_XH_B4B", "Conn_FFC", "TerminalBlock_bornier-2", "Potentiometer_Bourns_3296W_Vertical", "DSUB-9_Socket_Horizontal", "BNC_Horizontal", "R_Array_SIP5", "SFP_cage", "textool_40", "BatteryHolder_MPD_BH-18650-PC2", "BatteryHolder_Keystone_1058_1x2032", "ESP32-WROOM-32", "Spacer_M3_H10mm", "Unknown_Widget",
    ];
    let pads: [Pads; 4] = [
        &[("1", 0.0, 0.0, 0.01, 0.01, 0.0), ("2", 0.0, 0.0, 0.01, 0.01, 0.0)],
        &[("1", 0.0, 0.0, 0.4, 0.4, 0.2), ("2", 0.05, 0.0, 0.4, 0.4, 0.2), ("3", 0.1, 0.0, 0.4, 0.4, 0.2), ("4", 0.1, 0.05, 0.4, 0.4, 0.2)],
        &[("1", -30.0, 0.0, 2.0, 0.1, 0.0), ("2", 30.0, 0.0, 0.1, 6.0, 0.0), ("", 0.0, 9.0, 1.0, 1.0, 0.6)],
        &[("1", 0.0, 0.0, 1.0, 1.0, 0.0)],
    ];
    for name in names {
        for set in pads {
            for body in [(0.02, 0.02), (0.2, 14.0), (3.0, 2.0)] {
                for flipped in [false, true] {
                    let board = board(&[footprint(name, "U1", "x", flipped, 37.0, set, body, "")]);
                    let Some(part) = synthesize(&board, &board.footprints[0]) else { continue };
                    assert!(part.model.meshes.iter().all(|mesh| mesh.positions.iter().chain(&mesh.normals).flatten().all(|value| value.is_finite())), "{name} {body:?} {set:?}");
                }
            }
        }
    }
}

const SOT23_6: Pads = &[("1", -1.1375, -0.95, 1.325, 0.6, 0.0), ("2", -1.1375, 0.0, 1.325, 0.6, 0.0), ("3", -1.1375, 0.95, 1.325, 0.6, 0.0), ("4", 1.1375, 0.95, 1.325, 0.6, 0.0), ("5", 1.1375, 0.0, 1.325, 0.6, 0.0), ("6", 1.1375, -0.95, 1.325, 0.6, 0.0)];
const TRANSFORMER: Pads = &[("1", -7.5, -5.0, 2.0, 2.0, 1.0), ("2", -7.5, 5.0, 2.0, 2.0, 1.0), ("3", 7.5, -5.0, 2.0, 2.0, 1.0), ("4", 7.5, 5.0, 2.0, 2.0, 1.0)];
const CAN: Pads = &[("1", -2.7, 0.0, 3.5, 1.6, 0.0), ("2", 2.7, 0.0, 3.5, 1.6, 0.0)];
const LED5: Pads = &[("1", -1.27, 0.0, 1.8, 1.8, 0.9), ("2", 1.27, 0.0, 1.8, 1.8, 0.9)];
const HEADER4: Pads = &[("1", 0.0, -3.81, 1.7, 1.7, 1.0), ("2", 0.0, -1.27, 1.7, 1.7, 1.0), ("3", 0.0, 1.27, 1.7, 1.7, 1.0), ("4", 0.0, 3.81, 1.7, 1.7, 1.0)];

#[test]
fn a_courtyard_barely_larger_than_its_own_margin_still_builds() {
    const SMALL: Pads = &[("1", 0.0, -0.25, 0.3, 0.3, 0.0), ("2", 0.0, 0.25, 0.3, 0.3, 0.0)];
    let courtyard = "(fp_rect (start -0.2505 -0.45) (end 0.2505 0.45) (stroke (width 0) (type solid)) (fill no) (layer \"F.CrtYd\"))\n";
    let part = only(footprint("IND_SMALL", "L1", "1u", false, 0.0, SMALL, (0.0, 0.0), courtyard));
    let (low, high) = bounds(&part.model);
    assert!(high[0] - low[0] > 0.2, "the body collapsed to {}", high[0] - low[0]);
    assert_normals_follow_winding(&part.model);
}

#[test]
fn a_plated_pad_without_a_drill_is_a_surface_pad() {
    let pads: String = [("1", -0.825), ("2", 0.825)]
        .iter()
        .map(|(number, x)| format!("(pad \"{number}\" thru_hole rect (at {x} 0) (size 0.8 0.95) (layers \"F.Cu\" \"F.Mask\"))\n"))
        .collect();
    let imported = only(footprint("IMPORTED", "R7", "10k", false, 0.0, &[], (1.6, 0.8), &pads));
    assert_eq!(imported.package.label(), "chip resistor");
    assert!(bounds(&imported.model).0[2] >= -0.001);
}

fn top(part: &Synthesized) -> f32 {
    bounds(&part.model).1[2]
}

#[test]
fn a_name_that_only_mentions_a_class_does_not_pick_it() {
    let protection = only(footprint("USBLC6-2SC6", "U1", "USBLC6-2SC6", false, 0.0, SOT23_6, (1.6, 2.9), ""));
    assert_ne!(protection.package, Package::Usb);
    assert!(top(&protection) < 1.8, "{} {}", protection.package.label(), top(&protection));
    let charger = only(footprint("Mini_USB_Charger_Module", "U2", "charger", false, 0.0, TRANSFORMER, (18.0, 14.0), ""));
    assert_eq!(charger.package, Package::Module);
    assert!(charger.height_estimated);
}

#[test]
fn a_can_a_lamp_and_a_header_keep_their_height_under_a_vendor_name() {
    let can = only(footprint("CAP_ELEC_6.3x7.7", "C1", "100u", false, 0.0, CAN, (6.6, 6.6), ""));
    assert_eq!(can.package, Package::SurfaceElectrolytic);
    assert!((top(&can) - 7.7).abs() < 0.4, "{}", top(&can));
    let lamp = only(footprint("LED_5mm_Red", "D1", "red", false, 0.0, LED5, (5.8, 5.8), ""));
    assert_eq!(lamp.package, Package::ThroughLed);
    assert!(top(&lamp) > 11.0 && lamp.height_estimated, "{}", top(&lamp));
    let header = only(footprint("Header_1x04_P2.54mm", "J1", "io", false, 0.0, HEADER4, (2.54, 10.16), ""));
    assert_eq!(header.package, Package::PinHeader);
    assert!((top(&header) - 8.54).abs() < 0.3 && !header.height_estimated, "{}", top(&header));
}

#[test]
fn a_nameless_diode_wider_than_its_pitch_stands_as_a_lamp() {
    let lamp = only(footprint("PART1", "D1", "x", false, 0.0, LED5, (5.0, 5.0), ""));
    assert_eq!(lamp.package, Package::ThroughLed);
    assert!(top(&lamp) > 8.0 && lamp.height_estimated, "{}", top(&lamp));
    let lying = only(footprint("PART2", "D2", "x", false, 0.0, AXIAL, (10.0, 2.7), ""));
    assert_eq!(lying.package.label(), "axial diode");
}

#[test]
fn the_oldest_stand_ins_leave_a_full_cache_and_the_current_ones_stay() {
    let dir = scratch("synth-prune");
    let files: Vec<std::path::PathBuf> = ["synth_a.wrl", "synth_b.wrl", "synth_c.wrl", "notes.txt"].iter().map(|name| dir.join(name)).collect();
    for (age, file) in files.iter().enumerate() {
        fs::write(file, [0u8; 10]).expect("a file");
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000 + age as u64);
        fs::File::options().append(true).open(file).and_then(|file| file.set_modified(time)).expect("a time");
    }
    stand_in::prune(&dir, &[&files[0]].into_iter().collect(), 20).expect("the cache is pruned");
    assert_eq!(files.iter().map(|file| file.exists()).collect::<Vec<_>>(), [true, false, true, true]);
    let _ = fs::remove_dir_all(&dir);
}

fn corpus_boards(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            corpus_boards(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "kicad_pcb") {
            found.push(path);
        }
    }
}

#[test]
#[ignore = "release: reads the whole corpus under KELVIN_REF"]
fn every_corpus_footprint_synthesizes_a_finite_part_near_its_footprint() {
    let root = std::path::PathBuf::from(std::env::var_os("KELVIN_REF").expect("KELVIN_REF names the corpus"));
    let mut boards = Vec::new();
    corpus_boards(&root.join("kicad").join("demos"), &mut boards);
    corpus_boards(&root.join("kicad").join("qa").join("data"), &mut boards);
    boards.sort();
    let mut seen = std::collections::BTreeSet::new();
    let (mut parts, mut empty) = (0usize, 0usize);
    let mut failures = Vec::new();
    let mut strays = Vec::new();
    let mut packages: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut guessed: std::collections::BTreeMap<&str, Vec<String>> = std::collections::BTreeMap::new();
    let mut estimated = 0usize;
    for path in boards {
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let Ok(Ok(board)) = std::panic::catch_unwind(|| parse_board(&text)) else { continue };
        for footprint in &board.footprints {
            if !seen.insert(format!("{}:{}", footprint.fpid.item, footprint.pads.len())) {
                continue;
            }
            let who = format!("{} {} in {}", footprint.reference(), footprint.fpid.item, path.strip_prefix(&root).unwrap_or(&path).display());
            let Ok(made) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| synthesize(&board, footprint))) else {
                failures.push(format!("panic: {who}"));
                continue;
            };
            let Some(part) = made else {
                empty += 1;
                continue;
            };
            parts += 1;
            *packages.entry(part.package.label()).or_default() += 1;
            estimated += usize::from(part.height_estimated);
            if !part.model.meshes.iter().all(|mesh| mesh.positions.iter().chain(&mesh.normals).flatten().all(|value| value.is_finite())) {
                failures.push(format!("not finite: {who}"));
                continue;
            }
            let local = super::local::analyze(&board, footprint, 1.6);
            if part.package == Package::Block || super::classify::classify(&local, &super::name_hints(footprint)).basis == super::classify::Basis::Geometry {
                guessed.entry(part.package.label()).or_default().push(format!("{} {}", footprint.reference(), footprint.fpid.item));
            }
            let (low, high) = bounds(&part.model);
            let outline = local.pads.iter().map(|pad| pad.area).chain(local.fab).chain(local.courtyard).reduce(super::local::Rect::union);
            let Some(outline) = outline else { continue };
            let allowed = outline.inflated(2.0 + 0.2 * outline.width().max(outline.height()));
            let over = (allowed.min[0] - low[0]).max(allowed.min[1] - low[1]).max(high[0] - allowed.max[0]).max(high[1] - allowed.max[1]);
            if over > 0.0 || high[2] > 45.0 || high[2] - low[2] < 0.05 {
                strays.push(format!("{} {over:.1} mm out, z {:.1}..{:.1}, outline {:.1} x {:.1}: {who}", part.package.label(), low[2], high[2], outline.width(), outline.height()));
            }
        }
    }
    println!("{parts} parts, {empty} footprints without a body, {} strays", strays.len());
    println!("{packages:?}");
    println!("{estimated} with an estimated height");
    for (label, names) in &guessed {
        println!("guessed {label}: {} such as {}", names.len(), names.iter().step_by(names.len().div_ceil(8)).cloned().collect::<Vec<_>>().join("; "));
    }
    for line in strays.iter().take(60) {
        println!("stray: {line}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
