use std::path::PathBuf;

use kelvin_engine::core::Call;
use serde_json::json;

use super::*;
use crate::shell::open;
use crate::shell::feedback::Kind;

fn demo_copy(name: &str, tag: &str) -> PathBuf {
    let source = crate::test_ref::reference("kicad/demos").join(name);
    assert!(source.is_dir(), "{} is missing: KELVIN_REF must hold the KiCad demos", source.display());
    let copy = crate::test_ref::scratch(&format!("workspace-{tag}-{name}"));
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            std::fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
        }
    }
    open::project_file(&copy).unwrap()
}

fn open_here(s: &mut State, file: &std::path::Path) {
    s.install(open::open(file, s.look(), None).unwrap());
}

fn two_projects(tag: &str) -> (State, PathBuf, PathBuf) {
    let (first, second) = (demo_copy("pic_programmer", tag), demo_copy("ecc83", tag));
    let mut s = State::blank();
    open_here(&mut s, &first);
    park_and_add(&mut s);
    open_here(&mut s, &second);
    (s, first, second)
}

fn footprint_count(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().footprints.len()
}

fn delete_first_footprint(s: &mut State) {
    let id = s.engine.as_ref().unwrap().design().pcb().footprints[0].uuid;
    s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) });
}

fn recovery_copies(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("_autosave-"))
        .collect()
}

#[test]
fn each_tab_keeps_its_own_engine_undo_and_dirty_state() {
    let (mut s, first, second) = two_projects("own");
    assert_eq!(tabs(&s).len(), 2);
    assert_eq!(s.workspace.active(), 1);
    let ecc83 = footprint_count(&s);
    delete_first_footprint(&mut s);
    assert_eq!(footprint_count(&s), ecc83 - 1);
    assert!(s.unsaved_work());
    assert!(activate(&mut s, 0));
    assert_eq!(tab_of(&s, &first), Some(0));
    assert_eq!(tab_of(&s, &second), Some(1));
    let pic = footprint_count(&s);
    assert!(!s.unsaved_work(), "the edit in the other tab does not mark this project");
    assert!(!s.engine.as_ref().unwrap().can_undo(), "this tab has its own empty undo history");
    assert!(tabs(&s)[1].unsaved, "the parked tab still reports its unsaved edit");
    assert!(holds(&s), "a parked tab with an unsaved edit holds the quit");
    assert!(activate(&mut s, 1));
    assert_eq!(footprint_count(&s), ecc83 - 1, "switching back finds the edit in place, without a reload");
    s.run(super::super::keymap::Action::Undo);
    assert_eq!(footprint_count(&s), ecc83);
    assert!(activate(&mut s, 0));
    assert_eq!(footprint_count(&s), pic);
}


#[test]
fn closing_a_tab_with_unsaved_work_asks_and_a_clean_tab_closes_at_once() {
    let (mut s, _, second) = two_projects("close");
    delete_first_footprint(&mut s);
    close_tab(&mut s, 1);
    assert!(s.confirm.is_open(), "a dirty tab asks before it closes, as KiCad's close does");
    assert_eq!(tabs(&s).len(), 2);
    s.confirm = Default::default();
    close_tab(&mut s, 0);
    assert!(!s.confirm.is_open());
    assert_eq!(tabs(&s).len(), 1);
    assert_eq!(tab_of(&s, &second), Some(0));
    assert_eq!(s.workspace.active(), 0);
}

#[test]
fn a_quit_cancelled_on_a_later_tab_keeps_the_recovery_copy_of_an_earlier_discard() {
    use kelvin_engine::vcs::HistoryConfig;
    use std::cell::Cell;
    use std::rc::Rc;

    use super::super::confirm::{Reply, answer};

    let (mut s, first, second) = two_projects("quit-cancel");
    let first_dir = first.parent().unwrap().to_path_buf();
    let second_dir = second.parent().unwrap().to_path_buf();
    let copies_as_files = HistoryConfig::from_settings(true, 1, 0, first_dir.join("settings"));
    delete_first_footprint(&mut s);
    assert!(s.run_autosave(&copies_as_files), "the recovery copy of the second tab is written");
    assert!(activate(&mut s, 0));
    delete_first_footprint(&mut s);
    assert!(s.run_autosave(&copies_as_files), "the recovery copy of the first tab is written");
    assert!(!recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(), "both tabs hold a recovery copy");
    assert!(activate(&mut s, 1));
    let quits = Rc::new(Cell::new(0));
    let ask_quit = |s: &mut State| {
        let counted = quits.clone();
        ask_before_quit(s, move |_| counted.set(counted.get() + 1));
    };
    ask_quit(&mut s);
    assert!(s.confirm.is_open(), "the quit asks about the active tab");
    answer(&mut s, Reply::No);
    assert!(s.confirm.is_open(), "the quit asks about the other tab");
    answer(&mut s, Reply::Cancel);
    assert_eq!(quits.get(), 0, "a cancelled quit does not quit");
    assert!(
        !recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(),
        "the discarded tab keeps its recovery copy while the quit is cancelled"
    );
    ask_quit(&mut s);
    assert!(s.confirm.is_open() && quits.get() == 0, "the next quit asks again instead of taking the earlier answers as settled");
    answer(&mut s, Reply::Cancel);
    assert!(!recovery_copies(&first_dir).is_empty() && !recovery_copies(&second_dir).is_empty(), "the recovery copies survive the second cancel too");
    ask_quit(&mut s);
    answer(&mut s, Reply::No);
    answer(&mut s, Reply::No);
    assert_eq!(quits.get(), 1, "discarding both tabs lets the quit go ahead");
    s.close_autosave(false);
    left(&mut s);
    assert!(recovery_copies(&first_dir).is_empty() && recovery_copies(&second_dir).is_empty(), "the quit that goes ahead removes every recovery copy");
    let _ = std::fs::remove_dir_all(&first_dir);
    let _ = std::fs::remove_dir_all(&second_dir);
}

