use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod board_only;
mod schematic_only;

use super::palette::{Target, menubar};
use super::{State, View};

const EDITORS: [View; 4] = [View::Board, View::Schematic, View::Symbol, View::Footprint];

const EXCEPTIONS: [(&str, &str); 1] = [("pcbnew.EditorControl.rescueAutosave", "KiCad binds the action to no handler: the entry of the File menu does nothing there too")];

fn kicad_never_offers(id: &str, kind: &str) -> bool {
    match id {
        "eeschema.EditorControl.editPageNumber" => kind != "Sheet",
        "eeschema.InteractiveEdit.changeSymbol" | "eeschema.InteractiveEdit.updateSymbol" => kind != "Symbol",
        "eeschema.InteractiveEdit.swapUnitLabels" => true,
        "eeschema.InteractiveEdit.cleanupSheetPins" => kind == "Sheet",
        _ => false,
    }
}

pub(super) fn ledger_status() -> BTreeMap<String, String> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity");
    let mut status = BTreeMap::new();
    for number in ["02", "03", "04", "05"] {
        let file = std::fs::read_dir(&directory).expect("the ledger folder exists").flatten().map(|entry| entry.path()).find(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&format!("{number}-"))));
        let text = std::fs::read_to_string(file.expect("the ledger file exists")).expect("the ledger file reads");
        for line in text.lines().filter(|line| line.starts_with("| ")) {
            let cells: Vec<&str> = line.trim_end().trim_end_matches('|').split('|').skip(1).map(str::trim).collect();
            let Some(first) = cells.first() else { continue };
            if cells.len() < 8 {
                continue;
            }
            for name in first.split('`').skip(1).step_by(2).filter(|name| name.contains('.')) {
                status.insert(name.to_owned(), cells[6].to_owned());
            }
        }
    }
    status
}

#[test]
fn a_done_row_of_the_action_ledger_has_no_inert_entry_in_the_menu_bar_of_an_editor() {
    let status = ledger_status();
    assert!(status.len() > 800, "the ledger names {} actions", status.len());
    let mut s = State::blank();
    let mut inert = Vec::new();
    for view in EDITORS {
        s.set_view(view);
        for group in menubar::groups(&s, "") {
            for hit in group.hits {
                if let Target::Menu(name) = hit.target
                    && status.get(name).is_some_and(|status| status == "done")
                    && !EXCEPTIONS.iter().any(|(excepted, _)| *excepted == name)
                {
                    inert.push(format!("{view:?}/{}: {name}", group.title));
                }
            }
        }
    }
    assert!(inert.is_empty(), "rows that are `done` while their menu entry does nothing:\n{}", inert.join("\n"));
}

