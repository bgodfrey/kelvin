use std::path::PathBuf;

use kelvin_engine::pcb::track::BoardTrack;
use kelvin_plugins::{Mode, Registry, Script, Session};

use super::super::{State, View};
use super::run::Origin;
use super::{Panel, watch};

fn examples() -> PathBuf {
    if cfg!(debug_assertions) { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples") } else { PathBuf::from("crates/plugins/examples") }
}

fn installed(s: &mut State) {
    let registry = Registry::at(Some(examples()), std::env::temp_dir().join("kelvin-no-user-plugins"));
    s.native.adopt(watch::Found::of(&registry, Vec::new(), Vec::new()));
    s.native.watch = None;
    s.set_view(View::Board);
}

fn opened(s: &mut State, id: &str, values: &[(&str, &str)]) {
    installed(s);
    let mut panel = Panel::of(&s.native, id, None);
    for (name, value) in values {
        if let Some(field) = panel.fields.iter_mut().find(|field| field.param.name == *name) {
            field.text = rune::TextEdit::new(*value);
        }
    }
    s.native.panel = Some(panel);
}

fn ran(s: &mut State) {
    s.run_panel_plugin();
    while s.native.running() {
        s.step_plugin();
    }
}

fn from_the_project(s: &mut State, id: &str, manifest: &str, entry: &str, trusted: bool) {
    let root = std::env::temp_dir().join(format!("kelvin-scene-plugins-{id}"));
    let dir = root.join(id);
    if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("kelvin-plugin.toml"), manifest)).and_then(|()| std::fs::write(dir.join(entry), "")).is_err() {
        return;
    }
    if trusted && kelvin_plugins::trust(&dir).is_err() {
        return;
    }
    let registry = Registry::at(Some(root), std::env::temp_dir().join("kelvin-no-user-plugins"));
    s.native.adopt(watch::Found::of(&registry, Vec::new(), Vec::new()));
    s.native.watch = None;
    s.native.panel = Some(Panel::of(&s.native, id, None));
    s.ui.panels = true;
    s.set_view(View::Board);
}

const UPLOADER: &str = "id = \"fab-upload\"\nname = \"Fab upload\"\nversion = \"1.0.0\"\ndescription = \"Exports the board and sends it to the board house.\"\nentry = \"index.js\"\nmounts = [\"palette\", \"panel\"]\npermissions = [\"board.read\", \"files.write\", \"network\"]\n";

const CHECKER: &str = "id = \"bom-check\"\nname = \"BOM check\"\nversion = \"1.0.0\"\ndescription = \"Compares the BOM with a supplier list.\"\nruntime = \"python\"\nentry = \"check.py\"\nmounts = [\"palette\", \"panel\"]\npermissions = [\"board.read\", \"schematic.read\", \"files.read\"]\n";

const TIDY: &str = "id = \"silk-tidy\"\nname = \"Silkscreen tidy\"\nversion = \"1.0.0\"\ndescription = \"Hides the values of the chosen parts.\"\nentry = \"index.js\"\nmounts = [\"palette\", \"panel\"]\npermissions = [\"board.read\", \"board.write\", \"files.write\"]\n\n[[params]]\nname = \"refs\"\nkind = \"ref\"\ndefault = \"R*\"\n";

pub fn consent_js(s: &mut State) {
    from_the_project(s, "fab-upload", UPLOADER, "index.js", false);
}

pub fn consent_python(s: &mut State) {
    from_the_project(s, "bom-check", CHECKER, "check.py", false);
}

pub fn project_trusted(s: &mut State) {
    from_the_project(s, "silk-tidy", TIDY, "index.js", true);
}

pub fn palette(s: &mut State) {
    installed(s);
    s.ui.palette_open = true;
    s.ui.palette_index = 0;
    s.ui.query = rune::TextEdit::new("plugin");
}

pub fn form(s: &mut State) {
    opened(s, "via-stitch", &[]);
}

pub fn suggestions(s: &mut State) {
    opened(s, "via-stitch", &[("net", "V")]);
    if let Some(panel) = s.native.panel.as_mut() {
        panel.listing = Some(0);
    }
}

pub fn proposal(s: &mut State) {
    opened(s, "via-stitch", &[("min_layers", "1")]);
    ran(s);
}

pub fn failed(s: &mut State) {
    opened(s, "align-to-grid", &[]);
    ran(s);
}

pub fn aligned(s: &mut State) {
    opened(s, "align-to-grid", &[("refs", "*"), ("grid_mm", "2.54")]);
    ran(s);
    s.settle_proposal(true);
    while s.native.running() {
        s.step_plugin();
    }
}

pub fn sheet(s: &mut State) {
    s.set_view(View::Schematic);
    s.agents.seat(1, "Agent");
    let (reply, _) = std::sync::mpsc::channel();
    let code = "const parts = kelvin.symbols('R*').slice(0, 3); kelvin.apply(parts.map((p) => ({command: 'item.move', args: {ids: [p.id], dx: 508000}}))); return {moved: parts.map((p) => p.reference)}";
    s.plugin_agent_call(1, "execute", &serde_json::json!({ "code": code }), reply.into());
    while s.native.running() {
        s.step_plugin();
    }
    s.agent_status("execute".into());
}

