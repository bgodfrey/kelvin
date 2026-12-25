use serde_json::{Value, json};

use crate::fab::choice;
use crate::fab::house::{Copper, ONE_OUNCE};
use crate::fab::house_rules;
use crate::fab::stackup::{IDS, Preset};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::setup::{CONSTRAINTS_SET, CUSTOM_RULES, MASK_PASTE};
use super::stackup_preset::APPLY as STACKUP_APPLY;
use super::{CommandError, FileArg};

pub(super) const APPLY_HOUSE: CommandDef = CommandDef {
    name: "fab.apply_house",
    effects: &[],
    title: "Use fab rules",
    description: "Lists the fab's minimums against this board's Board Setup (fab rules house JLCPCB limits Board Setup) \
                  and, with apply: true, sets the ones still holding KiCad's default value in one undo step, applies \
                  the house stackup, writes the house spacing rules when the rules file is empty, and remembers the \
                  choice in the project. Rows carry lengths in nanometres; with apply: false nothing changes.",
    args: &[
        ArgDef::new("stackup", ArgKind::Text, "The stackup preset, for example jlcpcb-2. Default: the project's remembered choice.")
            .values(&IDS),
        ArgDef::new("apply", ArgKind::Bool, "Apply the rows the preview lists. Default false: list only.").default("false"),
        ArgDef::new(
            "mode",
            ArgKind::Text,
            "existing (default): only a setting still at KiCad's default changes. new: a board just created; every row is applied.",
        )
        .values(&["existing", "new"])
        .default("\"existing\""),
    ],
    kicad_actions: &[],
    run: apply_house,
};

pub(super) const COPY_SETUP: CommandDef = CommandDef {
    name: "project.copy_setup",
    effects: &[],
    title: "Copy setup from another project",
    description: "Copies net classes, text variables (except REV and REVISION), Board Setup, the rules file (only when \
                  this project has none), layer and view presets, and the remembered stackup from another project's \
                  .kicad_pro file, in one undo step. The layout, sheets and title block stay behind; the source board \
                  is never opened.",
    args: &[
        ArgDef::new("from", ArgKind::Text, "The source .kicad_pro file, absolute or relative to the project directory.").file(FileArg::Path).required(),
        ArgDef::new(
            "parts",
            ArgKind::Texts,
            "Which parts: net_classes, text_variables, board_setup, rules_file, views, stackup. Default: all.",
        ),
        ArgDef::new("replace_rules", ArgKind::Bool, "Allow the source rules to replace unchanged rules generated for the target's remembered fab preset. Default false.").default("false"),
    ],
    kicad_actions: &[],
    run: copy_setup,
};

const PARTS: [&str; 6] = ["net_classes", "text_variables", "board_setup", "rules_file", "views", "stackup"];

fn copper_of(preset: &Preset) -> Copper {
    let layers = preset.copper.len() as i32;
    let outer = preset.copper.first().copied().unwrap_or(ONE_OUNCE);
    let inner = if preset.copper.len() > 2 {
        preset.copper[1..preset.copper.len() - 1].iter().max().copied().unwrap_or(outer)
    } else {
        outer
    };
    Copper { layers, outer, inner }
}

fn apply_stackup(commit: &mut Commit, preset: &Preset) -> Result<(), CommandError> {
    (STACKUP_APPLY.run)(commit, &Args::parse(STACKUP_APPLY.args, &json!({ "preset": preset.id }))?)?;
    commit.take_output();
    Ok(())
}

fn stackup_now(board: &Board) -> String {
    let mm = f64::from(board.design.board_thickness) / 1e6;
    let text = format!("{mm:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{} copper, {text} mm", board.copper_layer_count)
}