#[test]
fn app_wide_state_follows_the_window_and_project_state_stays_in_its_tab() {
    let (mut s, _, _) = two_projects("carry");
    s.ui.view = View::Schematic;
    s.ui.panels = false;
    delete_first_footprint(&mut s);
    assert!(s.ui.toasts.iter().any(|toast| toast.undo));
    s.say(Kind::Info, "Circuit copied", "");
    assert!(activate(&mut s, 0));
    assert!(!s.ui.toasts.iter().any(|toast| toast.undo), "an undo toast stays with the project whose history it undoes");
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "Circuit copied"), "other toasts follow the window");
    assert_eq!(s.ui.view, View::Board, "the view is the tab's own");
    assert!(!s.ui.panels, "hidden panels stay hidden in every tab");
    assert!(activate(&mut s, 1));
    assert_eq!(s.ui.view, View::Schematic);
}


#[test]
fn with_the_board_check_off_only_a_request_compares_the_board() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "check-off"));
    s.ui.view = View::Board;
    sync::toggle(&mut s);
    sync::poll(&mut s, 0.0);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    (1..6).for_each(|step| assert!(!sync::poll(&mut s, f64::from(step))));
    assert_eq!(sync::pending(&s), 0);
    assert!(sync::checking(&s), "the old answer is not current");
    sync::check_now(&mut s);
    assert!(sync::pending(&s) >= 1 && !sync::checking(&s), "{:?}", s.sync.changes);
    open_here(&mut s, &demo_copy("pic_programmer", "check-off-again"));
    assert!(s.sync.off, "opening another project keeps the choice");
    sync::toggle(&mut s);
    s.ui.view = View::Board;
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "1k" }] }) });
    assert!(sync::poll(&mut s, 7.0));
    assert!(sync::poll(&mut s, 8.0));
    assert!(sync::pending(&s) >= 1);
}

#[test]
fn a_schematic_change_offers_the_board_update_and_applies_it_as_one_undo_step() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "sync"));
    s.ui.view = View::Board;
    sync::poll(&mut s, 0.0);
    assert_eq!(sync::pending(&s), 0, "opening shows no badge: {:?}", s.sync.changes);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    let depth = s.engine.as_ref().unwrap().undo_depth();
    assert!(sync::poll(&mut s, 1.0), "the first look after an edit waits for the edits to settle");
    assert_eq!(sync::pending(&s), 0);
    assert!(sync::poll(&mut s, 2.0));
    assert!(!sync::poll(&mut s, 3.0), "no second look without a new edit");
    assert!(sync::pending(&s) >= 1, "the value change reaches the board: {:?}", s.sync.changes);
    assert!(s.sync.changes.iter().any(|change| change.shown().contains("4k7")), "{:?}", s.sync.changes);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth, "the preview changes nothing");
    sync::apply(&mut s);
    let value = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == "R1").unwrap().value().to_owned();
    assert_eq!(value(&s), "4k7");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth + 1, "the update is one undo step");
    sync::poll(&mut s, 4.0);
    sync::poll(&mut s, 5.0);
    assert_eq!(sync::pending(&s), 0);
    s.run(super::super::keymap::Action::Undo);
    assert_ne!(value(&s), "4k7");
}

#[test]
fn the_bom_groups_parts_and_reads_stock_and_price_only_from_the_cache() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "bom"));
    let cache = crate::test_ref::scratch("workspace-parts");
    std::fs::create_dir_all(cache.join("data")).unwrap();
    let reply = json!({ "code": 200, "data": { "componentPageInfo": { "list": [{ "componentCode": "C25804", "stockCount": 120, "componentPrices": [{ "startNumber": 1, "productPrice": 0.0021 }, { "startNumber": 100, "productPrice": 0.0011 }] }] } } });
    std::fs::write(cache.join("data/C25804.json"), reply.to_string()).unwrap();
    let answer = s.engine.as_ref().unwrap().query("symbol.fields_table", &json!({ "preset": kelvin_engine::settings::params::ParamValue::to_json(&kelvin_engine::settings::bom_settings::BomPreset::grouped_by_value_footprint()), "resolve": true })).unwrap();
    let lines = bom::lines_of(&answer, &Some(cache.clone()));
    assert!(lines.len() > 10, "{} lines", lines.len());
    assert!(lines.iter().all(|line| line.offer == bom::Offer::NoPartNumber), "the demo names no LCSC part");
    let resistors: u32 = lines.iter().filter(|line| line.references.starts_with('R')).map(|line| line.quantity).sum();
    let placed = s.doc.components.iter().filter(|component| component.reference.starts_with('R')).count() as u32;
    assert_eq!(resistors, placed);
    assert_eq!(bom::offer_in(&std::fs::read(cache.join("data/C25804.json")).unwrap(), "C25804", 4), Some((120, Some(0.0021))));
    assert_eq!(bom::offer_in(&std::fs::read(cache.join("data/C25804.json")).unwrap(), "C25804", 150), Some((120, Some(0.0011))));
    assert_eq!(bom::price_text(0.0021), "$0.0021");
    assert_eq!(bom::price_text(12.5), "$12.50");
    std::fs::remove_dir_all(&cache).unwrap();
}