pub fn running(s: &mut State) {
    opened(s, "via-stitch", &[]);
    let Some(engine) = s.engine.as_mut() else {
        eprintln!("kelvin: scene set-up plugin-running: no engine is open");
        return;
    };
    let Ok(session) = Session::start(engine, Script::agent("for (;;) {}", kelvin_plugins::Caller::User), Mode::Park) else {
        eprintln!("kelvin: scene set-up plugin-running: the plugin session did not start");
        return;
    };
    s.run_session(session, Origin::User { id: "via-stitch".into() }, "Via stitching".into(), "Via stitching".into());
}

fn built_in(s: &mut State, id: &str, values: &[(&str, &str)]) {
    s.set_view(View::Board);
    s.ui.panels = true;
    let mut panel = Panel::of(&s.native, id, None);
    for (name, value) in values {
        if let Some(field) = panel.fields.iter_mut().find(|field| field.param.name == *name) {
            field.text = rune::TextEdit::new(*value);
        }
    }
    s.native.panel = Some(panel);
}

fn looked(s: &mut State) {
    s.preview_now();
    s.show_whole_preview();
}

pub fn fence_preview(s: &mut State) {
    built_in(s, "via-stitch", &[("net", "GND"), ("along", "Selected trace"), ("offset_mm", "1")]);
    if let Some(id) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| board.tracks.iter().find_map(|track| match track {
        kelvin_engine::pcb::track::BoardTrack::Track(segment) if segment.mid.is_none() => Some(segment.uuid),
        _ => None,
    })) {
        s.set_selection([id].into_iter().collect());
    }
    looked(s);
}

pub fn fence_proposal(s: &mut State) {
    fence_preview(s);
    ran(s);
}

pub fn stitch_preview(s: &mut State) {
    built_in(s, "via-stitch", &[("net", "GND")]);
    looked(s);
}

pub fn trace_preview(s: &mut State) {
    let longest = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).and_then(|(_, board)| {
        let tracks = board.tracks.iter().filter_map(|item| match item {
            BoardTrack::Track(track) => Some((track.start.distance(track.end), track.uuid)),
            BoardTrack::Via(_) => None,
        });
        tracks.max_by(|a, b| a.0.total_cmp(&b.0))
    });
    s.set_selection(longest.into_iter().map(|(_, id)| id).collect());
    built_in(s, "trace-shape", &[("ends", "Truncate"), ("corners", "Adaptive miter")]);
    if let Some(field) = s.native.panel.as_mut().and_then(|panel| panel.fields.iter_mut().find(|field| field.param.name == "taper")) {
        field.on = true;
    }
    looked(s);
}

pub fn panel_preview(s: &mut State) {
    built_in(s, "panelizer", &[]);
    looked(s);
}

pub fn panel_scored(s: &mut State) {
    built_in(s, "panelizer", &[("separation", "V-score"), ("rows", "3")]);
    looked(s);
}

pub fn panel_written(s: &mut State) {
    built_in(s, "panelizer", &[]);
    ran(s);
}

pub fn fab_written(s: &mut State) {
    built_in(s, "fab-bundle", &[]);
    ran(s);
}

fn ordering(s: &mut State, house: &str) {
    built_in(s, "fab-bundle", &[("house", house)]);
    ran(s);
    let export = s.native.panel.as_ref().and_then(|panel| panel.said.as_ref()).and_then(|said| said.export.clone());
    match export {
        Some(export) => s.order_board(&export),
        None => eprintln!("kelvin: scene set-up order: the Fab Bundle wrote no report"),
    }
}

pub fn order_pcbway(s: &mut State) {
    ordering(s, "PCBWay");
}

pub fn order_jlcpcb(s: &mut State) {
    ordering(s, "JLCPCB");
}

pub fn part_form(s: &mut State) {
    built_in(s, "part-import", &[]);
}

pub fn assembly(s: &mut State) {
    s.show_assembly();
    let Some(first) = s.native.assembly.as_ref().and_then(|assembly| assembly.visible().first().copied()) else {
        eprintln!("kelvin: scene set-up assembly: no assembly lines are visible");
        return;
    };
    s.mark_line(first);
    let Some(second) = s.native.assembly.as_ref().and_then(|assembly| assembly.visible().get(1).copied()) else {
        eprintln!("kelvin: scene set-up assembly: fewer than two assembly lines are visible");
        return;
    };
    s.choose_line(second, None);
}

pub fn assembly_search(s: &mut State) {
    s.show_assembly();
    if let Some(assembly) = s.native.assembly.as_mut() {
        assembly.query = rune::TextEdit::new("U1");
    }
    s.typed();
}

pub fn assembly_nothing(s: &mut State) {
    s.show_assembly();
    if let Some(assembly) = s.native.assembly.as_mut() {
        assembly.query = rune::TextEdit::new("zzz");
    }
}