fn rules_empty(text: Option<&str>) -> bool {
    match text {
        None => true,
        Some(text) => text.lines().all(|line| {
            let line = line.trim();
            line.is_empty() || line == "(version 1)"
        }),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum RowAction {
    Apply,
    Kept,
    KeptBelow,
    Already,
}

struct NumericRow {
    setting: &'static str,
    now: i32,
    house: i32,
    action: RowAction,
    mask: bool,
}

fn now_and_default(setting: &str, settings: &BoardDesignSettings, defaults: &BoardDesignSettings) -> (i32, i32) {
    match setting {
        "min_track_width" => (settings.track_min_width, defaults.track_min_width),
        "min_clearance" => (settings.min_clearance, defaults.min_clearance),
        "min_via_annular_width" => (settings.vias_min_annular_width, defaults.vias_min_annular_width),
        "min_via_diameter" => (settings.vias_min_size, defaults.vias_min_size),
        "min_through_hole_diameter" => (settings.min_through_drill, defaults.min_through_drill),
        "min_hole_to_hole" => (settings.hole_to_hole_min, defaults.hole_to_hole_min),
        "min_copper_edge_clearance" => (settings.copper_edge_clearance, defaults.copper_edge_clearance),
        "solder_mask_min_width" => (settings.solder_mask_min_width, defaults.solder_mask_min_width),
        _ => (0, 0),
    }
}

fn numeric_row(setting: &'static str, house: i32, settings: &BoardDesignSettings, defaults: &BoardDesignSettings, new_board: bool, mask: bool) -> NumericRow {
    let (now, default) = now_and_default(setting, settings, defaults);
    let action = if now == house {
        RowAction::Already
    } else if new_board || now == default {
        RowAction::Apply
    } else if now < house {
        RowAction::KeptBelow
    } else {
        RowAction::Kept
    };
    NumericRow { setting, now, house, action, mask }
}

fn action_text(action: RowAction, apply: bool) -> &'static str {
    match action {
        RowAction::Apply => {
            if apply {
                "applied"
            } else {
                "would apply"
            }
        }
        RowAction::Kept => "kept",
        RowAction::KeptBelow => "kept, below the fab's limit",
        RowAction::Already => "already set",
    }
}

fn apply_house(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let preset = match args.opt_text("stackup") {
        Some(id) => Preset::find(id).ok_or_else(|| CommandError::argument("stackup", format!("no stackup preset is named {id:?}")))?,
        None => commit
            .project_file()
            .ok()
            .and_then(choice::read)
            .map(|remembered| remembered.stackup)
            .ok_or_else(|| CommandError::Refused("pick a stackup first, for example jlcpcb-2, or choose one when the project is made".to_string()))?,
    };
    let apply = args.bool("apply");
    let new_board = args.text("mode") == "new";
    let board = commit.design().loaded_board()?.clone();
    let project = commit.project_file().ok().cloned();
    let settings = BoardDesignSettings::load(project.as_ref(), &board);
    let defaults = BoardDesignSettings::from_board(&Board::default());
    let copper = copper_of(preset);
    let limits = preset.house.limits(copper);
    let mut rows: Vec<NumericRow> = Vec::new();
    let mut add = |setting: &'static str, house: i32| rows.push(numeric_row(setting, house, &settings, &defaults, new_board, false));
    add("min_track_width", limits.outer.track.min(limits.inner.track));
    add("min_clearance", limits.outer.space.min(limits.inner.space));
    add("min_via_annular_width", limits.via_ring.least);
    if let Some(via_diameter) = limits.via_diameter {
        add("min_via_diameter", via_diameter);
    }
    add("min_through_hole_diameter", limits.drill);
    let hole_to_hole = limits.via_hole_gap.least.min(limits.pad_hole_gap.least);
    if hole_to_hole != 0 {
        add("min_hole_to_hole", hole_to_hole);
    }
    add("min_copper_edge_clearance", limits.edge.least);
    if let Some(mask_web) = limits.mask_web {
        rows.push(numeric_row("solder_mask_min_width", mask_web, &settings, &defaults, new_board, true));
    }
    let rules_text = house_rules::rules_text(&limits, copper.layers);
    let rules_now = commit.design().drc_rules.clone();
    let rules_apply = rules_empty(rules_now.as_deref());
    if apply {
        apply_stackup(commit, preset)?;
        let mut writes = serde_json::Map::new();
        for row in &rows {
            if row.action == RowAction::Apply && !row.mask {
                writes.insert(row.setting.to_string(), json!(row.house));
            }
        }
        if !writes.is_empty() {
            (CONSTRAINTS_SET.run)(commit, &Args::parse(CONSTRAINTS_SET.args, &Value::Object(writes))?)?;
        }
        if let Some(row) = rows.iter().find(|row| row.mask && row.action == RowAction::Apply) {
            (MASK_PASTE.run)(commit, &Args::parse(MASK_PASTE.args, &json!({ "solder_mask_min_width": row.house }))?)?;
        }
        if rules_apply {
            (CUSTOM_RULES.run)(commit, &Args::parse(CUSTOM_RULES.args, &json!({ "text": rules_text }))?)?;
        }
        commit.edit_project(|file| {
            choice::write(file, preset);
            Ok(())
        })?;
    }
    let mut listed: Vec<Value> = Vec::new();
    listed.push(json!({
        "setting": "board_stackup",
        "now": stackup_now(&board),
        "house": preset.id,
        "action": action_text(RowAction::Apply, apply),
    }));
    for row in &rows {
        listed.push(json!({
            "setting": row.setting,
            "now": row.now,
            "house": row.house,
            "action": action_text(row.action, apply),
        }));
    }
    listed.push(json!({
        "setting": "rules file",
        "now": if rules_apply { "empty" } else { "your rules" },
        "house": "fab spacing rules",
        "action": if rules_apply { action_text(RowAction::Apply, apply) } else { "kept (it has your rules)" },
    }));
    commit.output(Value::Array(listed));
    Ok(())
}

fn part_row(part: &str, result: String) -> Value {
    json!({ "part": part, "result": result })
}

fn copy_setup(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let from = commit.design().dir.join(args.text("from"));
    let wanted: Vec<String> = args.texts("parts").to_vec();
    for part in &wanted {
        if !PARTS.contains(&part.as_str()) {
            return Err(CommandError::argument(
                "parts",
                format!("unknown part {part:?}; parts are net_classes, text_variables, board_setup, rules_file, views, stackup"),
            ));
        }
    }
    let has = |part: &str| wanted.is_empty() || wanted.iter().any(|wanted| wanted == part);
    commit.design().loaded_board()?;
    let text = std::fs::read_to_string(&from).map_err(|error| CommandError::Refused(format!("cannot read {}: {error}", from.display())))?;
    let source = ProjectFile::load(&text).map_err(|error| CommandError::Refused(format!("{}: {error}", from.display())))?;
    let mut listed: Vec<Value> = Vec::new();
    if has("net_classes") {
        let mut sets: Vec<(String, Value)> = Vec::new();
        let mut count = 0;
        for key in ["net_settings.classes", "net_settings.netclass_patterns", "net_settings.netclass_assignments"] {
            if let Some(value) = source.get(key) {
                if key.ends_with("classes") {
                    count = value.as_array().map_or(0, Vec::len);
                }
                sets.push((key.to_string(), value.clone()));
            }
        }
        if sets.is_empty() {
            listed.push(part_row("net_classes", "not copied: the source has no net classes".to_string()));
        } else {
            commit.edit_project(|file| {
                for (path, value) in &sets {
                    file.set(path, value.clone());
                }
                Ok(())
            })?;
            listed.push(part_row("net_classes", format!("copied: {count} net classes")));
        }
    }
    if has("text_variables") {
        let mut merged = commit.project_file().map(|file| file.text_variables()).unwrap_or_default();
        let mut copied = 0;
        let mut skipped: Vec<&str> = Vec::new();
        for (name, value) in source.text_variables() {
            if name == "REV" || name == "REVISION" {
                skipped.push(if name == "REV" { "REV" } else { "REVISION" });
            } else {
                merged.insert(name, value);
                copied += 1;
            }
        }
        let note = if skipped.is_empty() { String::new() } else { format!(", skipped {}", skipped.join(", ")) };
        if copied == 0 {
            listed.push(part_row("text_variables", format!("not copied: the source has no text variables to copy{note}")));
        } else {
            commit.edit_project(|file| {
                file.set_text_variables(&merged);
                Ok(())
            })?;
            listed.push(part_row("text_variables", format!("copied: {copied} text variables{note}")));
        }
    }
    if has("board_setup") {
        match source.get("board.design_settings").cloned() {
            Some(mut value) => {
                let own = commit.project_file().ok().and_then(|file| file.get("board.design_settings.drc_exclusions").cloned());
                if let Some(settings) = value.as_object_mut() {
                    settings.remove("drc_exclusions");
                    settings.extend(own.map(|exclusions| ("drc_exclusions".to_string(), exclusions)));
                }
                commit.edit_project(|file| {
                    file.set("board.design_settings", value);
                    Ok(())
                })?;
                listed.push(part_row("board_setup", "copied: board setup".to_string()));
            }
            None => listed.push(part_row("board_setup", "not copied: the source has no board setup".to_string())),
        }
    }
    if has("rules_file") {
        let current = commit.design().drc_rules.as_deref();
        let generated = args.bool("replace_rules") && commit.project_file().ok().and_then(choice::read).is_some_and(|choice| {
            let copper = copper_of(choice.stackup);
            let rules = house_rules::rules_text(&choice.house().limits(copper), copper.layers);
            current == Some(rules.as_str())
        });
        if !rules_empty(current) && !generated {
            listed.push(part_row("rules_file", "kept: target already has rules".to_string()));
        } else {
            let rules_path = from.with_extension("kicad_dru");
            match std::fs::read_to_string(&rules_path) {
                Err(error) => listed.push(part_row("rules_file", format!("not copied: cannot read {}: {error}", rules_path.display()))),
                Ok(text) if rules_empty(Some(&text)) => listed.push(part_row("rules_file", "not copied: the source rules file is empty".to_string())),
                Ok(text) => {
                    commit.set_drc_rules(Some(text))?;
                    listed.push(part_row("rules_file", "copied: rules file".to_string()));
                }
            }
        }
    }
    if has("views") {
        let mut sets: Vec<(String, Value)> = Vec::new();
        for key in ["board.layer_presets", "board.viewports", "board.3dviewports"] {
            if let Some(value) = source.get(key) {
                sets.push((key.to_string(), value.clone()));
            }
        }
        if sets.is_empty() {
            listed.push(part_row("views", "not copied: the source has no layer or view presets".to_string()));
        } else {
            let count = sets.len();
            commit.edit_project(|file| {
                for (path, value) in &sets {
                    file.set(path, value.clone());
                }
                Ok(())
            })?;
            listed.push(part_row("views", format!("copied: {count} view settings")));
        }
    }
    if has("stackup") {
        match choice::read(&source) {
            Some(remembered) => {
                let id = remembered.stackup.id;
                apply_stackup(commit, remembered.stackup)?;
                commit.edit_project(|file| {
                    choice::write(file, remembered.stackup);
                    Ok(())
                })?;
                listed.push(part_row("stackup", format!("copied: {id}")));
            }
            None => listed.push(part_row("stackup", "not copied: the source board is not read".to_string())),
        }
    }
    commit.output(Value::Array(listed));
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use super::super::pcb_tests::{board_with_project, call};
    use super::super::{Applied, DocId, Engine};

    fn settings(engine: &Engine) -> BoardDesignSettings {
        BoardDesignSettings::load(engine.project.as_ref().map(|project| &project.file), engine.design().pcb())
    }

    fn project(engine: &Engine) -> &ProjectFile {
        &engine.project.as_ref().unwrap().file
    }

    fn rows(applied: &Applied) -> Vec<Value> {
        assert_eq!(applied.output.len(), 1, "the palette reads the first result");
        applied.output[0].as_array().expect("a list of rows").clone()
    }

    fn row<'a>(rows: &'a [Value], setting: &str) -> &'a Value {
        rows.iter().find(|row| row["setting"] == setting).unwrap_or_else(|| panic!("no {setting} row in {rows:#?}"))
    }

    fn part<'a>(rows: &'a [Value], name: &str) -> &'a Value {
        rows.iter().find(|row| row["part"] == name).unwrap_or_else(|| panic!("no {name} row in {rows:#?}"))
    }

    #[test]
    fn a_new_board_gets_the_house_minimums() {
        let mut engine = board_with_project("fab-new", "");
        let applied = engine
            .apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2", "apply": true, "mode": "new" }))])
            .unwrap();
        let now = settings(&engine);
        assert_eq!(now.track_min_width, 100_000);
        assert_eq!(now.min_clearance, 100_000);
        assert_eq!(now.vias_min_annular_width, 50_000);
        assert_eq!(now.vias_min_size, 250_000);
        assert_eq!(now.min_through_drill, 150_000);
        assert_eq!(now.hole_to_hole_min, 200_000);
        assert_eq!(now.copper_edge_clearance, 200_000);
        assert_eq!(now.solder_mask_min_width, 100_000);
        let board = engine.design().pcb();
        assert_eq!(board.copper_layer_count, 2);
        assert_eq!(board.design.board_thickness, Preset::find("jlcpcb-2").unwrap().thickness());
        let rules = engine.design().drc_rules.as_deref().expect("the house rules are written");
        assert!(rules.contains("(rule \"fab spacing\""), "{rules}");
        assert_eq!(choice::read(project(&engine)).unwrap().stackup.id, "jlcpcb-2");
        let listed = rows(&applied);
        assert_eq!(row(&listed, "board_stackup")["house"], json!("jlcpcb-2"));
        assert_eq!(row(&listed, "board_stackup")["action"], json!("applied"));
        assert_eq!(row(&listed, "min_track_width")["action"], json!("applied"));
        let remembered = engine
            .apply_batch(&[call("fab.apply_house", json!({ "apply": false }))])
            .unwrap();
        assert_eq!(row(&rows(&remembered), "min_track_width")["house"], json!(100_000));
    }

    #[test]
    fn a_preview_changes_nothing() {
        let mut engine = board_with_project("fab-preview", "");
        let before = engine.design().render(DocId::Board);
        let applied = engine
            .apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2", "mode": "new" }))])
            .unwrap();
        assert_eq!(engine.design().render(DocId::Board), before);
        let now = settings(&engine);
        assert_eq!(now.track_min_width, 200_000);
        assert_eq!(now.solder_mask_min_width, 0);
        assert!(engine.design().drc_rules.is_none());
        assert!(choice::read(project(&engine)).is_none());
        assert_eq!(row(&rows(&applied), "min_track_width")["action"], json!("would apply"));
    }

    #[test]
    fn an_existing_board_keeps_a_rule_the_user_changed() {
        let mut engine = board_with_project("fab-existing", "");
        engine
            .apply_batch(&[call("constraints.set", json!({ "min_track_width": 150_000, "min_clearance": 50_000 }))])
            .unwrap();
        let previewed = engine.apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2" }))]).unwrap();
        let listed = rows(&previewed);
        assert_eq!(row(&listed, "min_track_width")["action"], json!("kept"));
        assert_eq!(row(&listed, "min_track_width")["now"], json!(150_000));
        assert_eq!(row(&listed, "min_clearance")["action"], json!("kept, below the fab's limit"));
        engine
            .apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2", "apply": true }))])
            .unwrap();
        let now = settings(&engine);
        assert_eq!(now.track_min_width, 150_000);
        assert_eq!(now.min_clearance, 50_000);
        assert_eq!(now.vias_min_annular_width, 50_000);
    }

    #[test]
    fn a_rules_file_with_text_is_left_alone() {
        let mut engine = board_with_project("fab-rules", "");
        let mine = "(version 1)\n(rule \"mine\" (constraint clearance (min 0.3mm)))\n";
        engine.apply_batch(&[call("custom_rules.set", json!({ "text": mine }))]).unwrap();
        let applied = engine
            .apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2", "apply": true, "mode": "new" }))])
            .unwrap();
        assert_eq!(engine.design().drc_rules.as_deref(), Some(mine));
        assert_eq!(row(&rows(&applied), "rules file")["action"], json!("kept (it has your rules)"));
    }

    #[test]
    fn the_whole_apply_is_one_undo_step() {
        let mut engine = board_with_project("fab-undo", "");
        let before = engine.design().render(DocId::Board);
        engine
            .apply_batch(&[call("fab.apply_house", json!({ "stackup": "jlcpcb-2", "apply": true, "mode": "new" }))])
            .unwrap();
        engine.undo().unwrap();
        assert_eq!(engine.design().render(DocId::Board), before);
        let now = settings(&engine);
        assert_eq!(now.track_min_width, 200_000);
        assert_eq!(now.solder_mask_min_width, 0);
        assert!(engine.design().drc_rules.is_none());
        assert!(choice::read(project(&engine)).is_none());
    }

    #[test]
    fn the_layout_and_title_do_not_come_with_the_setup() {
        let directory = crate::test_ref::scratch("fab-copy-source");
        let mut source = ProjectFile::parse("{}").unwrap();
        source.set("sheets", json!(["source-sheet"]));
        source.set("net_settings.classes", json!([{ "name": "Default" }, { "name": "Power" }]));
        source.set("net_settings.netclass_patterns", json!([{ "pattern": "GND", "netclass": "Power" }]));
        source.set("text_variables", json!({ "AUTHOR": "Ada", "REV": "3", "REVISION": "x" }));
        source.set("board.design_settings", json!({ "rules": { "min_track_width": 0.33 }, "drc_exclusions": [["theirs", ""]] }));
        source.set("board.layer_presets", json!([{ "name": "Mine" }]));
        source.set("board.visible_layers", json!(["F.Cu"]));
        choice::write(&mut source, Preset::find("jlcpcb-2").unwrap());
        let from = directory.join("src.kicad_pro");
        std::fs::write(&from, source.write()).unwrap();
        let rules = "(version 1)\n(rule \"src\" (constraint clearance (min 0.25mm)))\n";
        std::fs::write(directory.join("src.kicad_dru"), rules).unwrap();

        let mut engine = board_with_project("fab-copy-target", "");
        engine
            .apply_batch(&[call("text_variables.set", json!({ "variables": { "REV": "9", "MINE": "keep" } }))])
            .unwrap();
        engine.project.as_mut().unwrap().file.set("board.design_settings.drc_exclusions", json!([["mine", ""]]));
        let sheets_before = project(&engine).get("sheets").cloned();
        let visible_before = project(&engine).get("board.visible_layers").cloned();
        let applied = engine
            .apply_batch(&[call("project.copy_setup", json!({ "from": from }))])
            .unwrap();
        let listed = rows(&applied);
        assert_eq!(part(&listed, "net_classes")["result"], json!("copied: 2 net classes"));
        let variables = part(&listed, "text_variables")["result"].as_str().unwrap().to_string();
        assert!(variables.starts_with("copied: 1 text variables"), "{variables}");
        assert!(variables.contains("skipped REV"), "{variables}");
        assert_eq!(part(&listed, "stackup")["result"], json!("copied: jlcpcb-2"));
        let file = project(&engine).clone();
        assert_eq!(file.get("kelvin.fab.stackup"), Some(&json!("jlcpcb-2")));
        assert_eq!(file.get("net_settings.classes").and_then(Value::as_array).map(Vec::len), Some(2));
        let kept = file.text_variables();
        assert_eq!(kept["AUTHOR"], "Ada");
        assert_eq!(kept["REV"], "9");
        assert_eq!(kept["MINE"], "keep");
        assert!(!kept.contains_key("REVISION"));
        assert_eq!(file.get("sheets").cloned(), sheets_before);
        assert_eq!(file.get("board.visible_layers").cloned(), visible_before);
        assert_eq!(file.get("board.layer_presets"), Some(&json!([{ "name": "Mine" }])));
        assert_eq!(settings(&engine).track_min_width, 330_000);
        assert_eq!(file.get("board.design_settings.drc_exclusions"), Some(&json!([["mine", ""]])), "exclusions belong to this layout");
        assert_eq!(engine.design().drc_rules.as_deref(), Some(rules));
        assert_eq!(engine.design().pcb().design.board_thickness, Preset::find("jlcpcb-2").unwrap().thickness());
        assert!(engine.design().pcb().footprints.is_empty());

        std::fs::write(directory.join("src.kicad_dru"), "(version 1)\n(rule \"other\" (constraint clearance (min 0.4mm)))\n").unwrap();
        let again = engine
            .apply_batch(&[call("project.copy_setup", json!({ "from": from, "parts": ["rules_file"] }))])
            .unwrap();
        assert_eq!(part(&rows(&again), "rules_file")["result"], json!("kept: target already has rules"));
        assert_eq!(engine.design().drc_rules.as_deref(), Some(rules));
        let forced = engine
            .apply_batch(&[call("project.copy_setup", json!({ "from": from, "parts": ["rules_file"], "replace_rules": true }))])
            .unwrap();
        assert_eq!(part(&rows(&forced), "rules_file")["result"], json!("kept: target already has rules"));
        assert_eq!(engine.design().drc_rules.as_deref(), Some(rules), "custom rules survive even with a remembered preset");
    }

    #[test]
    fn a_missing_copy_source_is_refused_by_name() {
        let mut engine = board_with_project("fab-copy-missing", "");
        let missing = crate::test_ref::scratch("fab-copy-missing-src").join("missing.kicad_pro");
        let error = engine
            .apply_batch(&[call("project.copy_setup", json!({ "from": missing }))])
            .unwrap_err();
        assert!(error.to_string().contains(&format!("cannot read {}:", missing.display())), "{error:?}");
    }
}
