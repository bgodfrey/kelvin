use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use kelvin_engine::action::ACTIONS;
use kelvin_engine::core::{COMMANDS, ROUTE_STEPS};

use crate::fs_util::files_under;

const SOURCE_ROOTS: &[&str] = &["crates/app/src", "crates/app/tests", "crates/ax/src", "crates/cli/src", "crates/engine/src", "crates/engine/tests", "crates/render/src", "xtask/src"];
const KEYMAP: &str = "crates/app/src/shell/keymap.rs";
const MENU_TABLE: &str = "crates/app/src/shell/palette/menubar.rs";
const ACTION_FRAMEWORK: &str = "crates/engine/src/action/";
const APP: &str = "crates/app/";
const GATES: &str = "xtask/";
const THIS_FILE: &str = "xtask/src/action_audit.rs";
const TEST_MODULE: &str = "#[cfg(test)]\nmod tests {";
const VARIANT: &str = "Action::";
const VERDICTS: [&str; 3] = ["provable now", "present without a test", "absent"];
const KELVIN_NAMES: &[(&str, &str)] = &[
    ("pcbnew.InteractiveSelection.SelectConnection", "board.expand_connection"),
    ("eeschema.SymbolLibraryControl.editSymbol", "open_library_symbol"),
    ("eeschema.SymbolLibraryControl.copySymbol", "lib_symbol.text"),
    ("eeschema.SymbolLibraryControl.addSymbolToSchematic", "symbol.place"),
    ("eeschema.EditorControl.updateNetHighlighting", "cross_probe_net"),
    ("eeschema.EditorControl.angleSnapModeChanged", "sync_line_mode"),
    ("eeschema.Simulation.openWorkbook", "simulator_open_workbook"),
    ("eeschema.Simulation.runSimulation", "simulator_run"),
    ("eeschema.Simulation.stopSimulation", "simulator_stop"),
    ("eeschema.Simulation.editUserDefinedSignals", "simulator_add_user_signal"),
    ("eeschema.Simulation.showNetlist", "Bottom::Netlist"),
    ("eeschema.Simulator.exportPNG", "simulator_export_png"),
    ("eeschema.Simulator.exportCSV", "simulator_export_csv"),
    ("eeschema.Simulator.exportToClipboard", "simulator_export_clipboard"),
    ("eeschema.Simulator.exportPlotToSchematic", "simulator_export_schematic"),
    ("eeschema.Simulator.toggleSimSidePanel", "Panel::Side"),
    ("eeschema.Simulator.toggleSimConsole", "Panel::Console"),
    ("eeschema.Simulator.toggleLegend", "Panel::Legend"),
    ("eeschema.Simulator.toggleDottedSecondary", "Panel::Dotted"),
    ("eeschema.Simulator.toggleDarkModePlots", "Panel::Dark"),
    ("3DViewer.Control", "step_move"),
    ("gerbview.Control.layerChanged", "set_active_gerber"),
    ("gerbview.Control.loadZipFile", "read_zip"),
    ("gerbview.Control.loadGerbFiles", "open_files"),
    ("kicad.Control.viewDroppedGerbers", "drop_gerbers"),
    ("cvpcb.Control.SaveAssociationsToSchematic", "fp_save"),
    ("cvpcb.Control.SaveAssociationsToFile", "fp_save"),
    ("cvpcb.Control.GotoNextNA", "fp_step_unassigned"),
    ("cvpcb.Control.GotoPreviousNA", "fp_step_unassigned"),
    ("cvpcb.Control.FilterFPbyFPFilters", "fp_toggle_filter"),
    ("cvpcb.Control.FilterFPByPin", "fp_toggle_filter"),
    ("cvpcb.Control.FilterFPbyLibrary", "fp_pick_library"),
];

#[derive(Default)]
struct Evidence {
    literals: HashMap<String, String>,
    arms: HashMap<String, String>,
    variants: HashMap<String, String>,
    kelvin_names: HashMap<&'static str, String>,
}

