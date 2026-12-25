use super::*;

pub(super) fn project() -> PathBuf {
    let board = copied("pic_programmer", "pic_programmer");
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
    for sheet in ["pic_programmer.kicad_sch", "pic_sockets.kicad_sch"] {
        std::fs::copy(source.join(sheet), board.with_file_name(sheet)).unwrap();
    }
    board.with_extension("kicad_pro")
}

pub(super) fn identities(erc: bool, saved: bool) -> CheckArgs {
    CheckArgs { erc, identities: true, saved, ..CheckArgs::default() }
}

fn small() -> PathBuf {
    let part = |reference: &str, n: u32, x: u32| {
        format!("(footprint \"X\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000{n}1\") (at {x} 40)\n (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000{n}2\") (effects (font (size 1 1) (thickness 0.15))))\n (pad \"1\" thru_hole circle (at 0 0) (size 2 2) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000{n}3\")))")
    };
    let board = format!("(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\")\n(gr_rect (start 10 10) (end 60 60) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-0000-4000-8000-000000000001\"))\n{}\n{})\n", part("U2", 1, 40), part("R1", 2, 50));
    let file = scratch("small").join("small.kicad_pcb");
    std::fs::write(&file, board).unwrap();
    std::fs::write(file.with_extension("kicad_pro"), r#"{"meta":{"filename":"small.kicad_pro","version":3}}"#).unwrap();
    std::fs::write(file.with_extension("kicad_sch"), "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"aaaaaaaa-0000-4000-8000-000000000002\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))))\n").unwrap();
    file
}

#[test]
fn the_saved_check_reads_the_files_whatever_the_open_design_holds_and_writes_nothing() {
    let board = small();
    let mut engine = Engine::open(&board).unwrap();
    let on_disk = checked(&engine, identities(false, false));
    edited(&mut engine, serde_json::json!([{ "command": "board.add_via", "args": { "at": [10.0, 20.0], "diameter": 0.6, "drill": 0.3 } }]));
    let before = std::fs::read(&board).unwrap();
    let saved = checked(&engine, identities(false, true));
    assert_eq!(std::fs::read(&board).unwrap(), before, "a check of the saved files writes nothing");
    assert_eq!((saved.errors, saved.warnings), (on_disk.errors, on_disk.warnings));
    let live = checked(&engine, identities(false, false));
    assert!(live.errors + live.warnings > saved.errors + saved.warnings, "only the open design has the via");
    engine.save().unwrap();
    let after = checked(&engine, identities(false, true));
    assert_eq!((after.errors, after.warnings), (live.errors, live.warnings), "the baseline moves with the files");
}

fn everything_in(folder: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(folder).unwrap().flatten().map(|entry| (entry.path(), std::fs::read(entry.path()).unwrap_or_default())).collect()
}

#[test]
fn the_saved_checks_of_a_project_leave_its_folder_as_it_was() {
    let project = small().with_extension("kicad_pro");
    let engine = Engine::open(&project).unwrap();
    let before = everything_in(project.parent().unwrap());
    for erc in [false, true] {
        let report = checked(&engine, identities(erc, true));
        assert!(report.unread.is_none(), "{:?}", report.unread);
    }
    assert!(everything_in(project.parent().unwrap()) == before, "a check of the saved files adds, removes and changes no file");
}

fn runs(engine: &Engine) -> (usize, serde_json::Value) {
    let before = crate::ax::check::ENGINE_RUNS.get();
    let mut report = serde_json::to_value(checked(engine, identities(false, true))).unwrap();
    report.as_object_mut().unwrap().remove("took_ms");
    (crate::ax::check::ENGINE_RUNS.get() - before, report)
}

fn append(file: &std::path::Path, text: &str) {
    let mut bytes = std::fs::read(file).unwrap_or_default();
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(file, bytes).unwrap();
}

