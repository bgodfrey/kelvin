use std::path::{Path, PathBuf};

use kelvin_ax::access::Level;
use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Map, Value, json};

use crate::mcp::ToolOutput;
use crate::session::{Session, output};

fn design_files(engine: &Engine) -> Vec<PathBuf> {
    let design = engine.design();
    let mut files: Vec<PathBuf> = engine.project.iter().map(|project| project.path.clone()).collect();
    if let Some((board, _)) = &design.board {
        files.push(board.clone());
        files.extend(["kicad_pro", "kicad_sch", "kicad_dru"].map(|extension| board.with_extension(extension)));
    }
    let sheets = design.schematic.iter().flat_map(|schematic| 0..schematic.screens.len());
    files.extend(sheets.map(|index| design.file(DocId::Screen(index)).to_path_buf()));
    files.extend(["sym-lib-table", "fp-lib-table"].map(|table| design.dir.join(table)));
    files.sort();
    files.dedup();
    files
}

fn source_digest(files: &[PathBuf], dir: &Path) -> Result<String, String> {
    let mut seen = String::new();
    for file in files {
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("{}: {error}", file.display())),
        };
        let name = file.strip_prefix(dir).unwrap_or(file).to_string_lossy().replace('\\', "/");
        seen.push_str(&format!("{name}\0{}\n", sha256_hex(&bytes)));
    }
    Ok(sha256_hex(seen.as_bytes()))
}

fn sheets_and_board(engine: &Engine) -> Vec<(String, DocId)> {
    let design = engine.design();
    design.documents().into_iter().filter(|doc| matches!(doc, DocId::Screen(_) | DocId::Board)).map(|doc| (design.name(doc), doc)).collect()
}

fn same_design(open: &Engine, saved: &Engine) -> Result<(), String> {
    if !saved.load_errors().is_empty() {
        return Err(format!("the saved files do not load cleanly: {}", saved.load_errors().join(" ")));
    }
    if !saved.modified().is_empty() {
        return Err("reading the saved files changes the design, so they are not what an export would use".to_owned());
    }
    let (documents, read) = (sheets_and_board(open), sheets_and_board(saved));
    if documents != read {
        return Err("the saved project holds other sheets or another board than the open design".to_owned());
    }
    if let Some((name, _)) = documents.iter().find(|(_, doc)| match doc {
        DocId::Board => !kelvin_engine::pcb::board_matches_after_reload(open.design().pcb(), saved.design().pcb()),
        _ => open.design().render(*doc) != saved.design().render(*doc),
    }) {
        return Err(format!("{name} read from disk differs from the open design"));
    }
    let variants = |engine: &Engine| {
        let design = engine.design();
        let board = design.board.as_ref().map(|(_, board)| board.current_variant.clone());
        let schematic = design.schematic.as_ref().map(|schematic| schematic.variants.get_current_variant().to_owned());
        (board, schematic)
    };
    if variants(open) != variants(saved) {
        return Err("the selected variant is not the one the saved files open with, so an export would use another variant".to_owned());
    }
    if open.project.as_ref().map(|project| &project.file) != saved.project.as_ref().map(|project| &project.file) {
        return Err("the saved project settings differ from the open design".to_owned());
    }
    if open.design().drc_rules != saved.design().drc_rules {
        return Err("the custom design rules on disk differ from the open design".to_owned());
    }
    Ok(())
}

fn stopped(reopen: &str, export: &str, why: impl Into<String>, source: Option<&str>) -> Value {
    let mut reply = json!({
        "delivered": false,
        "reopen": { "status": reopen },
        "readiness": { "status": "not_run" },
        "export": { "status": export },
        "why": why.into(),
    });
    if let Some(source) = source {
        reply["source_digest"] = json!(source);
    }
    reply
}

fn refused(why: impl Into<String>) -> Value {
    stopped("not_run", "not_run", why, None)
}