#[test]
fn a_pasted_circuit_is_linked_to_its_new_symbols_with_nets_and_one_undo_step() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "copy"));
    s.ui.view = View::Schematic;
    let ids: std::collections::HashSet<_> = s.sheets.as_ref().unwrap().items.iter().map(|item| item.uuid).collect();
    s.set_selection(ids);
    circuit::copy(&mut s);
    let clip = s.workspace.circuit.as_ref().expect("the copy holds the circuit");
    assert!(!clip.board.is_empty());
    park_and_add(&mut s);
    open_here(&mut s, &demo_copy("pic_programmer", "paste"));
    s.ui.view = View::Schematic;
    let before = (footprint_count(&s), s.engine.as_ref().unwrap().design().pcb().tracks.len(), s.engine.as_ref().unwrap().undo_depth());
    circuit::paste(&mut s);
    let design = s.engine.as_ref().unwrap().design();
    let board = design.pcb();
    let pasted: Vec<_> = board.footprints.iter().skip(before.0).collect();
    assert!(!pasted.is_empty(), "the layout arrives: {}", s.ui.toasts.last().map_or(String::new(), |toast| format!("{toast:?}")));
    assert!(board.tracks.len() > before.1, "the routing arrives");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), before.2 + 1, "the paste is one undo step");
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    let text = netlist["text"].as_str().unwrap();
    for footprint in &pasted {
        let symbol = footprint.path.rsplit('/').next().unwrap();
        assert!(text.contains(symbol), "{} links to a symbol of the new schematic", footprint.reference());
        assert!(text.contains(&format!("(ref \"{}\")", footprint.reference())), "{} takes the new reference", footprint.reference());
    }
    assert!(pasted.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.net > 0), "the pads carry the new nets");
    let after = sync::changes_of(&s.engine.as_ref().unwrap().update_check().run(&json!({})).unwrap());
    assert!(after.changes.iter().all(|change| matches!(change.kind, sync::Kind::Warning | sync::Kind::Refused)), "after the paste the board matches its schematic: {:?}", after.changes);
    s.run(super::super::keymap::Action::Undo);
    assert_eq!(footprint_count(&s), before.0);
}

#[test]
fn the_board_update_check_runs_beside_the_engine_and_no_edit_waits_for_it() {
    let file = demo_copy("pic_programmer", "beside");
    let mut rt = crate::shell::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(&file, s.look(), None).unwrap());
        s.manager.shown = false;
        s.set_view(View::Board);
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let edit = |value: &'static str| move |s: &mut State, _: &mut _| s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": value }] }) });
    rt.update(edit("4k7"));
    let mut edited_beside = false;
    for _ in 0..20_000 {
        rt.frame(1.0 / 60.0);
        if rt.state.sync.running.is_some() && !edited_beside {
            assert!(rt.state.engine.is_some() && rt.state.away.is_none(), "the check holds no engine");
            assert!(sync::checking(&rt.state), "the badge shows that it checks");
            rt.update(edit("10k"));
            edited_beside = true;
        }
        if edited_beside && rt.state.away.is_none() && !sync::checking(&rt.state) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(edited_beside, "the check ran on its own thread");
    let shown: Vec<String> = rt.state.sync.changes.iter().map(sync::Change::shown).collect();
    assert!(shown.iter().any(|row| row.contains("10k")), "the result of the older design was dropped and the check ran again: {shown:?}");
    assert!(!shown.iter().any(|row| row.contains("4k7")), "{shown:?}");
}

fn checked(s: &State) -> sync::Checked {
    sync::changes_of(&s.engine.as_ref().unwrap().update_check().run(&json!({})).unwrap())
}

#[test]
fn the_badge_names_a_locked_part_that_becomes_do_not_place_and_hides_the_dry_runs_phantom_row() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "phantom"));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Footprint", "value": "Resistor_SMD:R_1206_3216Metric" }] }) });
    let replaced = checked(&s);
    assert!(replaced.replaces);
    assert!(!replaced.changes.iter().any(|change| change.message.contains("Do not place")), "the swap removes the dry run's DNP row: {:?}", replaced.changes);
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("video", "locked"));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "P1", "field": "Footprint", "value": "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical" }] }) });
    let locked = checked(&s);
    let danger = locked.changes.iter().find(|change| change.kind == sync::Kind::Danger).expect("the locked part is listed apart");
    assert!(danger.shown().contains("P1 is locked") && danger.shown().contains("Do not place"), "{}", danger.shown());
    assert_eq!(locked.changes[0].kind, sync::Kind::Danger, "dangers lead the list");
}

#[test]
fn a_symbol_moved_to_another_sheet_is_named_and_the_promise_drops_placement_stays() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "moved"));
    s.set_view(View::Board);
    sync::poll(&mut s, 0.0);
    let design = s.engine.as_ref().unwrap().design();
    let schematic = design.schematic();
    let sheet = schematic.screens[schematic.hierarchy[0].screen].screen.items.iter().find_map(|item| match item {
        kelvin_engine::sch::screen::SchItem::Sheet(sheet) => Some(sheet.uuid),
        _ => None,
    });
    let r1 = s.doc.components.iter().find(|component| component.reference == "R1").unwrap().symbols[0].id;
    s.engine_call(Call { command: "item.move_to_sheet".into(), args: json!({ "ids": [r1.to_string()], "sheet": sheet.unwrap().to_string(), "dx": 0, "dy": 0 }) });
    sync::poll(&mut s, 1.0);
    sync::poll(&mut s, 2.0);
    let moved = s.sync.changes.iter().find(|change| change.kind == sync::Kind::Danger).expect("the move is listed apart");
    assert!(moved.shown().starts_with("R1 moved to sheet") && moved.shown().contains("unplaced and unrouted"), "{}", moved.shown());
    assert!(!sync::promise(&s).contains("Placement and routing stay"), "{}", sync::promise(&s));
}