impl Evidence {
    fn read(&mut self, text: &str, file: &str) {
        for (_, name) in KELVIN_NAMES {
            if !self.kelvin_names.contains_key(name) && text.contains(name) {
                self.kelvin_names.insert(*name, file.to_string());
            }
        }
        for line in text.lines() {
            for literal in line.split('"').skip(1).step_by(2) {
                self.literals.entry(literal.to_string()).or_insert_with(|| file.to_string());
            }
            let mut rest = line;
            while let Some(at) = rest.find(VARIANT) {
                let before = rest[..at].trim_end();
                let after = &rest[at + VARIANT.len()..];
                let end = after.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(after.len());
                let (variant, tail) = after.split_at(end);
                let tail = tail.strip_prefix('(').and_then(|inner| inner.split_once(')')).map_or(tail, |(_, tail)| tail).trim_start();
                if tail.starts_with("=>") || tail.starts_with('|') || tail.starts_with("if ") || before.ends_with('|') || before.ends_with("==") {
                    self.arms.entry(variant.to_string()).or_insert_with(|| file.to_string());
                }
                self.variants.entry(variant.to_string()).or_insert_with(|| file.to_string());
                rest = tail;
            }
        }
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

struct Sources {
    code: Evidence,
    tests: Evidence,
    gates: Evidence,
}

fn sources() -> Sources {
    let (mut code, mut tests, mut gates) = (Evidence::default(), Evidence::default(), Evidence::default());
    let root = root();
    let mut files: Vec<PathBuf> = SOURCE_ROOTS.iter().flat_map(|folder| files_under(&root.join(folder))).collect();
    files.retain(|path| path.extension().is_some_and(|extension| extension == "rs"));
    files.sort();
    for path in files {
        let file = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if file.starts_with(ACTION_FRAMEWORK) || file == KEYMAP || file == MENU_TABLE || file == THIS_FILE || file.ends_with("scenes.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
        if file.starts_with(GATES) {
            gates.read(&text, &file);
        } else if file.ends_with("tests.rs") || file.contains("/tests/") {
            tests.read(&text, &file);
        } else {
            let (before, after) = text.split_once(TEST_MODULE).unwrap_or((&text, ""));
            code.read(before, &file);
            tests.read(after, &file);
        }
    }
    Sources { code, tests, gates }
}

struct KeymapRow {
    variant: String,
    command: String,
}

fn keymap() -> HashMap<String, Vec<KeymapRow>> {
    let text = fs::read_to_string(root().join(KEYMAP)).unwrap_or_else(|error| panic!("{KEYMAP}: {error}"));
    let mut rows: HashMap<String, Vec<KeymapRow>> = HashMap::new();
    for line in text.lines() {
        let Some(row) = line.trim_start().strip_prefix("Row(Action::") else { continue };
        let variant: String = row.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let mut strings = row.split('"').skip(1).step_by(2);
        let (Some(action), Some(command)) = (strings.next(), strings.next()) else { continue };
        if !action.is_empty() {
            rows.entry(action.to_string()).or_default().push(KeymapRow { variant, command: command.to_string() });
        }
    }
    rows
}

struct Finding {
    verdict: usize,
    line: String,
}

fn judge(action: &str, surface: &str, keymap: &HashMap<String, Vec<KeymapRow>>, sources: &Sources) -> (usize, String) {
    let Sources { code, tests, gates } = sources;
    let counts = |file: &&String| surface != "app" || file.starts_with(APP);
    let command_test = |command: &str| tests.literals.get(command).or_else(|| gates.literals.get(command)).filter(counts);
    let commands = COMMANDS.iter().map(|def| (def.name, def.kicad_actions));
    let steps = ROUTE_STEPS.iter().map(|def| (def.name, def.kicad_actions));
    let commands: Vec<&str> = commands.chain(steps).filter(|(_, actions)| actions.contains(&action)).map(|(name, _)| name).collect();
    let rows = keymap.get(action).map(Vec::as_slice).unwrap_or_default();
    let mut registry = Vec::new();
    let mut handler = Vec::new();
    let mut test = Vec::new();
    for command in &commands {
        registry.push(format!("engine command `{command}`"));
        handler.push(format!("engine command `{command}`"));
        if let Some(file) = command_test(command) {
            test.push(format!("`{command}` in `{file}`"));
        }
    }
    for row in rows {
        registry.push(format!("keymap row `Action::{}`", row.variant));
        if let Some(file) = code.arms.get(&row.variant) {
            handler.push(format!("match arm in `{file}`"));
        }
        if !row.command.is_empty() {
            handler.push(format!("engine command `{}`", row.command));
            if let Some(file) = command_test(&row.command) {
                test.push(format!("`{}` in `{file}`", row.command));
            }
        }
        if let Some(file) = tests.variants.get(&row.variant).filter(counts) {
            test.push(format!("`Action::{}` in `{file}`", row.variant));
        }
    }
    for (_, name) in KELVIN_NAMES.iter().filter(|(kicad, _)| *kicad == action) {
        if let Some(file) = code.kelvin_names.get(name) {
            registry.push(format!("Kelvin's name `{name}` in `{file}`"));
            handler.push(format!("Kelvin's name `{name}` in `{file}`"));
        }
        if let Some(file) = tests.kelvin_names.get(name).filter(counts) {
            test.push(format!("`{name}` in `{file}`"));
        }
    }
    if let Some(file) = code.literals.get(action) {
        registry.push(format!("name in `{file}`"));
        if rows.is_empty() && commands.is_empty() {
            handler.push(format!("name in `{file}`"));
        }
    }
    if let Some(file) = tests.literals.get(action).filter(counts) {
        test.push(format!("name in `{file}`"));
    }
    let verdict = match (registry.is_empty() || handler.is_empty(), test.is_empty()) {
        (true, _) => 2,
        (false, true) => 1,
        (false, false) => 0,
    };
    let first = |list: &[String]| list.first().cloned().unwrap_or_else(|| "none".to_string());
    (verdict, format!("registry: {}; handler: {}; test: {}", first(&registry), first(&handler), first(&test)))
}

fn weight(size: &str) -> u32 {
    match size {
        "S" => 1,
        "M" => 3,
        "L" => 8,
        "XL" => 20,
        _ => 0,
    }
}

pub fn run() -> ExitCode {
    let sources = sources();
    let keymap = keymap();
    let mut findings = Vec::new();
    let mut tally: BTreeMap<(String, usize), (u32, u32)> = BTreeMap::new();
    let folder = root().join("docs/parity");
    let mut files: Vec<PathBuf> = fs::read_dir(&folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())).flatten().map(|entry| entry.path()).collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        for line in text.lines().filter(|line| line.starts_with("| ")) {
            let unescaped = line.replace("\\|", "\u{0}");
            let cells: Vec<&str> = unescaped.split('|').map(str::trim).collect();
            let [_, feature, _, stream, size, surface, _, status, ..] = cells.as_slice() else { continue };
            let Some(action) = feature.split('`').skip(1).step_by(2).find(|token| ACTIONS.iter().any(|action| action.name == *token)) else { continue };
            let (verdict, proof) = judge(action, surface, &keymap, &sources);
            let entry = tally.entry((status.to_string(), verdict)).or_default();
            entry.0 += 1;
            entry.1 += weight(size);
            if *status != "done" || verdict != 0 {
                findings.push(Finding { verdict, line: format!("{name}\t{status}\t{size}\t{surface}\t{stream}\t{action}\t{proof}") });
            }
        }
    }
    println!("action-audit: ledger rows that name a KiCad action, read against the code. A handler counts when an engine command lists the action, a match arm names its keymap variant, or the code holds the name that the table KELVIN_NAMES of this check gives for the action; the check does not read the handler. A `done` row is printed when it is not provable. A test counts when a test module or a test file names the action, its keymap variant or its command, or an xtask gate names its command; for a row of the app surface the test must be in the app crate. Scene files and the port of KiCad's action framework are not read.");
    for (index, verdict) in VERDICTS.iter().enumerate() {
        println!("\n== {verdict}");
        for finding in findings.iter().filter(|finding| finding.verdict == index) {
            println!("{}", finding.line);
        }
    }
    println!();
    for ((status, verdict), (rows, weight)) in &tally {
        println!("action-audit: {status}, {}: {rows} rows, weight {weight}", VERDICTS[*verdict]);
    }
    ExitCode::SUCCESS
}