fn attempt(session: &Session, mut args: Map<String, Value>) -> Value {
    let expected = args.remove("expected_digest").filter(|value| !value.is_null());
    if let Err(failure) = session.access.level().require(Level::Project, "deliver") {
        return refused(failure.to_string());
    }
    let (Some(open), Some(path)) = (session.engine.as_ref(), session.opened.as_deref()) else {
        return refused("no saved project is open");
    };
    if open.modified().iter().any(|doc| !matches!(doc, DocId::Board | DocId::Screen(_))) {
        return refused("the design has unsaved changes; only saved files are delivered");
    }
    if !open.disk_changes().is_empty() {
        return refused("the files changed on disk since they were read or saved; open the project again");
    }
    if open.design().board.is_none() {
        return refused("the project has no board to export");
    }
    let (files, dir) = (design_files(open), open.design().dir.clone());
    let source = match source_digest(&files, &dir) {
        Ok(source) => source,
        Err(why) => return refused(why),
    };
    if let Some(expected) = expected
        && expected != source.as_str()
    {
        return refused("the saved files are not the ones expected_digest names; nothing was exported");
    }
    let unchanged = || match source_digest(&files, &dir) {
        Ok(now) if now == source => Ok(()),
        Ok(_) => Err("the saved files changed during delivery".to_owned()),
        Err(why) => Err(why),
    };
    let saved = match Engine::open(path) {
        Ok(mut saved) => {
            saved.set_run_job(open.run_job());
            saved
        }
        Err(error) => return stopped("failed", "not_run", error.to_string(), Some(&source)),
    };
    if let Err(why) = same_design(open, &saved).and_then(|()| unchanged()) {
        if session.has_unsaved() {
            return refused(format!("the design has unsaved changes. {why}"));
        }
        return stopped("failed", "not_run", why, Some(&source));
    }
    let mut reply = match kelvin_ax::publish_package(&saved, session.access.level(), &args, &source, unchanged) {
        Ok(reply) => reply,
        Err(failure) => return stopped("verified", "not_published", failure.to_string(), Some(&source)),
    };
    reply["delivered"] = json!(matches!(reply["export"]["status"].as_str(), Some("published" | "reused")));
    reply["reopen"] = json!({ "status": "verified" });
    reply["source_digest"] = json!(source);
    reply
}

pub(crate) fn deliver(session: &mut Session, args: Value) -> Result<ToolOutput, String> {
    let Value::Object(args) = args else { return Err("deliver takes an object with folder".to_owned()) };
    let mut retry = args.clone();
    let mut reply = attempt(session, args);
    let delivered = reply["delivered"] == true;
    reply["status"] = json!(if delivered { "delivered" } else { "not_delivered" });
    if !delivered && reply["readiness"]["status"] != "blocked" && let Some(source) = reply.get("source_digest") {
        retry.insert("expected_digest".to_owned(), source.clone());
        reply["retry"] = json!({ "deliver": retry });
    }
    output(reply)
}

#[cfg(test)]
mod tests {
    use kelvin_ax::access::{Access, Level};
    use kelvin_engine::core::{Call, Engine};
    use serde_json::{Value, json};

    use crate::session::Session;

