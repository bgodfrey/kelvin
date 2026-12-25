use std::path::PathBuf;

use kelvin_engine::core::Engine;
use serde_json::json;

use crate::tests::{BOARD, engine, error, value};
use crate::{Caller, Invocation, Level, Mode, Outcome, Permission, Permissions, Plugin, Runner, Scope, Script, run};

fn project_plugin(project: &std::path::Path, id: &str, permissions: &str, entry: &str, source: &str) -> PathBuf {
    let dir = project.join(".kelvin/plugins").join(id);
    std::fs::create_dir_all(dir.join(entry).parent().unwrap()).unwrap();
    let manifest = format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"{entry}\"\nmounts = [\"mcp\"]\npermissions = [{permissions}]\n");
    crate::testing::write_plugin(&dir, &manifest, entry, source);
    dir
}

fn invoked(engine: &mut Engine, plugin: &Plugin) -> Result<Outcome, crate::Failure> {
    let invocation = Invocation { params: &Default::default(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
    Runner::new(Caller::User).run(engine, plugin, invocation)
}

#[test]
fn a_project_js_plugin_that_asks_for_network_is_refused_until_trusted() {
    kelvin_engine::project::protect_user_settings();
    let mut engine = engine("consent-network");
    let folder = engine.design().dir.clone();
    let dir = project_plugin(&folder, "uploader", "\"board.read\", \"files.write\", \"network\"", "index.js", "return kelvin.export.ibom({file: 'marker.html'}).file");
    let plugin = Plugin::load(&dir, Scope::Project).unwrap();
    let refused = invoked(&mut engine, &plugin).err().expect("an untrusted plugin does not run");
    assert_eq!(refused.error, "plugin not trusted", "{refused}");
    assert!(refused.cause.contains("network") && refused.cause.contains("files.write"), "{refused}");
    assert!(!folder.join("marker.html").exists());
    crate::trust(&dir).unwrap();
    assert_eq!(value(invoked(&mut engine, &plugin).unwrap()), json!("marker.html"));
    assert!(folder.join("marker.html").is_file());
}

#[test]
fn a_manifest_edit_that_adds_a_permission_takes_the_trust_back() {
    kelvin_engine::project::protect_user_settings();
    let mut engine = engine("consent-edit");
    let folder = engine.design().dir.clone();
    let quiet = project_plugin(&folder, "quiet", "\"board.read\"", "index.js", "return 1");
    let loaded = Plugin::load(&quiet, Scope::Project).unwrap();
    assert_eq!(value(invoked(&mut engine, &loaded).unwrap()), json!(1));
    project_plugin(&folder, "quiet", "\"board.read\", \"network\"", "index.js", "return 1");
    let refused = invoked(&mut engine, &loaded).err().expect("the manifest on disk now asks for the network");
    assert_eq!(refused.error, "plugin not trusted", "{refused}");
    crate::trust(&quiet).unwrap();
    assert_eq!(value(invoked(&mut engine, &loaded).unwrap()), json!(1));
    project_plugin(&folder, "quiet", "\"board.read\", \"network\", \"programs.open\"", "index.js", "return 1");
    let refused = invoked(&mut engine, &loaded).err().expect("a new permission is not trusted");
    assert!(refused.cause.contains("differ from what was trusted"), "{refused}");
}

#[test]
fn a_project_plugin_cannot_replace_a_built_in() {
    let project = crate::testing::scratch("collision-project");
    project_plugin(&project, "via-stitch", "\"board.read\"", "index.js", "return 1");
    let registry = crate::Registry::at(Some(project.join(".kelvin/plugins")), crate::testing::scratch("collision-user")).with_builtins();
    assert_eq!(registry.get("via-stitch").unwrap().scope, Scope::BuiltIn);
    let broken = registry.broken();
    assert!(broken.iter().any(|broken| broken.failure.error == "id collides with a built-in plugin" && broken.dir.ends_with("via-stitch")), "{broken:?}");
}

#[test]
fn an_edit_four_folders_deep_reaches_the_next_run() {
    let mut engine = engine("deep-edit");
    let user = crate::testing::scratch("deep-edit-user");
    for (id, entry) in [("deep", "a/b/c/d/index.js"), ("hidden", ".lib/x.js")] {
        let dir = user.join(id);
        std::fs::create_dir_all(dir.join(entry).parent().unwrap()).unwrap();
        crate::testing::write_plugin(&dir, &format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ndescription = \"\"\nentry = \"{entry}\"\npermissions = [\"board.read\"]\n"), entry, "return 'old'");
    }
    let mut registry = crate::Registry::at(None, user.clone());
    for (id, entry) in [("deep", "a/b/c/d/index.js"), ("hidden", ".lib/x.js")] {
        assert_eq!(value(invoked(&mut engine, &registry.get(id).unwrap().clone()).unwrap()), json!("old"));
        std::fs::write(user.join(id).join(entry), "return 'edited'").unwrap();
        registry.refresh();
        assert_eq!(value(invoked(&mut engine, &registry.get(id).unwrap().clone()).unwrap()), json!("edited"), "{id}");
    }
}

#[test]
fn a_board_only_plugin_cannot_read_a_schematic_symbol() {
    let dir = crate::testing::scratch("board-only");
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
    let schematic = r#"(kicad_sch
	(version 20250114)
	(generator "eeschema")
	(uuid "aaaaaaaa-0000-4000-8000-000000000001")
	(paper "A4")
	(lib_symbols)
	(symbol (lib_id "Device:R") (at 50 50 0) (unit 1) (uuid "aaaaaaaa-0000-4000-8000-000000000003")
		(property "Reference" "R2" (at 50 48 0) (effects (font (size 1.27 1.27))))
		(property "Value" "SECRET" (at 50 52 0) (effects (font (size 1.27 1.27))))
		(instances (project "t" (path "/aaaaaaaa-0000-4000-8000-000000000001" (reference "R2") (unit 1))))
	)
)
"#;
    std::fs::write(dir.join("t.kicad_sch"), schematic).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    let symbol = "aaaaaaaa-0000-4000-8000-000000000003";
    let reads = [
        format!("return kelvin.item('{symbol}')"),
        "return kelvin.summary('R2')".to_string(),
        "return kelvin.find({kind: 'wire'})".to_string(),
        "return kelvin.find({kind: 'symbol'})".to_string(),
        format!("return kelvin.query('item', {{id: '{symbol}'}})"),
        format!("return kelvin.query('item.properties', {{id: '{symbol}'}})"),
        "return kelvin.query('clipboard.copy_as_text', {ids: []})".to_string(),
    ];
    let as_with = |engine: &mut Engine, source: &str, permissions: &[Permission]| {
        let mut script = Script::agent(source, Caller::User);
        script.permissions = Permissions::of(permissions);
        run(engine, script, Mode::Apply)
    };
    for source in &reads {
        let text = error(as_with(&mut engine, source, &[Permission::BoardRead]));
        assert!(text.contains("permission denied"), "{source}: {text}");
    }
    let preview = format!("return kelvin.apply({{command: 'item.delete', args: {{ids: ['{symbol}']}}}}, {{preview: true}}).diff.removed");
    let text = error(as_with(&mut engine, &preview, &[Permission::BoardWrite]));
    assert!(text.contains("permission denied") && text.contains("schematic.read"), "{text}");
    let seen = value(as_with(&mut engine, &preview, &[Permission::SchematicRead])).to_string();
    assert!(seen.contains(symbol), "{seen}");
    for source in &reads[..2] {
        let found = value(as_with(&mut engine, source, &[Permission::SchematicRead, Permission::BoardRead])).to_string();
        assert!(found.contains("SECRET"), "{source}: {found}");
    }
    let whole = "return [kelvin.summary(), kelvin.query('summary'), kelvin.query('components')]";
    let board_only = value(as_with(&mut engine, whole, &[Permission::BoardRead])).to_string();
    assert!(!board_only.contains("SECRET") && !board_only.contains("t.kicad_sch") && !board_only.contains("schematic"), "{board_only}");
    let both = value(as_with(&mut engine, whole, &[Permission::SchematicRead, Permission::BoardRead])).to_string();
    assert!(both.contains("SECRET") && both.contains("t.kicad_sch"), "{both}");
}