fn ids_of(s: &State, target: &Target) -> Vec<String> {
    match target {
        Target::Command(action) => {
            let mut of_action = s.keymap.binds.iter().filter(|bind| bind.action == *action);
            let in_view: Vec<String> = of_action.clone().filter(|bind| bind.scope.applies(s.area())).map(|bind| bind.id.to_owned()).collect();
            if in_view.is_empty() { of_action.next().map(|bind| bind.id.to_owned()).into_iter().collect() } else { in_view }
        }
        Target::Engine(name) => kelvin_engine::core::COMMANDS.iter().find(|def| def.name == *name).map(|def| def.kicad_actions.iter().map(|id| (*id).to_owned()).collect()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(super) const REACH_EDITORS: [(&str, View); 6] = [("board", View::Board), ("schematic", View::Schematic), ("symbol", View::Symbol), ("footprint", View::Footprint), ("gerber", View::Gerber), ("3d", View::Board3d)];

pub(super) fn kelvin_reach() -> BTreeMap<(&'static str, &'static str), BTreeSet<String>> {
    use super::tools::SheetDrawKind;
    let mut reach: BTreeMap<(&'static str, &'static str), BTreeSet<String>> = BTreeMap::new();
    let mut s = State::blank();
    s.ui.advanced.extra_zone_display_modes = true;
    for (editor, view) in REACH_EDITORS {
        s.set_view(view);
        let area = s.area();
        let mut menu_bar = BTreeSet::new();
        let mut inert = BTreeSet::new();
        for group in menubar::groups(&s, "") {
            for hit in group.hits {
                match &hit.target {
                    Target::Menu(name) => {
                        inert.insert((*name).to_owned());
                    }
                    target => menu_bar.extend(ids_of(&s, target)),
                }
            }
        }
        let context: BTreeSet<String> = match view {
            View::Board => super::palette::menu::context_menu_actions(&s, false).into_iter().map(str::to_owned).collect(),
            View::Schematic => super::palette::menu::context_menu_actions(&s, true).into_iter().map(str::to_owned).collect(),
            _ => BTreeSet::new(),
        };
        let hotkey: BTreeSet<String> = s.keymap.binds.iter().filter(|bind| bind.scope.applies(area) && !s.keymap.caps(bind.action).is_empty()).map(|bind| bind.id.to_owned()).collect();
        let mut palette: BTreeSet<String> = s.keymap.binds.iter().filter(|bind| bind.scope.applies(area)).map(|bind| bind.id.to_owned()).collect();
        palette.extend(kelvin_engine::core::COMMANDS.iter().flat_map(|def| def.kicad_actions.iter().map(|id| (*id).to_owned())));
        let id_of = |action| s.keymap.binding(action).id.to_owned();
        let toolbar: BTreeSet<String> = match view {
            View::Board => super::board_strip::GROUPS.iter().flat_map(|group| group.iter().map(|action| id_of(*action))).chain([id_of(super::keymap::Action::ClearSelection)]).collect(),
            View::Footprint => super::board_strip::FOOTPRINT_GROUPS.iter().flat_map(|group| group.iter().map(|action| id_of(*action))).chain(super::board_strip::FLYOUT.iter().flat_map(|(_, ids)| ids.iter().map(|id| (*id).to_owned()))).chain([id_of(super::keymap::Action::ClearSelection)]).collect(),
            View::Schematic => super::sheet_strip::GROUPS.iter().flat_map(|group| group.iter().map(|kind: &SheetDrawKind| id_of(kind.action()))).chain([id_of(super::keymap::Action::ClearSelection)]).collect(),
            View::Symbol => super::symbol_editor::strip::KINDS.iter().map(|kind| id_of(kind.action())).chain([id_of(super::keymap::Action::ClearSelection)]).collect(),
            _ => BTreeSet::new(),
        };
        for (way, ids) in [("menu bar", menu_bar), ("menu bar, inert", inert), ("context menu", context), ("hotkey", hotkey), ("palette", palette), ("toolbar", toolbar)] {
            reach.insert((editor, way), ids);
        }
    }
    reach
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app write_the_reach_of_kelvin_to_a_file -- --ignored"]
fn write_the_reach_of_kelvin_to_a_file() {
    let mut json = String::from("{\n");
    let reach = kelvin_reach();
    for (index, ((editor, way), ids)) in reach.iter().enumerate() {
        let list = ids.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>().join(", ");
        json.push_str(&format!("  \"{editor}|{way}\": [{list}]{}\n", if index + 1 == reach.len() { "" } else { "," }));
    }
    json.push('}');
    std::fs::write(std::env::temp_dir().join("kelvin-reach.json"), json).expect("write the reach file");
}

const RATCHET_WAYS: [&str; 2] = ["menu bar", "hotkey"];

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity/reach-open.txt")
}

fn documented_on_mac(id: &str) -> bool {
    cfg!(target_os = "macos") && matches!(id, "common.Control.zoomTool" | "common.SuiteControl.listHotKeys")
}

fn lacking_ways() -> BTreeMap<String, String> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity");
    let kicad: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(directory.join("kicad-reach.json")).expect("the KiCad reach file exists")).expect("the KiCad reach file is JSON");
    let status = ledger_status();
    let reach = kelvin_reach();
    let mut lacking = BTreeMap::new();
    for (id, per_editor) in kicad.as_object().expect("an object of action ids") {
        if status.get(id).is_none_or(|status| status != "done") || EXCEPTIONS.iter().any(|(excepted, _)| excepted == id) {
            continue;
        }
        for (editor, _) in REACH_EDITORS {
            for way in RATCHET_WAYS {
                let Some(source) = per_editor.get(editor).and_then(|ways| ways.get(way)).and_then(|source| source.as_str()) else { continue };
                if way == "hotkey" && documented_on_mac(id) {
                    assert!(reach[&(editor, "palette")].contains(id), "the reserved shortcut for {id} needs a palette command in {editor}");
                    continue;
                }
                if !reach.get(&(editor, way)).is_some_and(|ids| ids.contains(id)) {
                    lacking.insert(format!("{editor}|{way}|{id}"), source.to_owned());
                }
            }
        }
    }
    let page = super::keymap::editor::Editor::new();
    for (id, per_editor) in kicad.as_object().expect("an object of action ids") {
        if status.get(id).is_none_or(|status| status != "done") || EXCEPTIONS.iter().any(|(excepted, _)| excepted == id) {
            continue;
        }
        let Some(source) = REACH_EDITORS.iter().find_map(|(editor, _)| per_editor.get(*editor).and_then(|ways| ways.get("hotkey")).and_then(|source| source.as_str())) else { continue };
        if !page.store.actions.iter().any(|bound| bound.action.name == id.as_str() && bound.hot_key != 0) {
            lacking.insert(format!("all|hotkeys page|{id}"), source.to_owned());
        }
    }
    lacking
}

#[test]
fn the_ways_that_kicad_gives_a_done_row_and_kelvin_lacks_are_the_ones_listed_in_the_baseline() {
    let baseline: BTreeSet<String> = std::fs::read_to_string(baseline_path()).expect("the baseline exists").lines().filter_map(|line| line.split('\t').next()).map(str::to_owned).filter(|line| !line.is_empty()).collect();
    let lacking = lacking_ways();
    let found: BTreeSet<String> = lacking.keys().cloned().collect();
    let new: Vec<String> = found.difference(&baseline).map(|key| format!("{key} ({})", lacking[key])).collect();
    let closed: Vec<&String> = baseline.difference(&found).collect();
    assert!(new.is_empty(), "a row is `done` while Kelvin lacks the way that KiCad gives it: add the way, or set the row back to `partial` (editor|way|action, KiCad source):\n{}", new.join("\n"));
    for key in closed {
        super::gap_list::stale("docs/parity/reach-open.txt (run the ignored test write_the_reach_baseline)", key);
    }
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app write_the_reach_baseline -- --ignored"]
fn write_the_reach_baseline() {
    let text: String = lacking_ways().iter().map(|(key, source)| format!("{key}\t{source}\n")).collect();
    std::fs::write(baseline_path(), text).expect("write the baseline");
}

use crate::test_ref::pic_project as pic_project_path;

fn menu_lines(s: &State, rows: &[super::palette::menu::Row], depth: usize, lines: &mut Vec<String>) {
    use super::palette::menu::{Pick, Row};
    for row in rows {
        match row {
            Row::Separator => lines.push(format!("{}---", "  ".repeat(depth))),
            Row::Item { label, pick, disabled, .. } => {
                let ids = match pick {
                    Pick::Run(target) => ids_of(s, target).join(" "),
                    Pick::CancelTool => "cancel tool".to_owned(),
                    _ => String::new(),
                };
                lines.push(format!("{}{label} [{ids}]{}", "  ".repeat(depth), if disabled.is_some() { " (disabled)" } else { "" }));
            }
            Row::Project(project) => lines.push(project.title.clone()),
            Row::Heading(title) => lines.push((*title).to_owned()),
            Row::Submenu { title, rows } => {
                lines.push(format!("{}{title} >", "  ".repeat(depth)));
                menu_lines(s, rows, depth + 1, lines);
            }
        }
    }
}

fn context_menus_of_kelvin() -> BTreeMap<(&'static str, String), Vec<String>> {
    use std::collections::HashSet;
    let path = std::path::Path::new(pic_project_path());
    let mut s = State::blank();
    s.install(super::open::open(path, s.look(), None).expect("the project opens"));
    let mut found = BTreeMap::new();
    for (editor, view) in [("board", View::Board), ("schematic", View::Schematic), ("footprint", View::Footprint)] {
        s.set_view(view);
        s.set_selection(HashSet::new());
        let mut lines = Vec::new();
        menu_lines(&s, &super::palette::menu::rows(&s), 0, &mut lines);
        found.insert((editor, "(nothing selected)".to_owned()), lines);
        let everything = super::tools::Area::Rect { lo: kelvin_engine::geom::V2::new(i32::MIN, i32::MIN), hi: kelvin_engine::geom::V2::new(i32::MAX, i32::MAX), touching: false };
        let ids = super::tools::editor(&s).area(&s, &everything);
        let mut seen = BTreeSet::new();
        for id in ids {
            let design = s.engine.as_ref().expect("a project is open").design();
            let doc = if view == View::Schematic { (0..16).map(kelvin_engine::core::DocId::Screen).find(|doc| design.locate(*doc, id).is_some()) } else { Some(kelvin_engine::core::DocId::Board).filter(|doc| design.locate(*doc, id).is_some()) };
            let Some(slot) = doc.and_then(|doc| design.locate(doc, id)) else { continue };
            let kind = design.get(doc.expect("a document"), slot).kind();
            if !seen.insert(kind) {
                continue;
            }
            s.set_selection(HashSet::from([id]));
            let mut lines = Vec::new();
            menu_lines(&s, &super::palette::menu::rows(&s), 0, &mut lines);
            found.insert((editor, kind.to_owned()), lines);
        }
    }
    found
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app write_the_context_menus_of_kelvin_by_item_kind -- --ignored"]
fn write_the_context_menus_of_kelvin_by_item_kind() {
    let found = context_menus_of_kelvin();
    let mut out = serde_json::Map::new();
    for ((editor, kind), lines) in found {
        out.entry(editor.to_owned()).or_insert_with(|| serde_json::Value::Object(serde_json::Map::new())).as_object_mut().expect("an object").insert(kind, serde_json::json!(lines));
    }
    std::fs::write(std::env::temp_dir().join("kelvin-context.json"), serde_json::to_string_pretty(&serde_json::Value::Object(out)).expect("json")).expect("write the file");
}

const CONTEXT_KINDS: [(&str, &str, &[&str]); 14] = [
    ("board", "Footprint", &["footprint"]),
    ("board", "Track", &["segment", "arc"]),
    ("board", "Via", &["via"]),
    ("board", "Zone", &["zone"]),
    ("board", "Graphic shape", &["gr_line"]),
    ("board", "Text", &["gr_text"]),
    ("schematic", "Symbol", &["symbol"]),
    ("schematic", "Wire or bus", &["wire"]),
    ("schematic", "Label", &["label"]),
    ("schematic", "Sheet", &["sheet"]),
    ("schematic", "Junction", &["junction"]),
    ("schematic", "Text", &["text"]),
    ("schematic", "Graphic shape", &["polyline"]),
    ("footprint", "Footprint", &["footprint"]),
];

fn context_baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity/reach-context-open.txt")
}

fn lacking_in_context_menus() -> BTreeMap<String, String> {
    let found = context_menus_of_kelvin();
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity");
    let kicad: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(directory.join("kicad-context.json")).expect("the KiCad context file exists")).expect("the KiCad context file is JSON");
    let status = ledger_status();
    let mut lacking = BTreeMap::new();
    for (editor, kind, kelvin_kinds) in CONTEXT_KINDS {
        let Some(lines) = kelvin_kinds.iter().find_map(|name| found.get(&(editor, (*name).to_owned()))) else { continue };
        let mut mine: BTreeSet<String> = lines.iter().filter_map(|line| line.rsplit_once('[')).flat_map(|(_, ids)| ids.split(']').next().unwrap_or("").split(' ').map(str::to_owned).collect::<Vec<_>>()).collect();
        if editor == "board" || editor == "schematic" {
            mine.extend(super::palette::menu::context_menu_actions(&State::blank(), editor == "schematic").into_iter().map(str::to_owned));
        }
        let tokens: Vec<&str> = kicad[editor]["kinds"][kind].as_array().map(|tokens| tokens.iter().filter_map(|token| token.as_str()).collect()).unwrap_or_default();
        for entry in kicad[editor]["entries"].as_array().expect("an array of entries") {
            let (Some(id), true) = (entry["action"].as_str(), entry["selection"].as_bool().unwrap_or(false)) else { continue };
            let types: Vec<&str> = entry["types"].as_array().map(|types| types.iter().filter_map(|token| token.as_str()).collect()).unwrap_or_default();
            if (!types.is_empty() && !types.iter().any(|token| tokens.contains(token))) || status.get(id).is_none_or(|status| status != "done") || mine.contains(id) || (editor == "schematic" && kicad_never_offers(id, kind)) {
                continue;
            }
            lacking.insert(format!("{editor}|{kind}|{id}"), format!("{}:{}", entry["file"].as_str().unwrap_or(""), entry["line"]));
        }
    }
    lacking
}

#[test]
fn the_entries_of_a_context_menu_that_kicad_gives_an_item_kind_for_a_done_row_and_kelvin_lacks_are_the_ones_listed_in_the_baseline() {
    let lacking = lacking_in_context_menus();
    let baseline: BTreeSet<String> = std::fs::read_to_string(context_baseline_path()).expect("the baseline exists").lines().filter_map(|line| line.split('\t').next()).map(str::to_owned).filter(|line| !line.is_empty()).collect();
    let found: BTreeSet<String> = lacking.keys().cloned().collect();
    let new: Vec<String> = found.difference(&baseline).map(|key| format!("{key} ({})", lacking[key])).collect();
    let closed: Vec<&String> = baseline.difference(&found).collect();
    assert!(new.is_empty(), "a row is `done` while the context menu of an item kind lacks the entry that KiCad gives it: add the entry, or set the row back to `partial` (editor|kind|action, KiCad source):\n{}", new.join("\n"));
    for key in closed {
        super::gap_list::stale("docs/parity/reach-context-open.txt (run the ignored test write_the_context_baseline)", key);
    }
}

#[test]
#[ignore = "generator: cargo test -p kelvin-app --bin kelvin-app write_the_context_baseline -- --ignored"]
fn write_the_context_baseline() {
    let lacking = lacking_in_context_menus();
    let text: String = lacking.iter().map(|(key, source)| format!("{key}\t{source}\n")).collect();
    std::fs::write(context_baseline_path(), text).expect("write the baseline");
}

#[test]
fn the_probe_counts_no_context_menu_of_another_panel_and_no_commented_out_entry_for_the_board_editor() {
    let kicad: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(baseline_path().parent().unwrap().join("kicad-reach.json")).unwrap()).unwrap();
    let in_board_menu = |action: &str| kicad[action]["board"]["context menu"].is_string();
    assert!(!in_board_menu("pcbnew.InteractiveSelection.DeselectNet"), "the entry is commented out in pcb_selection_tool.cpp");
    assert!(!in_board_menu("pcbnew.PcbDesignBlockControl.saveBoardAsDesignBlock"), "the menu belongs to the design block panel");
    assert!(!in_board_menu("pcbnew.InteractiveDrawing.placeDesignBlock"), "the menu belongs to the design block panel");
    assert!(in_board_menu("pcbnew.InteractiveDrawing.placeLinkedDesignBlock"), "the entry of the selection tool stays");
}
