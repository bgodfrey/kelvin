
use super::kiway::{Frame, Mail};
use super::{State, View};

#[test]
fn the_save_mails_write_the_changed_documents_and_answer_success() {
    let (directory, mut s) = super::dialog_tests::project_copy("save-mail");
    let (board_file, sheet_file) = (directory.join("pic_programmer.kicad_pcb"), directory.join("pic_programmer.kicad_sch"));
    let (board_before, sheet_before) = (std::fs::read(&board_file).unwrap(), std::fs::read(&sheet_file).unwrap());
    let footprint = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    let symbol = s.doc.components.iter().flat_map(|component| component.symbols.iter()).next().expect("a symbol").id;
    let move_item = |s: &mut State, id: kelvin_engine::kiid::Kiid| {
        let call = kelvin_engine::core::Call { command: "item.move".into(), args: serde_json::json!({ "ids": [id.to_string()], "dx": 2_540_000, "dy": 0 }) };
        s.engine.as_mut().unwrap().apply_batch(&[call]).unwrap();
    };

    move_item(&mut s, footprint);
    let mut payload = String::new();
    s.express_mail(Frame::Board, Mail::PcbSave, &mut payload);
    assert_eq!(payload, "success");
    assert_ne!(std::fs::read(&board_file).unwrap(), board_before, "the board file is written");

    move_item(&mut s, symbol);
    let mut payload = String::new();
    s.express_mail(Frame::Schematic, Mail::SchSave, &mut payload);
    assert_eq!(payload, "success");
    assert_ne!(std::fs::read(&sheet_file).unwrap(), sheet_before, "the schematic file is written");

    let mut again = String::new();
    s.express_mail(Frame::Board, Mail::PcbSave, &mut again);
    assert_eq!(again, "success", "a save with nothing changed still answers success, as SavePcbFile does");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_save_mail_saves_as_the_frame_that_it_reaches_not_as_the_view_that_shows() {
    let (directory, mut s) = super::dialog_tests::project_copy("save-mail-frame");
    let sheets = ["pic_programmer.kicad_sch", "pic_sockets.kicad_sch"].map(|name| directory.join(name));
    let read = || sheets.iter().map(|sheet| std::fs::read_to_string(sheet).unwrap()).collect::<Vec<_>>();
    let before = read();
    s.set_view(View::Schematic);
    let mut payload = String::new();
    s.express_mail(Frame::Board, Mail::PcbSave, &mut payload);
    assert_eq!(payload, "success");
    assert_eq!(read(), before, "pcbnew's save writes no sheet while the schematic shows");
    s.set_view(View::Board);
    let mut payload = String::new();
    s.express_mail(Frame::Schematic, Mail::SchSave, &mut payload);
    assert_eq!(payload, "success");
    let version = format!("(version {})", kelvin_engine::sch::SEXPR_SCHEMATIC_FILE_VERSION);
    assert!(read().iter().all(|sheet| sheet.contains(&version)), "eeschema's save writes every sheet in the current format while the board shows");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_update_links_mail_gives_the_footprints_the_paths_of_their_symbols_and_changes_nothing_else() {
    let (directory, mut s) = super::dialog_tests::project_copy("update-links");
    let board_file = directory.join("pic_programmer.kicad_pcb");
    let text = std::fs::read_to_string(&board_file).unwrap();
    let start = text.find("(path \"").expect("a footprint with a path") + "(path \"".len();
    let end = start + text[start..].find('"').unwrap();
    let wanted = text[start..end].to_owned();
    std::fs::write(&board_file, format!("{}/11111111-1111-1111-1111-111111111111{}", &text[..start], &text[end..])).unwrap();
    s.install(super::open::open(&directory.join("pic_programmer.kicad_pro"), s.look(), None).unwrap());
    let paths = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| (footprint.reference().to_owned(), footprint.value().to_owned(), footprint.path.clone())).collect::<Vec<_>>();
    let before = paths(&s);
    assert!(before.iter().any(|(_, _, path)| path == "/11111111-1111-1111-1111-111111111111"));

    let mut payload = String::new();
    s.express_mail(Frame::Board, Mail::PcbUpdateLinks, &mut payload);
    let after = paths(&s);
    assert!(after.iter().all(|(_, _, path)| path != "/11111111-1111-1111-1111-111111111111"), "the wrong link is replaced");
    assert!(after.iter().any(|(_, _, path)| *path == wanted), "the footprint has the path of its symbol again");
    assert_eq!(before.iter().map(|(reference, value, _)| (reference, value)).collect::<Vec<_>>(), after.iter().map(|(reference, value, _)| (reference, value)).collect::<Vec<_>>(), "references and values stay");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[ignore = "release: 58 s: release run"]
fn the_assign_footprints_mail_sets_the_footprint_of_each_named_symbol_and_skips_unknown_references() {
    let (directory, mut s) = super::dialog_tests::project_copy("assign-mail");
    let footprints = |s: &State| {
        let answer = s.engine.as_ref().unwrap().query("footprint.assignments", &serde_json::json!({})).unwrap();
        answer["components"].as_array().unwrap().iter().map(|component| (component["reference"].as_str().unwrap().to_owned(), component["footprint"].as_str().unwrap().to_owned())).collect::<Vec<_>>()
    };
    let before = footprints(&s);
    let (first, second) = (before[0].0.clone(), before[1].0.clone());
    assert!(!before[0].1.is_empty() && !before[1].1.is_empty(), "the demo has footprints to replace");

    let mut payload = format!("(cvpcb_netlist (ref \"{first}\" (fpid \"Resistor_THT:R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal\")) (ref \"NOSUCH99\" (fpid \"A:B\")) (ref \"{second}\" (fpid)))");
    s.express_mail(Frame::Schematic, Mail::AssignFootprints, &mut payload);
    let after = footprints(&s);
    assert_eq!(after[0].1, "Resistor_THT:R_Axial_DIN0207_L6.3mm_D2.5mm_P10.16mm_Horizontal");
    assert_eq!(after[1].1, "", "an empty fpid clears the footprint");
    assert_eq!(before[2..], after[2..], "no other symbol changes");

    let mut broken = "(cvpcb_netlist (ref".to_owned();
    s.express_mail(Frame::Schematic, Mail::AssignFootprints, &mut broken);
    let mut wrong_root = format!("(netlist (ref \"{first}\" (fpid \"A:B\")))");
    s.express_mail(Frame::Schematic, Mail::AssignFootprints, &mut wrong_root);
    assert_eq!(footprints(&s), after, "a payload that is not a cvpcb netlist changes nothing");
    let _ = std::fs::remove_dir_all(&directory);
}