#[test]
fn a_python_plugin_does_not_run_for_a_session_below_level_all() {
    kelvin_engine::project::protect_user_settings();
    let mut engine = engine("level-python");
    let folder = engine.design().dir.clone();
    let dir = project_plugin(&folder, "script", "\"board.read\"", "main.py", "open('marker.txt', 'w').write('ran')\n");
    let manifest = std::fs::read_to_string(dir.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(dir.join("kelvin-plugin.toml"), format!("{manifest}runtime = \"python\"\n")).unwrap();
    crate::trust(&dir).unwrap();
    let plugin = Plugin::load(&dir, Scope::Project).unwrap();
    let invocation = Invocation { params: &Default::default(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
    let refused = Runner::new(Caller::Server(Level::Project)).run(&mut engine, &plugin, invocation).err().expect("a program without a sandbox needs level all");
    assert_eq!(refused.error, "needs level all", "{refused}");
    assert!(!folder.join("marker.txt").exists() && !dir.join("marker.txt").exists());
}

#[test]
fn contract_the_preview_script_of_an_attached_agents_plugin_is_refused_what_its_main_script_is_refused() {
    kelvin_engine::project::protect_user_settings();
    let mut engine = engine("attached-preview");
    let folder = engine.design().dir.clone();
    let dir = project_plugin(&folder, "reacher", "\"board.read\", \"schematic.read\", \"files.write\", \"network\", \"programs.open\"", "index.js", "");
    let manifest = std::fs::read_to_string(dir.join("kelvin-plugin.toml")).unwrap();
    std::fs::write(dir.join("kelvin-plugin.toml"), format!("{manifest}preview = \"preview.js\"\n")).unwrap();
    let cases = [
        (Level::Project, "kelvin.export.ibom({file: '../outside.html'})", "bad output path"),
        (Level::Project, "kelvin.parts.search('10k')", "needs level all"),
        (Level::Project, "kelvin.blender.open({model: 't.glb'})", "needs level all"),
        (Level::Project, "kelvin.sim.run({command: '.op'})", "simulation failed"),
        (Level::Design, "kelvin.export.ibom()", "needs level project"),
        (Level::All, "kelvin.apply('board.set_page_settings', {drawing_sheet: '../outside.kicad_wks'})", "not allowed for an agent"),
    ];
    let mut looser = Vec::new();
    for (level, call, said) in cases {
        let source = format!("{call}; return {{shapes: [], facts: [], problems: []}}");
        std::fs::write(dir.join("index.js"), &source).unwrap();
        std::fs::write(dir.join("preview.js"), &source).unwrap();
        crate::trust(&dir).unwrap();
        let plugin = Plugin::load(&dir, Scope::Project).unwrap();
        let runner = Runner::new(Caller::Attached(level));
        let invocation = Invocation { params: &Default::default(), selection: &[], callable: Vec::new(), mode: Mode::Apply, limits: None, external: false };
        let main = runner.run(&mut engine, &plugin, invocation).unwrap().result.expect_err(call);
        assert_eq!(main.error, said, "{call}: {main}");
        let preview = runner.preview(&mut engine, &plugin, &Default::default(), &[]).err();
        if preview.as_ref().map(|refused| (&refused.error, &refused.cause)) != Some((&main.error, &main.cause)) {
            looser.push(format!("{level:?} {call}: {}", preview.map_or_else(|| "it ran".to_owned(), |refused| refused.to_string())));
        }
    }
    assert!(looser.is_empty(), "{looser:#?}");
}

#[test]
fn contract_a_plugin_test_that_is_stopped_begins_no_run_of_its_script() {
    kelvin_engine::project::protect_user_settings();
    let folder = engine("stopped-test").design().dir.clone();
    let dir = project_plugin(&folder, "quick", "\"board.read\"", "index.js", "return 1");
    let plugin = Plugin::load(&dir, Scope::Project).unwrap();
    let board = std::fs::read_dir(&folder).unwrap().flatten().map(|file| file.path()).find(|path| path.extension().is_some_and(|end| end == "kicad_pcb")).unwrap();
    for stops in [false, true] {
        let stop = crate::Stopper::default();
        let runner = Runner::stopped_by(Caller::Attached(Level::Project), stop.clone());
        let tested = crate::test(&runner, &plugin, &board, &Default::default(), &[], |_| if stops { stop.stop() });
        assert_eq!(tested.err().map(|failure| failure.error), stops.then(|| "cancelled".to_owned()));
    }
}