#[test]
fn the_saved_check_answers_again_only_while_every_file_it_reads_says_what_it_said() {
    let project = project();
    let board = project.with_extension("kicad_pcb");
    let folder = project.parent().unwrap().to_path_buf();
    let mut settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&project).unwrap()).unwrap();
    settings["pcbnew"]["page_layout_descr_file"] = "kept.kicad_wks".into();
    std::fs::write(&project, serde_json::to_string_pretty(&settings).unwrap()).unwrap();
    std::fs::write(folder.join("kept.kicad_wks"), "(kicad_wks (version 20231118) (generator \"pl_editor\"))\n").unwrap();
    let text = std::fs::read_to_string(&board).unwrap();
    let at = text.find("(footprint \"").unwrap() + "(footprint \"".len();
    let end = at + text[at..].find('"').unwrap();
    std::fs::write(&board, format!("{}kept:R{}", &text[..at], &text[end..])).unwrap();
    let table = |rows: &str| format!("(fp_lib_table\n\t(version 7)\n\t(lib (name \"kept\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/kept.pretty\") (options \"\") (descr \"\"))\n{rows})\n");
    std::fs::write(folder.join("fp-lib-table"), table("")).unwrap();
    std::fs::create_dir(folder.join("kept.pretty")).unwrap();
    std::fs::write(folder.join("kept.pretty/R.kicad_mod"), "(footprint \"R\" (layer \"F.Cu\"))\n").unwrap();
    let engine = Engine::open(&project).unwrap();
    let (ran, first) = runs(&engine);
    assert_eq!(ran, 1);
    assert_eq!(runs(&engine), (0, first), "nothing changed, so the saved check answers what it found");
    let flip_a_track = || {
        let text = std::fs::read_to_string(&board).unwrap();
        let modified = std::fs::metadata(&board).unwrap().modified().unwrap();
        let at = text.find("(segment").unwrap();
        let layer = at + text[at..].find(".Cu\")").unwrap() - 1;
        let other = if &text[layer..=layer] == "F" { "B" } else { "F" };
        std::fs::write(&board, format!("{}{other}{}", &text[..layer], &text[layer + 1..])).unwrap();
        std::fs::File::options().write(true).open(&board).unwrap().set_modified(modified).unwrap();
    };
    let changes: [(&str, Box<dyn Fn()>); 8] = [
        ("the board, at the same size and time", Box::new(flip_a_track)),
        ("a sheet of the schematic", Box::new(|| append(&folder.join("pic_sockets.kicad_sch"), "\n"))),
        ("the project file", Box::new(|| append(&project, "\n"))),
        ("local settings that appear", Box::new(|| std::fs::write(project.with_extension("kicad_prl"), "{}\n").unwrap())),
        ("a custom rules file that appears", Box::new(|| std::fs::write(project.with_extension("kicad_dru"), "(version 1)\n").unwrap())),
        ("the library table", Box::new(|| std::fs::write(folder.join("fp-lib-table"), table("\t(lib (name \"more\") (type \"KiCad\") (uri \"${KIPRJMOD}/more.pretty\") (options \"\") (descr \"\"))\n")).unwrap())),
        ("a footprint of a linked library", Box::new(|| append(&folder.join("kept.pretty/R.kicad_mod"), "\n"))),
        ("the drawing sheet", Box::new(|| append(&folder.join("kept.kicad_wks"), "\n"))),
    ];
    for (input, change) in changes {
        change();
        assert_eq!(runs(&engine).0, 1, "{input} changed, so the saved check reads the files again");
        assert_eq!(runs(&engine).0, 0, "{input} is as it was at the last read");
    }
}

fn rules_changed(engine: &Engine, erc: bool) -> Vec<String> {
    let report = checked(engine, identities(erc, true));
    assert!(report.unread.is_none(), "{:?}", report.unread);
    report.rules_changed
}

