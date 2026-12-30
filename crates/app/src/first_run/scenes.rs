use std::path::{Path, PathBuf};

use kelvin_ax::ax::{Client, Machine, Os};
use kelvin_engine::project::carry_over::{self, Failed, Ledger, Missing, MissingLibrary, Part, Parts, Problem, Report, Scan};
use kelvin_engine::project::library_table::LibraryTableType;
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::settings::settings_manager::Platform;
use kelvin_ax::talk::Talk;

use super::boards::{self, Thumbs};
use super::{Failure, FirstRun, Step, sample_agents};
use crate::ai_switch::Use;
use crate::connect_agents::Agents;
use crate::shell::State;

const KELVIN: &str = "/Applications/Kelvin.app/Contents/MacOS/kelvin";
const BOARDS: [(&str, &str); 3] = [("pic_programmer", "pic_programmer"), ("stickhub", "StickHub"), ("ecc83", "ecc83-pp")];
const CHANGED_KEYS: [&str; 3] = ["pcbnew.InteractiveRouter.SingleTrack\tQ\t", "pcbnew.InteractiveEdit.moveExact\tShift+Q\t", "common.Control.zoomFitScreen\tShift+Home\t"];

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap_or(path)).expect("scene first_run put: create fixture directory");
    std::fs::write(path, text).expect("scene first_run put: write fixture file");
}

fn projects() -> Vec<PathBuf> {
    BOARDS.iter().map(|(folder, name)| PathBuf::from(crate::test_ref::demo_for("first-run", &format!("{folder}/{name}.kicad_pro")))).collect()
}

fn table(kind: &str, names: &[&str]) -> String {
    let rows: String = names.iter().map(|name| format!("  (lib (name \"{name}\")(type \"KiCad\")(uri \"${{VENDOR}}/{name}\")(options \"\")(descr \"\"))\n")).collect();
    format!("({kind}_lib_table\n{rows})\n")
}

fn kicad_folder(home: &Path, version: &str, history: &str) {
    let folder = home.join("Library/Preferences/kicad").join(version);
    put(&folder.join("kicad_common.json"), "{\"meta\":{\"version\":4},\"environment\":{\"vars\":{\"MY_PARTS\":\"/Users/you/parts\",\"VENDOR\":\"/Users/you/vendor\"}}}");
    put(&folder.join("kicad.json"), &format!("{{\"system\":{{\"file_history\":[{history}]}}}}"));
    put(&folder.join("pcbnew.json"), "{\"appearance\":{\"color_theme\":\"Work\"}}");
    put(&folder.join("user.hotkeys"), &CHANGED_KEYS.join("\n"));
    put(&folder.join("colors/Dracula.json"), "{}");
    put(&folder.join("colors/Work.json"), "{}");
    put(&folder.join("sym-lib-table"), &table("sym", &["Sensors", "Power", "Connectors_Own"]));
    put(&folder.join("fp-lib-table"), &table("fp", &["Sensors", "Mechanical"]));
}

fn projects_history() -> String {
    projects().iter().map(|file| format!("\"{}\"", file.to_string_lossy().replace('\\', "/"))).collect::<Vec<_>>().join(",")
}

pub(super) fn fixtures(name: &str, versions: &[&str]) -> (Machine, PathBuf, PathBuf) {
    fixtures_with(name, versions, &projects_history())
}

fn fixtures_with(name: &str, versions: &[&str], history: &str) -> (Machine, PathBuf, PathBuf) {
    let home = crate::test_ref::scene_dir("first-run").join(name);
    let _ = std::fs::remove_dir_all(&home);
    for version in versions {
        kicad_folder(&home, version, history);
    }
    let mut machine = Machine::at(&home);
    machine.os = Os::Mac;
    machine.app_data = home.join("Library/Application Support");
    put(&Client::ClaudeCode.config(&machine), "{}");
    put(&home.join(".claude/settings.json"), "{}");
    put(&Client::Cursor.config(&machine), "{\n  \"mcpServers\": {}\n}\n");
    put(&home.join(".codex/config.toml"), "");
    let dir = home.join("settings");
    (machine, home, dir)
}

fn open(s: &mut State, name: &str, versions: &[&str]) {
    let (machine, home, dir) = fixtures(name, versions);
    let home_text = home.to_string_lossy().into_owned();
    let found = carry_over::scan(Platform::Mac, &|key| (key == "HOME").then(|| home_text.clone())).found;
    let mut open = FirstRun::new(dir, Environment::new(), Agents::of(machine, Some(KELVIN.to_owned()))).expect("an empty settings folder needs the first run");
    open.take_found(found);
    Thumbs::draw_now(&mut open.boards);
    s.open_first_run(open);
    boards::show_now(s);
}

