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

#[test]
fn the_saved_check_reads_the_files_whatever_the_open_design_holds_and_writes_nothing() {
    let board = copied("pic_programmer", "pic_programmer");
    let mut engine = Engine::open(&board).unwrap();
    let on_disk = checked(&engine, identities(false, false));
    edited(&mut engine, serde_json::json!([{ "command": "board.add_via", "args": { "at": [20.0, 20.0], "diameter": 0.6, "drill": 0.3 } }]));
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
    let project = project();
    let engine = Engine::open(&project).unwrap();
    let before = everything_in(project.parent().unwrap());
    for erc in [false, true] {
        let report = checked(&engine, identities(erc, true));
        assert!(report.unread.is_none(), "{:?}", report.unread);
    }
    assert!(everything_in(project.parent().unwrap()) == before, "a check of the saved files adds, removes and changes no file");
}

#[test]
fn the_saved_check_keys_on_what_the_files_say_and_not_on_their_size_or_time() {
    let board = copied("pic_programmer", "pic_programmer");
    let engine = Engine::open(&board).unwrap();
    let first = checked(&engine, identities(false, true));
    let text = std::fs::read_to_string(&board).unwrap();
    let modified = std::fs::metadata(&board).unwrap().modified().unwrap();
    let at = text.find("(segment").expect("a track");
    let layer = at + text[at..].find(".Cu\")").unwrap() - 1;
    let other = if &text[layer..=layer] == "F" { "B" } else { "F" };
    let flipped = format!("{}{other}{}", &text[..layer], &text[layer + 1..]);
    assert_eq!(flipped.len(), text.len());
    std::fs::write(&board, flipped).unwrap();
    std::fs::File::options().write(true).open(&board).unwrap().set_modified(modified).unwrap();
    let second = checked(&engine, identities(false, true));
    assert_ne!((second.errors, second.warnings), (first.errors, first.warnings), "one track went to the other side of the board");
}

fn rules_changed(engine: &Engine, erc: bool) -> Vec<String> {
    let report = checked(engine, identities(erc, true));
    assert!(report.unread.is_none(), "{:?}", report.unread);
    report.rules_changed
}

#[test]
fn every_override_that_changes_what_a_check_finds_is_a_change_of_rules() {
    let mut engine = Engine::open(&project()).unwrap();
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
    let board = copied("pic_programmer", "pic_programmer");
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

#[test]
fn a_table_line_width_from_an_agent_is_not_stored_a_hundred_times_too_wide() {
    let mut engine = Engine::open(&whole_project("pic_programmer")).unwrap();
    let ids = |engine: &Engine| {
        let tables = engine.design().schematic().screens.iter().flat_map(|loaded| loaded.screen.items.iter()).filter_map(|item| match item {
            crate::sch::screen::SchItem::Table(table) => Some(table),
            _ => None,
        });
        tables.map(|table| (table.cells[0].uuid.to_string(), table.border_stroke.width, table.separators_stroke.width)).collect::<Vec<_>>()
    };
    assert!(ids(&engine).is_empty());
    let add = serde_json::json!({ "document": "pic_programmer.kicad_sch", "start": [0, 0], "end": [80_000_000, 12_000_000] });
    engine.apply_batch(&[Call { command: "table.add".into(), args: add }]).unwrap();
    let cell = ids(&engine)[0].0.clone();
    for (border, separators) in [(serde_json::json!("0.1524mm"), serde_json::json!("10mil")), (serde_json::json!(152_400), serde_json::json!(254_000))] {
        let args = serde_json::json!({ "ids": [cell], "external_border": true, "row_lines": true, "border_width": border, "separators_width": separators });
        let calls = engine.ax().resolve(&[Call { command: "table.edit".into(), args }]).unwrap();
        engine.apply_batch(&calls).unwrap();
        assert_eq!((ids(&engine)[0].1, ids(&engine)[0].2), (1_524, 2_540), "{border} {separators}");
        engine.undo().unwrap();
    }
}
