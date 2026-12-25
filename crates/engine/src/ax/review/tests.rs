use std::path::{Path, PathBuf};

use super::rails::{ground_named, volts_of};
use super::signals::{Interface, interface_of};

#[test]
fn rails_are_named_by_their_voltage_and_ground_only_by_its_words() {
    assert_eq!(volts_of("+3V3"), Some(3.3));
    assert_eq!(volts_of("+3.3V"), Some(3.3));
    assert_eq!(volts_of("VCC_1V8"), Some(1.8));
    assert_eq!(volts_of("-12V"), Some(-12.0));
    assert_eq!(volts_of("LED2VIN"), None);
    assert_eq!(volts_of("/xilinx/+3,3V_OUT"), Some(3.3));
    for ground in ["GND", "GNDA", "/power/AGND", "VSS", "0V", "Earth"] {
        assert!(ground_named(ground), "{ground}");
    }
    for rail in ["+10V", "+20V", "-10V", "VCC_30V", "/VPP_ON", "/power-supply-3/5VPG"] {
        assert!(!ground_named(rail), "{rail}");
    }
}

#[test]
fn pair_limits_follow_the_interface() {
    assert_eq!(interface_of("/CM5/USB2P.D_P"), Interface::Usb2);
    assert_eq!(interface_of("/U2D+"), Interface::Usb2);
    assert_eq!(interface_of("/PCIE_TX0_P"), Interface::Serial);
    assert_eq!(interface_of("/DDR/DQS0_P"), Interface::Ddr);
    assert_eq!(interface_of("RS485_DATA0_P"), Interface::Unknown);
    assert_eq!(interface_of("/ETH_PI.TRD0_P"), Interface::Unknown);
    assert_eq!(interface_of("/USB DP Alt mode/USBC1_SBU_P"), Interface::Unknown);
    assert_eq!(interface_of("DP_LANE0_P"), Interface::Unknown);
    for lane in ["/USB DP Alt mode/USBC1_TX1_P", "/USB DP Alt mode/USBC1_RX1_P", "/USB DP Alt mode/USBC1_CONN_TX1_P", "/USB DP Alt mode/USBSS1_TX_C_P"] {
        assert_eq!(interface_of(lane), Interface::Serial, "{lane}");
    }
    assert_eq!(interface_of("/USB/D_P"), Interface::Usb2);
}

const PIC_FAR: [&str; 5] = ["U1.8, C6", "U2.14, C1", "U4.5, C1", "U5.14, C6", "U6.1, C6"];

fn copied(project: &str, test: &str) -> PathBuf {
    let source = crate::test_ref::reference(&format!("kicad/demos/{project}"));
    let dir = crate::test_ref::scratch(&format!("review-{test}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    dir
}

fn reviewed_at(dir: &Path) -> super::Review {
    let project = std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "kicad_pro")).expect("a project file");
    let engine = crate::core::Engine::open(&project).unwrap();
    engine.ax().review(&super::ReviewArgs { checks: None, per_rule: Some(usize::MAX), pin: None, area: None, from: None }).unwrap()
}

fn reviewed(project: &str, test: &str) -> super::Review {
    let dir = copied(project, test);
    let review = reviewed_at(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    review
}

fn items_of<'a>(review: &'a super::Review, check: &str) -> Vec<&'a str> {
    review.all.iter().filter(|finding| finding.check == check).map(|finding| finding.label.as_str()).collect()
}

fn move_footprint(dir: &Path, reference: &str, dx: f64, dy: f64) {
    let board = dir.join("pic_programmer.kicad_pcb");
    let text = std::fs::read_to_string(&board).unwrap();
    let anchor = format!("(property \"Reference\" \"{reference}\"");
    let at = text.find(&anchor).unwrap_or_else(|| panic!("no footprint {reference}"));
    let open = text[..at].rfind("(at ").expect("the footprint position");
    let rest = &text[open + 4..];
    let x_end = rest.find(' ').expect("the position x");
    let xs = &rest[..x_end];
    let after_x = &rest[x_end + 1..];
    let y_end = after_x.find(|c: char| c == ' ' || c == ')').expect("the position y");
    let ys = &after_x[..y_end];
    let x: f64 = xs.parse().unwrap();
    let y: f64 = ys.parse().unwrap();
    let ys_start = open + 4 + x_end + 1;
    std::fs::write(&board, format!("{}{}{}", &text[..open + 4], format!("{} {}", x + dx, y + dy), &text[ys_start + ys.len()..])).unwrap();
}