#[test]
fn the_badge_uses_the_update_options_the_user_saved() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "options"));
    s.set_view(View::Board);
    sync::poll(&mut s, 0.0);
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::UPDATE_PCB);
    s.palette.form.as_mut().unwrap().toggle("replace_footprints", false);
    crate::shell::palette::form::close(&mut s);
    let fpid = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == "R1").map(|f| f.fpid.format());
    let before = fpid(&s);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Footprint", "value": "Resistor_SMD:R_1206_3216Metric" }] }) });
    sync::poll(&mut s, 1.0);
    sync::poll(&mut s, 2.0);
    assert!(!s.sync.changes.iter().any(|change| change.message.contains("footprint from")), "{:?}", s.sync.changes);
    assert!(sync::promise(&s).contains("Uses your options"), "{}", sync::promise(&s));
    sync::apply(&mut s);
    assert_eq!(fpid(&s), before, "the press keeps the footprint, as the saved option says");
}

#[test]
fn a_paste_into_a_board_that_waits_for_updates_says_how_to_go_on() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "from"));
    s.ui.view = View::Schematic;
    let ids: std::collections::HashSet<_> = s.doc.components.iter().filter(|component| component.reference == "R1").flat_map(|component| component.symbols.iter().map(|symbol| symbol.id)).collect();
    s.set_selection(ids);
    circuit::copy(&mut s);
    park_and_add(&mut s);
    open_here(&mut s, &demo_copy("ecc83", "into"));
    s.ui.view = View::Schematic;
    let depth = s.engine.as_ref().unwrap().undo_depth();
    circuit::paste(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth, "nothing changes");
    assert_eq!(s.ui.toasts.last().map(|toast| toast.title.as_str()), Some("Update the board first"));
    s.engine_call(Call { command: sync::COMMAND.into(), args: json!({}) });
    let updated = s.engine.as_ref().unwrap().undo_depth();
    circuit::paste(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), updated + 1, "the paste applies once the board is updated");
}

#[test]
fn a_paste_whose_wires_join_the_sheets_wires_names_the_pins_it_disconnects_and_offers_undo() {
    use kelvin_engine::sch::screen::SchItem;
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("video", "wires-from"));
    s.ui.view = View::Schematic;
    let on_sheet: std::collections::HashSet<_> = s.sheets.as_ref().unwrap().items.iter().map(|item| item.uuid).collect();
    let design = s.engine.as_ref().unwrap().design();
    let root = design.schematic().hierarchy[0].screen;
    let wires: std::collections::HashSet<_> = design.schematic().screens[root].screen.items.iter().filter(|item| matches!(item, SchItem::Line(_) | SchItem::Junction(_) | SchItem::Label(_))).map(SchItem::uuid).filter(|id| on_sheet.contains(id)).collect();
    s.set_selection(wires);
    circuit::copy(&mut s);
    park_and_add(&mut s);
    open_here(&mut s, &demo_copy("pic_programmer", "wires-into"));
    s.ui.view = View::Schematic;
    let depth = s.engine.as_ref().unwrap().undo_depth();
    circuit::paste(&mut s);
    let toast = s.ui.toasts.last().unwrap();
    assert_eq!(toast.title, "Pasted wires joined this sheet's wires");
    assert!(toast.detail.contains("Q3-2, R19-2 and R20-2 are no longer connected."), "{}", toast.detail);
    assert!(toast.undo, "the toast offers undo");
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), depth + 1, "one undo step takes the paste back");
}

#[test]
fn a_press_before_any_check_waits_for_a_check_with_the_saved_options() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "early"));
    s.set_view(View::Board);
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::UPDATE_PCB);
    s.palette.form.as_mut().unwrap().toggle("replace_footprints", false);
    crate::shell::palette::form::close(&mut s);
    let fpid = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == "R1").map(|f| f.fpid.format());
    let before = fpid(&s);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Footprint", "value": "Resistor_SMD:R_1206_3216Metric" }] }) });
    sync::poll(&mut s, 0.0);
    sync::apply(&mut s);
    assert_eq!(fpid(&s), before, "no update runs with options the badge did not check");
    assert!(sync::checking(&s));
    sync::poll(&mut s, 1.0);
    assert!(!sync::checking(&s), "the check runs with the saved options");
    sync::apply(&mut s);
    assert_eq!(fpid(&s), before, "the saved option keeps the footprint");
}