fn at(s: &mut State, step: Step) {
    if let Some(open) = s.first_run.as_mut() {
        open.step = step;
    }
    sample_agents(s);
}

pub fn intro(s: &mut State) {
    kicad(s);
    s.start_intro();
}

pub fn kicad(s: &mut State) {
    open(s, "kicad", &["10.0"]);
}

pub fn choose_parts(s: &mut State) {
    kicad(s);
    s.first_run_toggle(Part::Keys);
    s.first_run_toggle(Part::Colours);
}

pub fn two_versions(s: &mut State) {
    open(s, "two-versions", &["10.0", "9.0"]);
    s.first_run_see_missing();
}

pub fn old_format(s: &mut State) {
    open(s, "old-format", &["9.0"]);
}

pub fn ai(s: &mut State) {
    kicad(s);
    at(s, Step::Ai);
}

pub fn no_ai(s: &mut State) {
    kicad(s);
    at(s, Step::Ai);
    s.first_run_use(Use::Off);
}

pub fn editor_only(s: &mut State) {
    ai(s);
    s.first_run_use(Use::Editor);
}

fn talking(s: &mut State, level: Talk) {
    kicad(s);
    at(s, Step::Talk);
    s.first_run_talk(level);
}

pub fn talk_new(s: &mut State) {
    talking(s, Talk::New);
}

pub fn talk(s: &mut State) {
    talking(s, Talk::Some);
}

pub fn talk_expert(s: &mut State) {
    talking(s, Talk::Expert);
}

pub fn board_list(s: &mut State) {
    kicad(s);
    at(s, Step::Boards);
}

pub fn second_board(s: &mut State) {
    board_list(s);
    s.first_run_pick_board(1);
    boards::show_now(s);
}

pub fn failed_part(s: &mut State) {
    kicad(s);
    if let Some(open) = s.first_run.as_mut() {
        open.failures = vec![Failure { what: "Settings".to_owned(), file: "/Users/you/Library/Preferences/kicad/10.0/pcbnew.json".to_owned(), cause: "Permission denied".to_owned(), part: None, agent: None }];
        open.step = Step::Failed;
    }
}

fn open_scan(s: &mut State, name: &str, scan: Scan, installed: Option<PathBuf>) {
    let (machine, _home, dir) = fixtures(name, &[]);
    let mut open = FirstRun::new(dir, Environment::new(), Agents::of(machine, Some(KELVIN.to_owned()))).expect("an empty settings folder needs the first run");
    open.take_scan(scan, installed);
    Thumbs::draw_now(&mut open.boards);
    s.open_first_run(open);
    boards::show_now(s);
}

fn empty_machine(name: &str) -> Machine {
    let home = crate::test_ref::scene_dir("first-run").join(name);
    put(&home.join(".kelvin-scene-home"), "");
    let mut machine = Machine::at(&home);
    machine.os = Os::Mac;
    machine.app_data = home.join("Library/Application Support");
    machine
}

pub fn no_agent_found(s: &mut State) {
    kicad(s);
    if let Some(open) = s.first_run.as_mut() {
        open.agents = Agents::of(empty_machine("no-agents-home"), Some(KELVIN.to_owned()));
    }
    at(s, Step::Ai);
}

pub fn replaces_entry(s: &mut State) {
    kicad(s);
    let machine = empty_machine("replaces-home");
    put(&Client::ClaudeCode.config(&machine), "{}");
    put(&machine.home.join(".claude/settings.json"), "{}");
    put(&Client::Cursor.config(&machine), "{\"mcpServers\":{\"kelvin\":{\"command\":\"/theirs/kelvin\",\"args\":[\"mcp\"]}}}");
    if let Some(open) = s.first_run.as_mut() {
        open.agents = Agents::of(machine, Some(KELVIN.to_owned()));
    }
    at(s, Step::Ai);
}

pub fn no_board(s: &mut State) {
    let (machine, home, dir) = fixtures_with("no-board", &["10.0"], "");
    let home_text = home.to_string_lossy().into_owned();
    let found = carry_over::scan(Platform::Mac, &|key| (key == "HOME").then(|| home_text.clone())).found;
    let mut open = FirstRun::new(dir, Environment::new(), Agents::of(machine, Some(KELVIN.to_owned()))).expect("an empty settings folder needs the first run");
    open.take_found(found);
    Thumbs::draw_now(&mut open.boards);
    s.open_first_run(open);
    boards::show_now(s);
    at(s, Step::Boards);
}

fn open_demo(s: &mut State) {
    let project = Path::new(crate::test_ref::demo_for("first-run", "pic_programmer/pic_programmer.kicad_pro"));
    let opened = crate::shell::open::open(project, s.look(), None).expect("the first-run scene opens the demo board");
    s.install(opened);
    s.manager.shown = false;
}