fn far_decoupling(review: &super::Review) -> (Vec<String>, Vec<String>, String) {
    review
        .all
        .iter()
        .find(|finding| finding.check == "decoupling" && finding.what.contains("no capacitor within") && finding.label.split(", ").count() == 2)
        .map(|finding| (finding.refs.clone(), finding.nets.clone(), finding.label.clone()))
        .expect("a far decoupling finding with one pin")
}

#[test]
#[ignore = "release: Decoupling findings over two corpus boards with exact far-chip lists; board loads dominate"]
fn only_active_parts_with_power_pins_need_decoupling() {
    let pic = reviewed("pic_programmer", "pic");
    let mut far = items_of(&pic, "decoupling");
    far.sort_unstable();
    assert_eq!(far, PIC_FAR, "U1, U5 and U6 are chips in DIP socket footprints of Package_DIP");
    let video = reviewed("video", "video");
    let decoupling = items_of(&video, "decoupling");
    assert!(!decoupling.iter().any(|items| ["U12", "U13", "U14", "U15", "U16", "U17", "U18", "U19", "BUS1"].iter().any(|socket| items.starts_with(&format!("{socket}.")))), "SIMM sockets and the PCI edge are no chips: {decoupling:?}");
    assert!(!video.all.iter().any(|finding| finding.label.contains("CV1") && finding.what.contains("driver")), "a trimmer capacitor is no crystal driver");
    let x3: Vec<&str> = video.all.iter().filter(|finding| finding.check == "crystal" && finding.label.starts_with("X3")).map(|finding| finding.label.as_str()).collect();
    assert!(x3.iter().all(|items| items.starts_with("X3, U20")), "{x3:?}");
}

#[test]
#[ignore = "release: Crystal loop area, sense-pair and USB skew thresholds over three corpus boards"]
fn a_crystal_loop_is_advisory_and_a_usb2_skew_under_50_mil_passes() {
    let coldfire = reviewed("kit-dev-coldfire-xilinx_5213", "coldfire");
    let crystal = coldfire.all.iter().find(|finding| finding.check == "crystal").expect("the Y101 loop is reported");
    assert!(crystal.severity == super::Severity::Advisory && crystal.label.starts_with("Y101, U102") && crystal.what.contains("679.6 mm2"), "{crystal:?}");
    let openair = reviewed("openair-max", "openair");
    assert!(!openair.all.iter().any(|finding| finding.label.contains("SRP")), "a current-sense P/N pair is not routed side by side");
    assert!(!openair.all.iter().any(|finding| finding.check == "decoupling" && finding.label.starts_with("U7.")), "U7's easyeda2kicad symbol declares no power_in pin, so it is not checked");
    let stickhub = reviewed("stickhub", "stickhub");
    assert!(!stickhub.all.iter().any(|finding| finding.check == "pairs" && finding.label.contains("U2D")), "USB 2.0 D+/D- at 1.13 mm skew is under TI's 50 mil");
}

#[test]
fn a_pin_at_a_quarter_inch_passes() {
    let sonde = reviewed("sonde xilinx", "sonde");
    let far = items_of(&sonde, "decoupling");
    assert!(!far.iter().any(|items| items.starts_with("U1.")), "U1.14 is 6.35 mm from C1, the cited quarter inch: {far:?}");
    assert!(far.iter().any(|items| items.starts_with("U2.14")), "{far:?}");
}