fn shared_sheet(tag: &str) -> (State, PathBuf, PathBuf) {
    let root = crate::test_ref::scratch(&format!("workspace-shared-{tag}"));
    let (a, b) = (root.join("A"), root.join("B"));
    for dir in [&a, &b] {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        for entry in std::fs::read_dir(crate::test_ref::reference("kicad/demos/complex_hierarchy")).unwrap().flatten() {
            if entry.path().is_file() {
                std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
    }
    std::fs::remove_file(b.join("ampli_ht.kicad_sch")).unwrap();
    let top = b.join("complex_hierarchy.kicad_sch");
    let text = std::fs::read_to_string(&top).unwrap().replace("(property \"Sheetfile\" \"ampli_ht.kicad_sch\"", "(property \"Sheetfile\" \"../A/ampli_ht.kicad_sch\"");
    std::fs::write(&top, text).unwrap();
    let mut s = State::blank();
    open_here(&mut s, &a.join("complex_hierarchy.kicad_pro"));
    park_and_add(&mut s);
    open_here(&mut s, &b.join("complex_hierarchy.kicad_pro"));
    poll(&mut s, 0.0);
    (s, root, a)
}

#[test]
fn a_save_of_a_sheet_that_another_tab_holds_asks_that_tab_before_it_writes() {
    let (mut s, root, a) = shared_sheet("save");
    assert!(s.ui.toasts.iter().any(|toast| toast.title == "Shared with another tab"), "opening says that the sheet is shared");
    assert!(activate(&mut s, 0));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "C201", "field": "Value", "value": "from-A" }] }) });
    assert!(s.save_now());
    let sheet = a.join("ampli_ht.kicad_sch");
    assert!(std::fs::read_to_string(&sheet).unwrap().contains("from-A"));
    assert!(activate(&mut s, 1));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R203", "field": "Value", "value": "from-B" }] }) });
    assert!(!s.save_now(), "B's save waits for an answer");
    assert!(s.confirm.is_open(), "B is told that A saved the sheet");
    assert!(!std::fs::read_to_string(&sheet).unwrap().contains("from-B"), "nothing was written over A's change");
    super::super::confirm::answer(&mut s, super::super::confirm::Reply::No);
    assert!(s.save_now(), "Keep this copy lets B save its version");
    let after = std::fs::read_to_string(&sheet).unwrap();
    assert!(after.contains("from-B") && !after.contains("from-A"), "the user chose B's copy");
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 0));
    poll(&mut s, 2.0);
    assert!(s.confirm.is_open(), "A is told in turn");
    super::super::confirm::answer(&mut s, super::super::confirm::Reply::Yes);
    let reopened = s.pending.take().expect("Reload opens the project again");
    open_here(&mut s, &reopened);
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    assert!(netlist["text"].as_str().unwrap().contains("from-B"), "Reload takes B's version");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_open_dialog_stays_with_its_tab_and_applies_to_its_own_project() {
    let (mut s, _, _) = two_projects("dialog");
    assert!(activate(&mut s, 0));
    s.set_view(View::Board);
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    crate::dialogs::open(&mut s, &crate::dialogs::pcb::UPDATE_PCB);
    assert!(s.palette.form.is_some());
    let pic_depth = s.engine.as_ref().unwrap().undo_depth();
    assert!(activate(&mut s, 1));
    assert!(s.palette.form.is_none(), "the dialog of the other tab is hidden");
    assert!(!s.ui.palette_open);
    let ecc83_depth = s.engine.as_ref().unwrap().undo_depth();
    crate::shell::palette::form::apply(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), ecc83_depth, "nothing applies to the shown project");
    assert!(activate(&mut s, 0));
    assert_eq!(s.palette.form.as_ref().map(|form| form.name), Some("board.update_from_schematic"), "the dialog shows again in its tab");
    assert!(s.ui.palette_open);
    crate::shell::palette::form::apply(&mut s);
    assert_eq!(s.engine.as_ref().unwrap().undo_depth(), pic_depth + 1, "its apply changes its own project");
}

#[test]
fn two_projects_of_one_folder_open_in_two_tabs() {
    let first = demo_copy("ecc83", "samefolder");
    let second = first.with_file_name("ecc83-pp_v2.kicad_pro");
    assert!(second.is_file());
    let mut s = State::blank();
    open_here(&mut s, &first);
    assert_eq!(tab_of(&s, &first), Some(0));
    assert_eq!(tab_of(&s, &second), None, "the other project of the folder is not this tab");
    assert_eq!(tab_of(&s, &first.with_extension("kicad_pcb")), Some(0), "the board of the open project shows its tab");
    assert!(open_project(&mut s, second.clone(), false));
    assert_eq!(tabs(&s).len(), 2, "ecc83-pp_v2 opens in a tab of its own");
    assert_eq!(s.workspace.active(), 1);
}

#[test]
fn a_quit_while_the_shown_tab_has_a_window_of_its_own_and_a_parked_tab_is_dirty_stops_with_the_bell() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "quit"));
    delete_first_footprint(&mut s);
    park_and_add(&mut s);
    open_here(&mut s, &demo_copy("ecc83", "quit"));
    s.open_image_converter();
    let rung = super::super::bell::RUNG.get();
    let quit = std::rc::Rc::new(std::cell::Cell::new(false));
    let ran = quit.clone();
    ask_before_quit(&mut s, move |_| ran.set(true));
    assert!(!quit.get(), "the quit waits for the parked tab's unsaved work");
    assert_eq!(super::super::bell::RUNG.get(), rung + 1, "the bell says why nothing happens");
    assert_eq!(s.workspace.active, 1, "the shown tab stays");
    assert!(s.workspace.tabs[0].parked.as_deref().is_some_and(State::unsaved_work), "the parked tab keeps its work");
    s.image_converter = None;
    let ran = quit.clone();
    ask_before_quit(&mut s, move |_| ran.set(true));
    assert!(!quit.get(), "the quit switches to the dirty parked tab and asks");
    assert_eq!(s.workspace.active, 0, "the dirty parked tab is shown");
}