fn after_open(s: &mut State, ai: bool) {
    open_demo(s);
    let detail = if ai { "Kelvin added to 3 agents" } else { "AI is off" };
    s.say(crate::shell::feedback::Kind::Info, "pic_programmer opened", detail);
}

pub fn opened(s: &mut State) {
    after_open(s, true);
}

pub fn opened_no_ai(s: &mut State) {
    after_open(s, false);
}

pub fn opened_receipt(s: &mut State) {
    open_demo(s);
    let (_, board) = s.engine.as_ref().unwrap().design().board.as_ref().unwrap();
    let (footprints, layers) = (board.footprints.len(), board.copper_layer_count);
    crate::receipt::opened(s, "pic_programmer", 380, footprints, layers, Some(("KiCad 10.0".to_owned(), 3, false)));
}

pub fn checks_receipt(s: &mut State) {
    opened_receipt(s);
    crate::receipt::check_finished(s, 1800, 12);
}

pub fn none(s: &mut State) {
    open_scan(s, "none", Scan::default(), None);
}

pub fn none_installed(s: &mut State) {
    open_scan(s, "none-installed", Scan::default(), Some(PathBuf::from("/Applications/KiCad/KiCad.app")));
}

pub fn unreadable(s: &mut State) {
    open_scan(s, "unreadable", Scan { unreadable: vec![Problem::Unreadable { path: PathBuf::from("/Users/you/Library/Preferences/kicad/10.0"), error: "Permission denied".to_owned() }], ..Scan::default() }, None);
}

pub fn too_new(s: &mut State) {
    open_scan(s, "too-new", Scan { too_new: vec!["KiCad 11.0".to_owned()], ..Scan::default() }, None);
}

pub fn report(s: &mut State) {
    let (_machine, _home, dir) = fixtures("report", &[]);
    let ledger = Ledger {
        at: "2026-12-09_140300".to_owned(),
        source: PathBuf::from("/Users/you/Library/Preferences/kicad/10.0"),
        source_name: "KiCad 10.0".to_owned(),
        parts: Parts { settings: true, keys: true, colours: true, libraries: true },
        written: vec![PathBuf::from("kicad_common.json")],
        replaced: Vec::new(),
        fingerprints: Default::default(),
        report: Report {
            brought: vec![
                (Part::Settings, vec![PathBuf::from("kicad_common.json"), PathBuf::from("pcbnew.json")]),
                (Part::Colours, vec![PathBuf::from("colors/Dracula.json"), PathBuf::from("colors/Work.json")]),
                (Part::Libraries, vec![PathBuf::from("sym-lib-table"), PathBuf::from("fp-lib-table")]),
            ],
            failed: vec![Failed { part: Part::Keys, path: PathBuf::from("user.hotkeys"), error: "Permission denied".to_owned() }],
            left: vec!["Plugins and packages".to_owned(), "custom toolbars".to_owned()],
            library_failures: Vec::new(),
        },
        problems: Vec::new(),
        missing: vec![
            MissingLibrary { table: LibraryTableType::Symbol, nickname: "My Parts".to_owned(), uri: "${KICAD_USER_3D}/my-parts".to_owned(), expanded: PathBuf::from("/missing/my-parts"), because: Missing::VariableUnset("KICAD_USER_3D".to_owned()) },
            MissingLibrary { table: LibraryTableType::Footprint, nickname: "Vendor".to_owned(), uri: "/opt/vendor/footprints".to_owned(), expanded: PathBuf::from("/opt/vendor/footprints"), because: Missing::NotFound },
        ],
    };
    let open = FirstRun::report(dir, Environment::new(), ledger);
    s.open_first_run(open);
}

pub fn again(s: &mut State) {
    let (machine, home, dir) = fixtures("again", &["10.0"]);
    put(&dir.join("carry-over.json"), "{\"at\":\"2026-12-09 14:03\",\"source\":\"/kicad/10.0\",\"source_name\":\"KiCad 10.0\",\"parts\":{\"settings\":true,\"keys\":true,\"colours\":true,\"libraries\":true},\"written\":[],\"replaced\":[],\"fingerprints\":{},\"report\":{\"brought\":[],\"failed\":[],\"left\":[],\"library_failures\":[]},\"problems\":[],\"missing\":[]}");
    let home_text = home.to_string_lossy().into_owned();
    let found = carry_over::scan(Platform::Mac, &|key| (key == "HOME").then(|| home_text.clone())).found;
    let mut open = FirstRun::new_forced(dir, Environment::new(), Agents::of(machine, Some(KELVIN.to_owned())), true);
    open.take_found(found);
    Thumbs::draw_now(&mut open.boards);
    s.open_first_run(open);
    boards::show_now(s);
}