    const BOARD: &str = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"11111111-1111-1111-1111-111111111111\")) (via (at 120 115) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (uuid \"33333333-3333-3333-3333-333333333333\")))";
    const SCHEMATIC: &str = "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"22222222-2222-2222-2222-222222222222\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))))";

    fn saved_project(name: &str) -> (std::path::PathBuf, Session) {
        let dir = crate::replay::scratch(name);
        std::fs::write(dir.join("t.kicad_pcb"), BOARD).unwrap();
        std::fs::write(dir.join("t.kicad_sch"), SCHEMATIC).unwrap();
        std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
        let board = dir.join("t.kicad_pcb");
        let session = Session::for_project(Some(Engine::open(&board).unwrap()), board.to_str());
        (dir, session)
    }

    fn deliver(session: &mut Session, args: Value) -> Value {
        serde_json::from_str(&super::deliver(session, args).unwrap().text).unwrap()
    }

    fn entries(folder: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder).map(|found| found.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn reload_ignores_regenerated_identity_but_checks_hidden_text_and_teardrop_copper() {
        use kelvin_engine::pcb::{board_matches_after_reload, parse_board};
        let body = r#"
            (footprint "Legacy" (layer "F.Cu") (at 108 105)
                (uuid "66666666-6666-6666-6666-666666666666")
                (fp_text user "Hidden" (at 0 0) (layer "F.Fab") (hide yes) (uuid "77777777-7777-7777-7777-777777777777")))
            (zone (net "") (layer "F.Cu") (hatch none 0.1) (priority 30001) (attr (teardrop (type padvia)))
                (polygon (pts (xy 101 102) (xy 102 102) (xy 101 103))))
            (zone (net "") (layer "F.Cu") (hatch none 0.1) (priority 30002) (attr (teardrop (type padvia)))
                (polygon (pts (xy 105 106) (xy 106 106) (xy 105 107))))"#;
        let read = |data: &str| parse_board(&format!("{} {data})", &BOARD[..BOARD.len() - 1])).unwrap();
        let live = read(body);
        let mut saved = read(body);
        saved.zones[0].uuid = live.zones[1].uuid;
        saved.zones[1].uuid = live.zones[0].uuid;
        assert!(board_matches_after_reload(&live, &saved));
        for edit in [body.replace("Hidden", "Revised"), body.replace("105 107", "105 108"), body.replace("77777777-", "77777770-")] {
            assert!(!board_matches_after_reload(&live, &read(&edit)), "{edit}");
        }
    }

    #[test]
    fn delivery_accepts_renumbered_nets_but_rejects_changed_copper() {
        let (dir, session) = saved_project("cli-deliver-net-order");
        drop(session);
        let file = dir.join("t.kicad_pcb");
        let tracks = r#"(footprint "Example" (layer "F.Cu") (at 108 105)
            (uuid "66666666-6666-6666-6666-666666666666")
            (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "A") (uuid "77777777-7777-7777-7777-777777777777"))
            (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net "Z") (uuid "88888888-8888-8888-8888-888888888888")))
            (segment (start 101 101) (end 102 101) (width 0.4) (layer "F.Cu") (net "Z") (uuid "44444444-4444-4444-4444-444444444444"))
            (segment (start 104 101) (end 105 101) (width 0.2) (layer "F.Cu") (net "A") (uuid "55555555-5555-5555-5555-555555555555"))"#;
        let input = format!("{} (net 1 \"Z\") (net 2 \"A\") {tracks})", &BOARD[..BOARD.len() - 1]);
        std::fs::write(&file, input).unwrap();
        let open = Engine::open(&file).unwrap();
        let text = open.design().render(kelvin_engine::core::DocId::Board);
        std::fs::write(&file, &text).unwrap();
        let saved = Engine::open(&file).unwrap();
        assert_ne!(text, saved.design().render(kelvin_engine::core::DocId::Board));
        super::same_design(&open, &saved).unwrap();
        for changed in [tracks.replace("0.4", "0.45"), tracks.replace("102 101", "103 101"), tracks.replace("(net \"Z\")", "(net \"A\")")] {
            std::fs::write(&file, format!("{} {changed})", &BOARD[..BOARD.len() - 1])).unwrap();
            assert!(super::same_design(&open, &Engine::open(&file).unwrap()).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_delivery_is_reused_on_retry_and_never_replaces_a_package() {
        let (dir, mut session) = saved_project("cli-deliver");
        std::fs::create_dir_all(dir.join("fab")).unwrap();
        std::fs::write(dir.join("fab/notes.txt"), "mine").unwrap();
        let first = deliver(&mut session, json!({ "folder": "fab", "view3d": false }));
        assert_eq!(first["export"]["status"], "published", "{first:#}");
        let folder = dir.join(first["export"]["folder"].as_str().unwrap());
        let again = deliver(&mut session, json!({ "folder": "fab", "view3d": false, "expected_digest": first["source_digest"] }));
        assert_eq!((&again["export"]["status"], &again["export"]["content_digest"]), (&json!("reused"), &first["export"]["content_digest"]), "{again:#}");
        std::fs::write(folder.join("cpl.csv"), "tampered").unwrap();
        let tampered = deliver(&mut session, json!({ "folder": "fab", "view3d": false }));
        assert_eq!((&tampered["delivered"], &tampered["export"]["status"]), (&json!(false), &json!("not_published")), "{tampered:#}");
        assert_eq!(std::fs::read(folder.join("cpl.csv")).unwrap(), b"tampered");
        assert_eq!(std::fs::read_to_string(dir.join("fab/notes.txt")).unwrap(), "mine");
        assert_eq!(entries(&dir.join("fab")).len(), 2, "no staging folder is left");
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_flat_delivery_fills_the_named_folder_and_never_touches_other_files() {
        let (dir, mut session) = saved_project("cli-deliver-flat");
        let out = dir.join("out/fab");
        std::fs::create_dir_all(&out).unwrap();
        let asked = json!({ "folder": "out/fab", "layout": "flat", "view3d": false, "bom_fields": ["Reference", "Value", "${QUANTITY}"] });
        let first = deliver(&mut session, asked.clone());
        assert_eq!((&first["export"]["status"], &first["export"]["folder"]), (&json!("published"), &json!("out/fab")), "{first:#}");
        assert_eq!(std::fs::read_to_string(out.join("bom.csv")).unwrap(), "\"Reference\",\"Value\",\"QUANTITY\"\n");
        assert!(out.join("cpl.csv").is_file() && out.join("delivery.json").is_file());
        assert_eq!(entries(&dir.join("out")), ["fab"], "no staging folder is left and nothing is nested");
        let again = deliver(&mut session, asked.clone());
        assert_eq!((&again["export"]["status"], &again["export"]["content_digest"]), (&json!("reused"), &first["export"]["content_digest"]), "{again:#}");

        let held = entries(&out);
        let other_columns = deliver(&mut session, json!({ "folder": "out/fab", "layout": "flat", "view3d": false }));
        assert_eq!(other_columns["delivered"], false, "{other_columns:#}");
        assert_eq!(std::fs::read_to_string(out.join("bom.csv")).unwrap(), "\"Reference\",\"Value\",\"QUANTITY\"\n");
        for (file, text) in [("bom.csv", "edited by hand"), ("notes.txt", "mine")] {
            let before = std::fs::read(out.join(file)).ok();
            std::fs::write(out.join(file), text).unwrap();
            let refused = deliver(&mut session, asked.clone());
            assert_eq!((&refused["delivered"], &refused["export"]["status"]), (&json!(false), &json!("not_published")), "{refused:#}");
            assert_eq!(std::fs::read_to_string(out.join(file)).unwrap(), text);
            match before {
                Some(bytes) => std::fs::write(out.join(file), bytes).unwrap(),
                None => std::fs::remove_file(out.join(file)).unwrap(),
            }
        }
        assert_eq!(entries(&out), held);
        assert_eq!(deliver(&mut session, asked)["export"]["status"], "reused");

        std::fs::create_dir_all(dir.join("mine")).unwrap();
        std::fs::write(dir.join("mine/keep.txt"), "keep").unwrap();
        std::fs::write(dir.join("plain-file"), "keep").unwrap();
        let project = entries(&dir);
        for folder in ["mine", "plain-file", "."] {
            let refused = deliver(&mut session, json!({ "folder": folder, "layout": "flat", "view3d": false }));
            assert_eq!(refused["delivered"], false, "{folder}: {refused:#}");
        }
        assert_eq!(entries(&dir), project);
        assert_eq!(entries(&dir.join("mine")), ["keep.txt"]);
        assert_eq!(std::fs::read_to_string(dir.join("plain-file")).unwrap(), "keep");
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_changed_after_the_save_are_not_delivered() {
        let (dir, mut session) = saved_project("cli-deliver-changed");
        let first = deliver(&mut session, json!({ "folder": "fab", "view3d": false }));
        assert_eq!(first["delivered"], true, "{first:#}");
        std::fs::write(dir.join("t.kicad_pcb"), BOARD.replace("140 130", "150 130")).unwrap();
        for args in [json!({ "folder": "next" }), json!({ "folder": "next", "expected_digest": first["source_digest"] })] {
            let refused = deliver(&mut session, args);
            assert_eq!((&refused["delivered"], &refused["export"]["status"]), (&json!(false), &json!("not_run")), "{refused:#}");
        }
        let mut reopened = Session::for_project(Some(Engine::open(&dir.join("t.kicad_pcb")).unwrap()), dir.join("t.kicad_pcb").to_str());
        let stale = deliver(&mut reopened, json!({ "folder": "next", "expected_digest": first["source_digest"] }));
        assert!(stale["why"].as_str().is_some_and(|why| why.contains("expected_digest")), "{stale:#}");
        assert!(!dir.join("next").exists());
        drop((session, reopened));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn delivery_needs_saved_files_and_the_right_to_write_them() {
        let (dir, mut session) = saved_project("cli-deliver-refused");
        session.access = Access::new(Level::Design);
        let low = deliver(&mut session, json!({ "folder": "fab" }));
        assert!(low["why"].as_str().is_some_and(|why| why.contains("needs level project")), "{low:#}");
        session.access = Access::new(Level::Project);
        let edit = [Call { command: "board.set_page_settings".to_owned(), args: json!({ "title": "unsaved" }) }];
        session.engine.as_mut().unwrap().apply_batch(&edit).unwrap();
        let unsaved = deliver(&mut session, json!({ "folder": "fab" }));
        assert!(unsaved["why"].as_str().is_some_and(|why| why.contains("unsaved")), "{unsaved:#}");
        for reply in [low, unsaved] {
            assert_eq!((&reply["delivered"], &reply["export"]["status"]), (&json!(false), &json!("not_run")), "{reply:#}");
        }
        assert!(!dir.join("fab").exists());
        session.engine.as_mut().unwrap().undo().unwrap();
        let restored = deliver(&mut session, json!({ "folder": "fab" }));
        assert_eq!(restored["delivered"], true, "{restored:#}");
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_blocked_preflight_publishes_nothing_and_leaves_no_staging_folder() {
        let (dir, _) = saved_project("cli-deliver-blocked");
        std::fs::write(dir.join("t.kicad_pcb"), BOARD.replace("Edge.Cuts\") (uuid", "F.Cu\") (uuid")).unwrap();
        let board = dir.join("t.kicad_pcb");
        let mut session = Session::for_project(Some(Engine::open(&board).unwrap()), board.to_str());
        for args in [json!({ "folder": "fab", "view3d": false }), json!({ "folder": "fab", "view3d": false, "house": "jlcpcb" })] {
            let blocked = deliver(&mut session, args);
            assert_eq!((&blocked["delivered"], &blocked["readiness"]["status"], &blocked["export"]["status"]), (&json!(false), &json!("blocked"), &json!("not_published")), "{blocked:#}");
        }
        let draft = deliver(&mut session, json!({ "folder": "fab", "drc": false }));
        assert_eq!(draft["delivered"], false, "{draft:#}");
        assert_eq!(entries(&dir.join("fab")), Vec::<String>::new());
        assert_eq!(deliver(&mut session, json!({ "folder": "../fab" }))["delivered"], false);
        drop(session);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