#[test]
fn reload_after_a_shared_save_asks_before_it_drops_the_tabs_other_unsaved_work() {
    use super::super::confirm::{self, Reply};
    let (mut s, root, _) = shared_sheet("reload");
    let before = footprint_count(&s);
    delete_first_footprint(&mut s);
    assert!(activate(&mut s, 0));
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "C201", "field": "Value", "value": "from-A" }] }) });
    assert!(s.save_now());
    poll(&mut s, 1.0);
    assert!(activate(&mut s, 1));
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("B is asked");
    assert!(shown.message.contains("unsaved changes to complex_hierarchy.kicad_pcb"), "{}", shown.message);
    assert_eq!(shown.default, Some(Reply::No), "Keep this copy is the default while the tab holds unsaved work");
    confirm::answer(&mut s, Reply::Yes);
    let save = confirm::shown_texts(&s).expect("Reload asks about the unsaved work first");
    assert_eq!(save.title, "Save Changes?");
    confirm::answer(&mut s, Reply::Yes);
    let reopened = s.pending.take().expect("Reload opens the project again after the save");
    open_here(&mut s, &reopened);
    assert_eq!(footprint_count(&s), before - 1, "the board edit was saved, not dropped");
    let netlist = s.engine.as_ref().unwrap().query("schematic.kicad_netlist", &json!({})).unwrap();
    assert!(netlist["text"].as_str().unwrap().contains("from-A"), "the reload takes A's sheet");
    let _ = std::fs::remove_dir_all(&root);
}


