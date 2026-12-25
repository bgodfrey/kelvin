use std::collections::HashSet;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::netlist_reader::Netlist;
use crate::project::Project;
use crate::sch::common::KiidPath;

use super::super::args::Args;
use super::super::design::Design;
use super::super::pcb_text::text_defaults;
use super::super::{CommandError, Engine};
use super::board_netlist_updater::{ReportRow, fpids_equivalent};
use super::{Severity, UPDATE_FROM_SCHEMATIC, Updater, schematic_netlist, update_options};

pub struct UpdateCheck {
    design: Design,
    project: Option<Project>,
    revision: u64,
}

impl Engine {
    pub fn update_check(&self) -> UpdateCheck {
        UpdateCheck { design: self.design.snapshot(), project: self.project.clone(), revision: self.revision }
    }
}

fn last_uuid(path: &str) -> Option<Kiid> {
    KiidPath::parse(path).0.last().copied()
}

fn moved_symbols(design: &Design, netlist: &Netlist) -> Vec<Value> {
    let board = design.pcb();
    let paths_of = |component: &crate::pcb::netlist_reader::Component| -> Vec<String> {
        component
            .kiids
            .iter()
            .map(|kiid| {
                let mut path = component.path.clone();
                path.0.push(*kiid);
                path.as_string()
            })
            .collect()
    };
    let linked: HashSet<String> = netlist.components.iter().flat_map(paths_of).collect();
    netlist
        .components
        .iter()
        .filter_map(|component| {
            let paths = paths_of(component);
            if board.footprints.iter().any(|footprint| paths.contains(&footprint.path)) {
                return None;
            }
            let placed = board.footprints.iter().find(|footprint| !linked.contains(&footprint.path) && last_uuid(&footprint.path).is_some_and(|uuid| component.kiids.contains(&uuid)))?;
            Some(json!({ "reference": component.reference, "sheet": component.human_readable_path, "placed": placed.reference() }))
        })
        .collect()
}

fn orphans(design: &Design, netlist: &Netlist) -> Vec<String> {
    let symbols: HashSet<Kiid> = netlist.components.iter().flat_map(|component| component.kiids.iter().copied()).collect();
    design
        .pcb()
        .footprints
        .iter()
        .filter(|footprint| last_uuid(&footprint.path).is_some_and(|uuid| !symbols.contains(&uuid)))
        .map(|footprint| footprint.reference().to_string())
        .collect()
}

fn kept_footprints(design: &Design, netlist: &Netlist, rows: &[ReportRow]) -> HashSet<String> {
    let replaced: HashSet<&str> = rows.iter().filter(|row| row.kind == "change_footprint").map(|row| row.reference.as_str()).collect();
    let board = design.pcb();
    netlist
        .components
        .iter()
        .filter(|component| !component.fpid.format().is_empty() && !replaced.contains(component.reference.as_str()))
        .filter(|component| {
            let mut footprints = board.footprints.iter().filter(|footprint| footprint.reference() == component.reference).peekable();
            footprints.peek().is_some() && footprints.all(|footprint| !fpids_equivalent(&footprint.fpid, &component.fpid))
        })
        .map(|component| component.reference.clone())
        .collect()
}

fn cancels_itself(row: &ReportRow, kept: &HashSet<String>) -> bool {
    row.kind == "dnp" && row.message.starts_with("Remove ") && kept.contains(&row.reference)
}

pub(in super::super) fn pending_updates(design: &Design, project: Option<&Project>, options: &Value) -> Result<usize, CommandError> {
    let netlist = schematic_netlist(design, project)?;
    let mut options = options.clone();
    options["dry_run"] = Value::Bool(true);
    let args = Args::parse(UPDATE_FROM_SCHEMATIC.args, &options)?;
    let options = update_options(&args);
    let text_style = |layer| text_defaults(project, layer);
    let mut updater = Updater::new(design, options, true, &text_style);
    updater.update_netlist(&netlist);
    updater.finish();
    let kept = kept_footprints(design, &netlist, &updater.rows);
    Ok(updater.rows.iter().filter(|row| row.severity == Severity::Action && !row.message.is_empty() && !cancels_itself(row, &kept)).count())
}