#[test]
#[ignore = "release: Mechanical pads excluded from thermal, feed and pair findings on a corpus board"]
fn mechanical_pads_and_test_points_are_neither_leads_nor_feeds() {
    let jetson = reviewed("jetson-agx-thor-baseboard", "jetson");
    let thermal = items_of(&jetson, "thermal");
    assert!(!thermal.iter().any(|items| items.contains("H5.1") || items.contains(".SH") || items.contains(".MP")), "{thermal:?}");
    assert!(!jetson.rails.iter().any(|rail| rail.fed_by.starts_with("TP")), "{:?}", jetson.rails);
    assert!(!jetson.all.iter().any(|finding| finding.check == "pairs" && finding.label.contains("SBU") && finding.severity == super::Severity::Warning), "a USB-C sideband pair is no USB 2.0 pair");
}

#[test]
fn a_finding_keeps_its_id_after_an_unrelated_edit() {
    let dir = copied("pic_programmer", "stable-id");
    let before = reviewed_at(&dir);
    let (refs, _, label) = far_decoupling(&before);
    let id = before.all.iter().find(|finding| finding.refs == refs && finding.label == label).unwrap().id.clone();
    assert!(id.starts_with("F-") && id.len() == 6, "{id}");
    move_footprint(&dir, "R1", 5.0, 0.0);
    let after = reviewed_at(&dir);
    let kept = after.all.iter().find(|finding| finding.refs == refs && finding.label == label).unwrap_or_else(|| panic!("the finding is gone after moving R1: {:?}", after.all.iter().filter(|finding| finding.check == "decoupling").map(|finding| finding.label.clone()).collect::<Vec<_>>()));
    assert_eq!(kept.id, id);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_rubric_never_says_checked_for_an_area_without_a_check() {
    let dir = copied("pic_programmer", "rubric");
    let review = reviewed_at(&dir);
    assert_eq!(review.rubric.len(), 13, "{:?}", review.rubric.iter().map(|row| row.area).collect::<Vec<_>>());
    for row in &review.rubric {
        if row.state == "checked" {
            let check = review.checks.iter().find(|check| check.check == row.area).unwrap_or_else(|| panic!("the rubric says checked for {} but no check ran", row.area));
            assert!(check.looked_at > 0, "{} says checked with nothing looked at", row.area);
            assert_eq!(row.looked_at, Some(check.looked_at), "{}", row.area);
            assert_eq!(row.found, Some(check.found), "{}", row.area);
        }
    }
    let unchecked: Vec<&str> = review.rubric.iter().filter(|row| row.state == "not checked").map(|row| row.area).collect();
    assert_eq!(unchecked, ["impedance", "return paths", "creepage", "thermal vias under a hot part", "antenna keep-out", "silkscreen", "assembly"]);
    let project = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "kicad_pro")).expect("a project file");
    let engine = crate::core::Engine::open(&project).unwrap();
    let subset = engine.ax().review(&super::ReviewArgs { checks: Some(vec!["power".to_owned()]), per_rule: None, pin: None, area: None, from: None }).unwrap();
    let row = subset.rubric.iter().find(|row| row.area == "decoupling").unwrap();
    assert_eq!(row.state, "not checked");
    assert_eq!(row.why, Some("not requested this run"));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn strip_pin_types_and_tracks(board: &Path) {
    let text = std::fs::read_to_string(board).unwrap();
    let mut kept = String::new();
    let mut in_track = false;
    for line in text.lines() {
        in_track |= line == "\t(segment" || line == "\t(arc";
        if !in_track && !line.trim_start().starts_with("(pintype ") {
            kept.push_str(line);
            kept.push('\n');
        }
        in_track &= line != "\t)";
    }
    std::fs::write(board, kept).unwrap();
}