#[test]
fn an_agent_job_of_a_parked_tab_wakes_the_window_when_it_ends() {
    let (mut s, _, _) = two_projects("agent-wake");
    assert!(activate(&mut s, 0));
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = woken.clone();
    s.waker = Some(std::sync::Arc::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    let (send, events) = std::sync::mpsc::channel();
    s.agents.events = Some(events);
    send.send(super::super::attach::Event::Connected { session: 1, name: "Probe".into(), run: None, level: None }).unwrap();
    s.agent_events();
    assert!(activate(&mut s, 1));
    let (reply, answer) = std::sync::mpsc::channel();
    send.send(super::super::attach::Event::Call { session: 1, tool: "check".into(), args: json!({ "erc": true }), reply }).unwrap();
    s.agent_events();
    assert!(answer.recv().unwrap().is_ok(), "the parked tab runs the check");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(woken.load(std::sync::atomic::Ordering::SeqCst) > 0, "the window wakes to take the job's result");
}


#[test]
fn the_update_toast_counts_unlinked_footprints_apart_from_changes() {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", "unlink"));
    s.set_view(View::Board);
    sync::poll(&mut s, 0.0);
    let symbol = |s: &State, reference: &str| s.doc.components.iter().find(|component| component.reference == reference).map(|component| component.symbols[0].id).unwrap();
    let c2 = symbol(&s, "C2");
    s.engine_call(Call { command: "item.delete".into(), args: json!({ "ids": [c2.to_string()] }) });
    s.engine_call(Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": "R1", "field": "Value", "value": "4k7" }] }) });
    for now in [1.0, 2.0, 3.0] {
        sync::poll(&mut s, now);
    }
    assert_eq!(sync::pending(&s), 2, "{:?}", s.sync.changes);
    sync::apply(&mut s);
    let toast = s.ui.toasts.last().unwrap();
    assert_eq!(toast.detail, "1 change applied as one step, and 1 footprint without a symbol loses its link. Undo reverts all of it.");
    for now in [4.0, 5.0, 6.0] {
        sync::poll(&mut s, now);
    }
    assert_eq!(sync::pending(&s), 0, "{:?}", s.sync.changes);
}

#[test]
fn the_project_menu_lists_every_open_project() {
    let (mut s, first, _) = two_projects("menu");
    let projects = |s: &State| {
        crate::shell::project_menu::rows(s)
            .into_iter()
            .filter_map(|row| match row {
                crate::shell::palette::menu::Row::Project(project) => Some((project.title, project.active)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(projects(&s), [("pic_programmer".to_owned(), false), ("ecc83-pp".to_owned(), true)]);
    assert!(show(&mut s, 0));
    assert_eq!(tab_of(&s, &first), Some(0));
    assert_eq!(projects(&s), [("pic_programmer".to_owned(), true), ("ecc83-pp".to_owned(), false)]);
}

fn retitle_board_from_outside(project: &std::path::Path) {
    let mut outside = kelvin_engine::core::Engine::open(project).unwrap();
    outside.apply_batch(&[Call { command: "board.set_page_settings".into(), args: json!({ "title": "theirs" }) }]).unwrap();
    outside.save().unwrap();
}

fn retitle_board(s: &mut State, title: &str) {
    s.engine_call(Call { command: "board.set_page_settings".into(), args: json!({ "title": title }) });
}

#[test]
fn an_outside_change_to_the_board_is_offered_for_reload_and_blocks_a_silent_overwrite() {
    use super::super::confirm::{self, Reply};
    let project = demo_copy("pic_programmer", "outside");
    let board = project.with_extension("kicad_pcb");
    let mut s = State::blank();
    open_here(&mut s, &project);
    retitle_board_from_outside(&project);
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("the outside change is offered");
    assert_eq!(shown.title, "pic_programmer.kicad_pcb changed on disk");
    assert!(shown.message.contains("Another program saved pic_programmer.kicad_pcb"), "{}", shown.message);
    assert_eq!(shown.buttons, ["Reload", "Keep this copy"]);
    assert_eq!(shown.default, Some(Reply::Yes), "a clean tab defaults to Reload");
    assert_eq!(tabs(&s).len(), 1, "a one-tab window stays one project row");
    let rows = crate::shell::project_menu::rows(&s).into_iter().filter(|row| matches!(row, crate::shell::palette::menu::Row::Project(_))).count();
    assert_eq!(rows, 1, "the project menu lists one project");
    retitle_board(&mut s, "ours");
    let written_outside = std::fs::read(&board).unwrap();
    assert!(!s.save_now(), "the save waits for the answer");
    assert_eq!(std::fs::read(&board).unwrap(), written_outside, "nothing is overwritten");
    confirm::answer(&mut s, Reply::Yes);
    let ask_save = confirm::shown_texts(&s).expect("reload asks about the unsaved work first");
    assert_eq!(ask_save.title, "Save Changes?");
    confirm::answer(&mut s, Reply::No);
    let reopened = s.pending.take().expect("reload opens the project again");
    open_here(&mut s, &reopened);
    assert!(s.engine.as_ref().unwrap().design().render(kelvin_engine::core::DocId::Board).contains("(title \"theirs\")"), "reload loads the outside change");
    let _ = std::fs::remove_dir_all(project.parent().unwrap());
}

#[test]
fn keep_this_copy_lets_the_next_save_write_once() {
    use super::super::confirm::{self, Reply};
    let project = demo_copy("pic_programmer", "keep-copy");
    let board = project.with_extension("kicad_pcb");
    let mut s = State::blank();
    open_here(&mut s, &project);
    retitle_board_from_outside(&project);
    poll(&mut s, 2.0);
    let shown = confirm::shown_texts(&s).expect("the outside change is offered");
    assert_eq!(shown.title, "pic_programmer.kicad_pcb changed on disk");
    confirm::answer(&mut s, Reply::No);
    assert!(!s.confirm.is_open());
    retitle_board(&mut s, "ours");
    assert!(s.save_now(), "keep this copy lets the next save write");
    let written = std::fs::read(&board).unwrap();
    assert!(String::from_utf8_lossy(&written).contains("(title \"ours\")"), "the user's version is written");
    assert!(s.save_now());
    assert_eq!(std::fs::read(&board).unwrap(), written, "the next save writes nothing again");
    assert!(!s.confirm.is_open());
    let _ = std::fs::remove_dir_all(project.parent().unwrap());
}

#[test]
fn a_tab_with_a_running_fill_cannot_be_left() {
    let (mut s, _, _) = two_projects("fill-busy");
    assert!(activate(&mut s, 0));
    s.waker = Some(std::sync::Arc::new(|| {}));
    s.fill_all_zones();
    assert!(s.checks.fill.is_some(), "the fill runs in the active tab");
    assert!(!show(&mut s, 1));
    assert_eq!(s.workspace.active(), 0);
    let toast = s.ui.toasts.last().expect("the refusal is told");
    assert_eq!(toast.title, "Not now");
    assert_eq!(toast.detail, "A zone fill still runs in this tab. Try again when it ends.");
    s.cancel_zone_fill();
    s.finish_zone_fill_for_test();
}

fn split_project(tag: &str) -> State {
    let mut s = State::blank();
    open_here(&mut s, &demo_copy("pic_programmer", tag));
    s.set_view(View::Board);
    s
}

fn pair(s: &State) -> (View, View) {
    (s.split.left, s.split.right)
}

#[test]
fn the_halves_fill_the_free_rectangle_and_keep_their_minimum() {
    use super::split::{DIVIDER, halves};
    let cases = [
        (1168.0, 0.5, 580.0, 579.0), (1168.0, 0.1, 320.0, 839.0), (1168.0, 0.9, 839.0, 320.0),
        (924.0, 0.5, 458.0, 457.0), (924.0, 0.1, 320.0, 595.0), (924.0, 0.9, 595.0, 320.0),
        (688.0, 0.5, 340.0, 339.0), (688.0, 0.1, 320.0, 359.0), (688.0, 0.9, 359.0, 320.0),
    ];
    for (width, share, left, right) in cases {
        let [a, b] = halves([244.0, 52.0, width, 600.0], share);
        assert_eq!((a, b), ([244.0, 52.0, left, 600.0], [244.0 + left + DIVIDER, 52.0, right, 600.0]), "{width} at {share}");
    }
}

#[test]
fn choosing_an_editor_in_a_split_follows_one_rule() {
    use View::{Board, Board3d, Gerber, Schematic};
    let cases: [(&[View], bool, (View, View), View, bool); 5] = [
        (&[Schematic], true, (Schematic, Board3d), Schematic, true),
        (&[Board3d], true, (Board, Board3d), Board3d, true),
        (&[Gerber], true, (Board, Board3d), Gerber, false),
        (&[Gerber, Board], true, (Board, Board3d), Board, true),
        (&[Gerber, Schematic], false, (Board, Board3d), Schematic, false),
    ];
    for (chosen, on, sides, focused, shown) in cases {
        let mut s = split_project("split-rule");
        super::split::toggle_model(&mut s);
        chosen.iter().for_each(|view| s.set_view(*view));
        assert_eq!((s.split.on, pair(&s), s.ui.view, super::split::active(&s)), (on, sides, focused, shown), "chose {chosen:?}");
    }
}

#[test]
fn autoroute_without_a_selection_follows_the_visible_board_and_its_split_dock() {
    use crate::shell::{dock, palette};
    use dock::{BottomTab, Side, Via};

    let mut s = split_project("split-autoroute");
    dock::set_open(&mut s, Side::Bottom, false, Via::Key);
    split::toggle(&mut s);
    s.set_view(View::Schematic);
    assert_eq!(palette::enable::reason_for_action(&s, Action::RouteAutoroute), None);
    dock::open_tab(&mut s, BottomTab::Autoroute, Via::Key);
    assert_eq!((s.ui.view, dock::bottom_tab(&s)), (View::Board, BottomTab::Autoroute));
    assert!(dock::bottom_visible(&s), "the split dock accepts Enter even with the single board dock closed");
    dock::toggle_focus(&mut s, Via::Key);
    assert!(!dock::bottom_visible(&s), "a hidden route panel must not handle Enter");
    s.set_view(View::Schematic);
    split::full_width(&mut s);
    assert_eq!(palette::enable::reason_for_action(&s, Action::RouteAutoroute), Some("The board editor routes."));
}

#[test]
fn the_full_width_half_follows_the_focus() {
    let mut s = split_project("split-full");
    super::split::toggle(&mut s);
    super::split::full_width(&mut s);
    assert_eq!(s.split.full, Some(View::Board));
    s.set_view(View::Schematic);
    assert_eq!(s.split.full, Some(View::Schematic), "the focused half is never the hidden one");
}

#[test]
fn the_split_pauses_for_a_single_view_editor_and_resumes() {
    let mut s = split_project("split-pause");
    super::split::toggle(&mut s);
    s.set_view(View::Gerber);
    assert!(s.split.on && !super::split::active(&s));
    s.set_view(View::Footprint);
    assert!(s.split.on && !super::split::active(&s), "a second single view editor keeps the paused split");
    s.set_view(View::Board);
    assert!(super::split::active(&s));
}

#[test]
fn a_split_needs_two_available_views() {
    let mut s = split_project("split-needs");
    s.sheets = None;
    super::split::toggle(&mut s);
    assert_eq!((pair(&s), super::split::active(&s)), ((View::Board, View::Board3d), true), "without a schematic the board pairs with the 3D view");
    super::split::toggle(&mut s);
    s.canvases[crate::shell::BOARD].scene = kelvin_render::Scene::new(kelvin_render::Rgb::default());
    super::split::toggle(&mut s);
    assert!(!s.split.on, "with no board there is nothing to split");
}

#[test]
fn a_press_in_the_3d_half_takes_focus_and_keeps_the_selection() {
    let file = demo_copy("pic_programmer", "split-3d-press");
    let mut rt = crate::shell::layout_tests::runtime(1440.0, 900.0);
    let mut selected = std::sync::Arc::default();
    rt.update(|s: &mut State, _| {
        open_here(s, &file);
        s.manager.shown = false;
        s.set_view(View::Board);
        super::split::toggle_model(s);
        let part = s.doc.components.iter().find(|component| component.reference == "R1").and_then(|component| component.footprint_id);
        s.set_selection(part.into_iter().collect());
        selected = s.selected.clone();
    });
    assert!(!selected.is_empty());
    let built = (1..1200).any(|step| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        rt.frame(f64::from(step) * 0.1);
        let mut built = false;
        rt.update(|s: &mut State, _| built = s.viewer3d.built.is_some());
        built
    });
    assert!(built, "the 3D view builds");
    rt.frame(121.0);
    let [x, y, width, height] = crate::shell::layout_tests::rect_of(&rt, "viewer3d");
    let at = (x + width / 2.0, y + height / 2.0);
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.frame(121.1);
    rt.update(|s: &mut State, _| {
        assert_eq!(s.ui.view, View::Board3d);
        assert_eq!(s.selected, selected);
        assert!(s.tools.active.is_none());
    });
}

#[test]
fn a_parked_jobset_holds_quit_and_a_failed_save_keeps_the_tab_and_edits() {
    use crate::project_manager::jobset;
    use crate::shell::confirm::{self, Reply, answer};

    let (mut s, _, second) = two_projects("jobset-quit");
    let file = second.with_file_name("release.kicad_jobset");
    jobset::create(&mut s, &file);
    jobset::add(&mut s, "pcb_drc");
    assert!(super::super::hud::unsaved(&s) && super::super::leaving::holds(&s));
    assert!(activate(&mut s, 0));
    assert!(!s.unsaved_work() && tabs(&s)[1].unsaved && holds(&s));
    ask_before_quit(&mut s, |_| panic!("quit without saving the jobset"));
    assert_eq!(s.workspace.active(), 1);
    assert_eq!(confirm::shown_texts(&s).unwrap().message, "Save changes to \"release.kicad_jobset\" before closing?");
    answer(&mut s, Reply::Cancel);
    let original = std::fs::read(&file).unwrap();
    s.manager.editor.as_mut().unwrap().path = file.parent().unwrap().to_owned();
    close_active(&mut s);
    answer(&mut s, Reply::Yes);
    assert_eq!(tabs(&s).len(), 2);
    assert!(s.unsaved_work());
    assert_eq!(std::fs::read(&file).unwrap(), original);
    s.manager.editor.as_mut().unwrap().path = file.clone();
    close_active(&mut s);
    answer(&mut s, Reply::Yes);
    assert_eq!(tabs(&s).len(), 1);
    let saved = kelvin_engine::jobs::jobset::Jobset::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(saved.jobs[0].job_type, "pcb_drc");
}

#[test]
fn saving_the_board_still_asks_about_the_jobset_before_replacement() {
    use crate::project_manager::jobset;
    use crate::shell::confirm::{self, Reply, answer};

    let (mut s, _, second) = two_projects("jobset-replace");
    let file = second.with_file_name("assembly.kicad_jobset");
    jobset::create(&mut s, &file);
    let original = std::fs::read(&file).unwrap();
    jobset::add(&mut s, "pcb_drc");
    delete_first_footprint(&mut s);
    s.before_leaving_the_project(|_| panic!("cancel must keep the project"));
    answer(&mut s, Reply::Yes);
    assert_eq!(confirm::shown_texts(&s).unwrap().message, "Save changes to \"assembly.kicad_jobset\" before closing?");
    answer(&mut s, Reply::Cancel);
    assert!(!s.unsaved_project() && s.unsaved_work());
    assert_eq!(s.manager.editor.as_ref().unwrap().jobset.jobs[0].job_type, "pcb_drc");
    close_active(&mut s);
    answer(&mut s, Reply::No);
    assert_eq!(tabs(&s).len(), 1);
    assert_eq!(std::fs::read(file).unwrap(), original);
}

mod agent;