impl UpdateCheck {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn run(&self, args: &Value) -> Result<Value, CommandError> {
        let mut args = args.clone();
        args["dry_run"] = Value::Bool(true);
        let args = Args::parse(UPDATE_FROM_SCHEMATIC.args, &args)?;
        self.design.loaded_board()?;
        let netlist = schematic_netlist(&self.design, self.project.as_ref())?;
        let options = update_options(&args);
        let by_reference = !options.lookup_by_timestamp;
        let delete_extra = options.delete_unused_footprints;
        let project = self.project.as_ref();
        let text_style = |layer| text_defaults(project, layer);
        let mut updater = Updater::new(&self.design, options, true, &text_style);
        updater.update_netlist(&netlist);
        updater.finish();
        let kept = kept_footprints(&self.design, &netlist, &updater.rows);
        let report: Vec<Value> = updater.rows.iter().map(|row| json!(row)).collect();
        let moved = if by_reference { Vec::new() } else { moved_symbols(&self.design, &netlist) };
        let orphans = if by_reference || delete_extra { Vec::new() } else { orphans(&self.design, &netlist) };
        let mut kept: Vec<String> = kept.into_iter().collect();
        kept.sort();
        Ok(json!({ "report": report, "moved": moved, "orphans": orphans, "kept_footprints": kept }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::super::super::{Call, Engine};

    fn copy(name: &str, tag: &str) -> PathBuf {
        let source = crate::test_ref::reference("kicad/demos").join(name);
        let dir = crate::test_ref::scratch(&format!("update-check-{tag}-{name}"));
        crate::test_ref::copy_dir(&source, &dir);
        let mut projects: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "kicad_pro")).collect();
        projects.sort();
        projects.remove(0)
    }

    fn engine_report(engine: &mut Engine, args: serde_json::Value) -> serde_json::Value {
        let mut args = args;
        args["dry_run"] = json!(true);
        let (_, output, _) = engine.preview_batch_output(&[Call { command: "board.update_from_schematic".into(), args }]).unwrap();
        output[0]["report"].clone()
    }

    fn edit(engine: &mut Engine, reference: &str, field: &str, value: &str) {
        engine.apply_batch(&[Call { command: "symbol.set_fields".into(), args: json!({ "edits": [{ "reference": reference, "field": field, "value": value }] }) }]).unwrap();
    }