#[test]
fn what_the_review_cannot_judge_is_never_called_not_applicable() {
    let dir = copied("stickhub", "not-judged");
    let board = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "kicad_pcb")).expect("a board file");
    strip_pin_types_and_tracks(&board);
    let review = reviewed_at(&dir);
    for area in ["decoupling", "pairs"] {
        let row = review.rubric.iter().find(|row| row.area == area).unwrap();
        assert_eq!((row.state, row.looked_at), ("not checked", Some(0)), "{row:?}");
        assert!(row.not_judged.is_some_and(|parts| parts > 0), "{row:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_crystal_whose_footprint_has_unnumbered_paste_pads_is_still_checked() {
    let review = reviewed("stickhub", "paste-crystal");
    let row = review.rubric.iter().find(|row| row.area == "crystal").unwrap();
    assert_eq!((row.state, row.looked_at), ("checked", Some(1)), "Y1, the 12 MHz crystal: {row:?}");
}

#[test]
fn two_findings_whose_16_bit_ids_collide_get_distinct_ids_so_render_by_id_draws_the_one_asked_for() {
    let mut ids = vec!["F-1a2b".to_owned(), "F-0001".to_owned(), "F-1a2b".to_owned(), "F-1a2b".to_owned()];
    super::unique_ids(ids.iter_mut());
    assert_eq!(ids, ["F-1a2b", "F-0001", "F-1a2b-2", "F-1a2b-3"]);
}

fn smd(number: &str, x: f64, net: &str, kind: &str, id: u32) -> String {
    format!("(pad \"{number}\" smd rect (at {x} 0) (size 0.8 0.8) (layers \"F.Cu\" \"F.Mask\") (net \"{net}\") (pintype \"{kind}\") (uuid \"eeeeeeee-0000-4000-8000-{id:012}\"))")
}

fn placed(footprint: &str, reference: &str, x: f64, id: u32, pads: &[String]) -> String {
    format!("(footprint \"{footprint}\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-{id:012}\") (at {x} 10) (property \"Reference\" \"{reference}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"eeeeeeee-0000-4000-8000-{:012}\") (effects (font (size 1 1) (thickness 0.15)))) {})", id + 10, pads.join(" "))
}

fn labelled_board(name: &str, capacitor_x: f64, extra: &str) -> super::Review {
    let chip = placed("Package_SO:SOIC-8", "U1", 10.0, 100, &[smd("1", 0.0, "VCC", "power_in", 101), smd("2", -2.0, "GND", "power_in", 102), smd("3", -4.0, "IO", "bidirectional", 103)]);
    let source = placed("Package_TO_SOT_SMD:SOT-23", "U2", 60.0, 200, &[smd("1", 0.0, "VCC", "power_out", 201), smd("2", 2.0, "GND", "power_in", 202)]);
    let capacitor = placed("Capacitor_SMD:C_0603", "C1", capacitor_x, 300, &[smd("1", -0.5, "VCC", "passive", 301), smd("2", 0.5, "GND", "passive", 302)]);
    let dir = crate::test_ref::scratch(&format!("review-labelled-{name}"));
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = crate::core::Engine::open(&file).unwrap();
    let text = [chip, source, capacitor, extra.to_string()].join("\n");
    engine.apply_batch(&[crate::core::Call { command: "item.add".to_string(), args: serde_json::json!({ "document": "b.kicad_pcb", "text": text }) }]).unwrap();
    let review = engine.ax().review(&super::ReviewArgs::default()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    review
}

#[test]
fn a_hand_labelled_fault_and_a_heuristic_are_grouped_by_cause_and_basis() {
    let thin = "(segment (start 40 20) (end 45 20) (width 0.1) (layer \"F.Cu\") (net \"VCC\") (uuid \"eeeeeeee-0000-4000-8000-000000000400\"))";
    let review = labelled_board("fault", 33.5, thin);
    let causes: Vec<_> = review.causes.iter().map(|row| (row.cause, row.basis, row.findings.clone())).collect();
    assert_eq!(causes, [("power.thin_track", super::Basis::Inference, vec![1]), ("decoupling.far", super::Basis::Observation, vec![2])]);
    assert_eq!(review.all[1].evidence.map(|evidence| evidence.measured), Some(23.0));
}