#[test]
fn every_override_that_changes_what_a_check_finds_is_a_change_of_rules() {
    let mut engine = Engine::open(&small().with_extension("kicad_pro")).unwrap();
    let board = engine.ax().board().unwrap().clone();
    let part = board.footprints.iter().find(|footprint| footprint.reference() == "U2").expect("U2");
    let (footprint, pad) = (part.uuid.to_string(), part.pads[0].uuid.to_string());
    let calls = [
        ("board.set_pad_properties", serde_json::json!({ "selection": [pad], "clearance": 1000 })),
        ("board.set_pad_properties", serde_json::json!({ "selection": [pad], "solder_mask_margin": 1000 })),
        ("board.set_pad_properties", serde_json::json!({ "selection": [pad], "zone_connection": "none" })),
        ("board.set_pad_properties", serde_json::json!({ "selection": [pad], "pad_to_die_length": 1000000 })),
        ("board.set_footprint_properties", serde_json::json!({ "selection": [footprint], "clearance": 1000 })),
        ("board.set_footprint_properties", serde_json::json!({ "selection": [footprint], "allow_solder_mask_bridges": true })),
        ("board.set_footprint_properties", serde_json::json!({ "selection": [footprint], "zone_connection": "none" })),
        ("board.set_footprint_properties", serde_json::json!({ "selection": [footprint], "board_only": true })),
        ("mask_paste.set", serde_json::json!({ "allow_soldermask_bridges_in_fps": true })),
        ("mask_paste.set", serde_json::json!({ "solder_mask_to_copper_clearance": 10000 })),
        ("mask_paste.set", serde_json::json!({ "tent_vias_front": false })),
    ];
    assert_eq!(rules_changed(&engine, false), Vec::<String>::new());
    for (command, args) in calls {
        engine.apply_batch(&[crate::core::Call { command: command.into(), args: args.clone() }]).unwrap_or_else(|error| panic!("{command} {args}: {error:?}"));
        assert!(!rules_changed(&engine, false).is_empty(), "{command} {args}");
        facade_undo(&mut engine);
        assert_eq!(rules_changed(&engine, false), Vec::<String>::new(), "undone: {command} {args}");
    }
    edited(&mut engine, serde_json::json!([{ "command": "item.move", "args": { "ids": ["R1"], "dx": 0.1, "dy": 0.0 } }]));
    assert_eq!(rules_changed(&engine, false), Vec::<String>::new(), "moving a part is no change of rules");
    engine.apply_batch(&[crate::core::Call { command: "schematic_formatting.set".into(), args: serde_json::json!({ "connection_grid_size": 25400 }) }]).unwrap();
    assert!(!rules_changed(&engine, true).is_empty(), "schematic_formatting.set connection_grid_size");
}

fn facade_undo(engine: &mut Engine) {
    crate::ax::undo(engine, false, None, false).unwrap_or_else(|error| panic!("{}", error.cause));
}

fn stamped(engine: &Engine) -> crate::ax::CheckedSave {
    let report = checked(engine, identities(false, true));
    crate::ax::CheckedSave { clean: false, revision: Some(report.revision), project: report.project, uncovered: false }
}

#[test]
fn a_checked_save_holds_for_a_later_edit_and_for_a_file_another_program_wrote() {
    let board = small();
    let mut engine = Engine::open(&board).unwrap();
    let via = |x: f64| serde_json::json!([{ "command": "board.add_via", "args": { "at": [x, 20.0], "diameter": 0.6, "drill": 0.3 } }]);
    edited(&mut engine, via(20.0));
    let seen = stamped(&engine);
    assert_eq!(engine.checked_save_holds(&seen), Ok(()));
    edited(&mut engine, via(23.0));
    assert!(engine.checked_save_holds(&seen).unwrap_err().contains("changed after it was checked"));
    let seen = stamped(&engine);
    let mut theirs = std::fs::read(&board).unwrap();
    theirs.push(b'\n');
    std::fs::write(&board, theirs).unwrap();
    assert!(engine.checked_save_holds(&seen).unwrap_err().contains("was written on disk"));
    engine.accept_disk_changes();
    engine.save().unwrap();
    edited(&mut engine, via(26.0));
    assert_eq!(engine.checked_save_holds(&stamped(&engine)), Ok(()), "Kelvin's own save moves the record");
}

#[test]
fn a_project_whose_checked_file_is_gone_has_no_baseline() {
    let project = project();
    let engine = Engine::open(&project).unwrap();
    std::fs::remove_file(project.with_extension("kicad_pcb")).unwrap();
    let report = checked(&engine, identities(false, true));
    assert!(report.unread.is_some_and(|why| why.contains("rules cannot be compared")));
}

#[test]
fn a_stopped_check_is_not_kept_as_the_last_report() {
    let mut engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let stopped = std::sync::Arc::new(crate::progress_reporter::ProgressReporter::new(0));
    stopped.cancel();
    engine.set_interrupt(Some(stopped));
    let report = checked(&engine, CheckArgs::default());
    engine.set_interrupt(None);
    assert!(report.unread.is_some(), "a stopped check read as a result");
    assert!(engine.ax().last_check(Checked::Drc).is_none());
    assert_eq!(drc_status(&engine), None);
}