    #[test]
    fn the_check_beside_the_engine_reports_what_the_dry_run_of_the_command_reports() {
        for name in ["pic_programmer", "complex_hierarchy", "video", "ecc83"] {
            let file = copy(name, "same");
            let mut engine = Engine::open(&file).unwrap();
            let reference = engine.design().pcb().footprints.iter().map(|footprint| footprint.reference().to_owned()).filter(|reference| reference.starts_with('R')).min().unwrap();
            edit(&mut engine, &reference, "Value", "4k7");
            edit(&mut engine, &reference, "Footprint", "Resistor_SMD:R_1206_3216Metric");
            for args in [json!({}), json!({ "replace_footprints": false, "update_fields": false }), json!({ "relink_footprints": true })] {
                let check = engine.update_check();
                let beside = check.run(&args).unwrap();
                assert_eq!(beside["report"], engine_report(&mut engine, args.clone()), "{name} {args}");
            }
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn the_check_names_a_symbol_moved_to_another_sheet_and_a_footprint_whose_symbol_is_gone() {
        let file = copy("pic_programmer", "links");
        let mut engine = Engine::open(&file).unwrap();
        let schematic = engine.design().schematic();
        let root = schematic.hierarchy[0].screen;
        let items = &schematic.screens[root].screen.items;
        let sheet = items.iter().find_map(|item| match item {
            crate::sch::screen::SchItem::Sheet(sheet) => Some(sheet.uuid),
            _ => None,
        });
        let symbol = |reference: &str| engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).and_then(|footprint| super::last_uuid(&footprint.path));
        let (r1, c2) = (symbol("R1").unwrap(), symbol("C2").unwrap());
        engine.apply_batch(&[Call { command: "item.move_to_sheet".into(), args: json!({ "ids": [r1.to_string()], "sheet": sheet.unwrap().to_string(), "dx": 0, "dy": 0 }) }]).unwrap();
        engine.apply_batch(&[Call { command: "item.delete".into(), args: json!({ "ids": [c2.to_string()] }) }]).unwrap();
        let answer = engine.update_check().run(&json!({})).unwrap();
        assert!(answer["moved"].as_array().unwrap().iter().any(|moved| moved["placed"] == "R1"), "{}", answer["moved"]);
        assert_eq!(answer["orphans"], json!(["C2"]));
        let by_reference = engine.update_check().run(&json!({ "relink_footprints": true })).unwrap();
        assert_eq!(by_reference["moved"], json!([]), "relinking by reference keeps the placed R1");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_circuit_paste_waits_until_the_board_has_its_schematic_updates() {
        let file = copy("pic_programmer", "paste");
        let mut engine = Engine::open(&file).unwrap();
        edit(&mut engine, "R1", "Value", "4k7");
        let paste = Call { command: "circuit.paste".into(), args: json!({ "document": "pic_programmer.kicad_sch", "schematic": "" }) };
        let refused = engine.apply_batch(&[paste.clone()]).unwrap_err().to_string();
        assert!(refused.contains("waits for 1 updates") && refused.contains("board.update_from_schematic"), "{refused}");
        engine.apply_batch(&[Call { command: "board.update_from_schematic".into(), args: json!({}) }]).unwrap();
        let applied = engine.apply_batch(&[paste]).expect("after the update the paste runs");
        assert_eq!(applied.output[0]["connections"], json!([]), "a paste beside the sheet's wires changes no connection");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_pasted_wire_that_merges_with_the_sheets_wires_names_the_pins_it_disconnects_and_leaves_the_board_in_step_with_the_schematic() {
        let from = copy("video", "merge-from");
        let source = Engine::open(&from).unwrap();
        let schematic = source.design().schematic();
        let root = schematic.hierarchy[0].screen;
        let ids: Vec<String> = schematic.screens[root]
            .screen
            .items
            .iter()
            .filter(|item| matches!(item, crate::sch::screen::SchItem::Line(_) | crate::sch::screen::SchItem::Junction(_) | crate::sch::screen::SchItem::Label(_)))
            .map(|item| item.uuid().to_string())
            .collect();
        let clip = source.query("circuit.copy", &json!({ "ids": ids })).unwrap();
        let into = copy("pic_programmer", "merge-into");
        let mut engine = Engine::open(&into).unwrap();
        let paste = json!({ "document": "pic_programmer.kicad_sch", "schematic": clip["schematic"], "board": clip["board"], "at": [0, 0] });
        let applied = engine.apply_batch(&[Call { command: "circuit.paste".into(), args: paste }]).unwrap();
        let output = &applied.output[0];
        let summary = output["connection_summary"].as_str().unwrap();
        assert_eq!(summary, "Q3-2, R19-2 and R20-2 are no longer connected.");
        assert_eq!(output["connections"], json!([{ "change": "separated", "net": "Net-(Q3-B)", "groups": [["Q3-2"], ["R19-2"], ["R20-2"]] }]));
        assert_eq!(super::pending_updates(engine.design(), engine.project.as_ref(), &json!({})).unwrap(), 0, "the paste updates the board from the schematic after KiCad's wire cleanup");
        std::fs::remove_dir_all(from.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(into.parent().unwrap()).unwrap();
    }

    #[test]
    fn copying_one_unit_of_a_part_takes_its_footprint() {
        let file = copy("ecc83", "unit");
        let engine = Engine::open(&file).unwrap();
        let netlist = super::schematic_netlist(engine.design(), engine.project.as_ref()).unwrap();
        let tube = netlist.components.iter().find(|component| component.kiids.len() > 1).expect("ecc83 has a part of several units");
        let placed = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == tube.reference).and_then(|footprint| super::last_uuid(&footprint.path)).unwrap();
        let other = tube.kiids.iter().find(|kiid| **kiid != placed).unwrap();
        let answer = engine.query("circuit.copy", &json!({ "ids": [other.to_string()] })).unwrap();
        assert_eq!(answer["references"], json!([tube.reference]), "{answer}");
        let board = answer["board"].as_str().unwrap();
        assert!(board.contains(&format!("{other}\")")) && !board.contains(&format!("{placed}\")")), "the copied footprint links to the copied unit, so that the paste keeps it");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

        #[test]
    fn sync_kept_footprint() {
        let cases: &[(&str, fn())] = &[
            ("a_footprint_kept_against_its_symbol_settles_and_a_paste_with_the_same_options_goes_through", || {
        let file = copy("pic_programmer", "kept");
        let mut engine = Engine::open(&file).unwrap();
        edit(&mut engine, "R1", "Footprint", "Resistor_SMD:R_1206_3216Metric");
        let options = json!({ "replace_footprints": false });
        engine.apply_batch(&[Call { command: "board.update_from_schematic".into(), args: options.clone() }]).unwrap();
        let answer = engine.update_check().run(&options).unwrap();
        assert_eq!(answer["kept_footprints"], json!(["R1"]));
        assert!(answer["report"].as_array().unwrap().iter().any(|row| row["message"] == "Remove R1 'Do not place' fabrication attribute."), "KiCad's dry run keeps its row");
        assert_eq!(super::pending_updates(engine.design(), engine.project.as_ref(), &options).unwrap(), 0, "the row cancels itself: the apply sets Do not place again");
        assert!(super::pending_updates(engine.design(), engine.project.as_ref(), &json!({})).unwrap() > 0, "with KiCad's default options the footprint swap is pending");
        let paste = |options: serde_json::Value| Call { command: "circuit.paste".into(), args: json!({ "document": "pic_programmer.kicad_sch", "schematic": "", "options": options }) };
        assert!(engine.apply_batch(&[paste(json!({}))]).is_err(), "default options: the board waits");
        assert!(engine.apply_batch(&[paste(options)]).is_ok(), "the saved options: the paste goes through");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }),
            ("a_legacy_footprint_id_on_the_symbol_does_not_hide_a_real_do_not_place_change", || {
        let file = copy("pic_programmer", "legacy");
        let mut engine = Engine::open(&file).unwrap();
        let r1 = symbol_id(&engine, "R1");
        let dnp = |engine: &mut Engine, value: bool| engine.apply_batch(&[Call { command: "item.set_attribute".into(), args: json!({ "ids": [r1], "attribute": "dnp", "value": value }) }]).unwrap();
        dnp(&mut engine, true);
        engine.apply_batch(&[Call { command: "board.update_from_schematic".into(), args: json!({}) }]).unwrap();
        assert!(footprint_dnp(&engine, "R1"));
        let item = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == "R1").unwrap().fpid.item.clone();
        edit(&mut engine, "R1", "Footprint", &item);
        dnp(&mut engine, false);
        let options = json!({ "replace_footprints": false });
        let answer = engine.update_check().run(&options).unwrap();
        assert_eq!(answer["kept_footprints"], json!([]), "KiCad treats a footprint id without a library as the same footprint");
        assert!(answer["report"].as_array().unwrap().iter().any(|row| row["message"] == "Remove R1 'Do not place' fabrication attribute."));
        assert!(super::pending_updates(engine.design(), engine.project.as_ref(), &options).unwrap() > 0);
        engine.apply_batch(&[Call { command: "board.update_from_schematic".into(), args: options }]).unwrap();
        assert!(!footprint_dnp(&engine, "R1"), "the update removes Do not place, as the check said");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }),
            ("a_locked_footprint_kept_under_the_default_options_settles_and_a_paste_goes_through", || {
        let file = copy("video", "locked");
        let mut engine = Engine::open(&file).unwrap();
        assert!(engine.design().pcb().footprints.iter().any(|footprint| footprint.reference() == "P1" && footprint.locked));
        edit(&mut engine, "P1", "Footprint", "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical");
        engine.apply_batch(&[Call { command: "board.update_from_schematic".into(), args: json!({}) }]).unwrap();
        assert!(footprint_dnp(&engine, "P1"), "KiCad keeps the locked footprint and marks it Do not place");
        let answer = engine.update_check().run(&json!({})).unwrap();
        assert_eq!(answer["kept_footprints"], json!(["P1"]));
        assert!(answer["report"].as_array().unwrap().iter().any(|row| row["message"] == "Remove P1 'Do not place' fabrication attribute."), "KiCad's dry run keeps its row");
        assert_eq!(super::pending_updates(engine.design(), engine.project.as_ref(), &json!({})).unwrap(), 0);
        let paste = Call { command: "circuit.paste".into(), args: json!({ "document": "video.kicad_sch", "schematic": "" }) };
        if let Err(error) = engine.apply_batch(&[paste]) {
            panic!("nothing waits, so the paste goes through: {error:?}");
        }
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    fn footprint_dnp(engine: &Engine, reference: &str) -> bool {
        let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap();
        footprint.attributes & crate::pcb::footprint::FP_DNP != 0
    }

    fn symbol_id(engine: &Engine, reference: &str) -> String {
        let schematic = engine.design().schematic();
        let symbol = schematic.screens.iter().flat_map(|loaded| loaded.screen.items.iter()).find_map(|item| match item {
            crate::sch::screen::SchItem::Symbol(symbol) if symbol.instances.iter().any(|instance| instance.reference == reference) => Some(symbol),
            _ => None,
        });
        symbol.unwrap().uuid.to_string()
    }

    
}
