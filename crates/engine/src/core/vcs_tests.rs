use serde_json::{Value, json};

use super::sheet_fixture_tests::{open_sheet, write_sheet};
use super::*;

fn project(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("vcs-core-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    open_sheet(&dir.join("t.kicad_sch"), "aaaaaaaa-0000-4000-8000-0000000000ff", "", "")
}

fn run(engine: &Engine, name: &str, args: Value) -> Value {
    vcs_command(Some(engine), name, &args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn paths(value: &Value) -> Vec<&str> {
    value["files"].as_array().unwrap().iter().map(|file| file["path"].as_str().unwrap()).collect()
}

#[test]
fn the_commands_and_queries_drive_a_repository_of_the_project() {
    let engine = project("flow");
    assert_eq!(engine.query("vcs.repository", &json!({})).unwrap()["repository"], false);
    assert!(matches!(engine.query("vcs.log", &json!({})), Err(CommandError::Refused(_))));
    assert_eq!(run(&engine, "vcs.init", json!({}))["success"], true);
    assert_eq!(run(&engine, "vcs.init", json!({}))["result"], "already_exists");
    assert_eq!(engine.query("vcs.repository", &json!({})).unwrap()["repository"], true);

    let changes = engine.query("vcs.changes", &json!({})).unwrap();
    assert_eq!(paths(&changes), [".gitignore", "t.kicad_pro", "t.kicad_sch"]);
    assert_eq!(run(&engine, "vcs.add", json!({ "paths": ["t.kicad_pro"] }))["done"], json!(["t.kicad_pro"]));
    let committed = run(
        &engine,
        "vcs.commit",
        json!({ "paths": [".gitignore", "t.kicad_sch"], "message": "First\n\nBody", "author_name": "Ada", "author_email": "ada@example.com" }),
    );
    let head = committed["head"].as_str().unwrap().to_string();
    assert_eq!(committed["branch"], engine.query("vcs.repository", &json!({})).unwrap()["branch"]);

    let log = engine.query("vcs.log", &json!({})).unwrap();
    let commits = log["commits"].as_array().unwrap();
    assert_eq!((commits.len(), commits[0]["first_line"].as_str(), commits[0]["author"].as_str()), (1, Some("First"), Some("Ada")));
    assert!(commits[0]["hash"].as_str().unwrap().starts_with(&head));

    let status = engine.query("vcs.status", &json!({})).unwrap();
    assert!(status["files"].as_array().unwrap().iter().all(|file| file["status"] == "current"));
    run(&engine, "vcs.branch", json!({ "name": "topic" }));
    run(&engine, "vcs.switch", json!({ "name": "topic" }));
    let branches = engine.query("vcs.branches", &json!({})).unwrap();
    assert_eq!(branches["current"], "topic");
    assert!(branches["branches"].as_array().unwrap().len() >= 1);
    assert!(engine.query("vcs.diff", &json!({ "from": "HEAD", "to": "HEAD" })).unwrap()["files"].as_array().unwrap().is_empty());
}

#[test]
fn a_repository_command_needs_arguments_and_an_open_project() {
    let engine = project("refuse");
    assert!(matches!(vcs_command(Some(&engine), "vcs.commit", &json!({})), Err(CommandError::Argument { .. })));
    assert!(matches!(vcs_command(Some(&engine), "vcs.add", &json!({ "paths": ["t.kicad_sch"] })), Err(CommandError::Refused(_))));
    assert!(matches!(vcs_command(None, "vcs.init", &json!({})), Err(CommandError::Refused(_))));
    assert!(matches!(vcs_command(None, "vcs.nothing", &json!({})), Err(CommandError::UnknownCommand(_))));
}

#[test]
fn a_project_in_a_subfolder_keeps_its_neighbours_and_gets_no_success_for_nothing() {
    let root = crate::test_ref::scratch("vcs-core-subfolder");
    let dir = root.join("demo");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.kicad_pro"), "{}\n").unwrap();
    write_sheet(&dir.join("t.kicad_sch"), "aaaaaaaa-0000-4000-8000-0000000000ff", "", "");
    std::fs::write(root.join("neighbour.txt"), "committed\n").unwrap();
    let git = crate::vcs::Git::new(&root);
    git.run(&["init", "--quiet"]).unwrap();
    git.run(&["config", "core.autocrlf", "false"]).unwrap();
    let engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    let first = json!({ "paths": ["demo/t.kicad_pro", "neighbour.txt"], "message": "First", "author_name": "Ada", "author_email": "ada@example.com" });
    let head = run(&engine, "vcs.commit", first.clone())["head"].clone();

    assert!(matches!(vcs_command(Some(&engine), "vcs.commit", &first), Err(CommandError::Refused(_))));
    assert_eq!(engine.query("vcs.repository", &json!({})).unwrap()["head"], head);

    std::fs::write(dir.join("t.kicad_pro"), "changed\n").unwrap();
    std::fs::write(root.join("neighbour.txt"), "changed\n").unwrap();
    run(&engine, "vcs.revert", json!({ "paths": [] }));
    assert_eq!(std::fs::read_to_string(dir.join("t.kicad_pro")).unwrap(), "{}\n");
    assert_eq!(std::fs::read_to_string(root.join("neighbour.txt")).unwrap(), "changed\n");

    assert!(matches!(vcs_command(Some(&engine), "vcs.remove", &json!({ "delete_history": true })), Err(CommandError::Refused(_))));
    assert!(root.join(".git").is_dir());
}

#[test]
fn the_local_history_commands_snapshot_and_restore_the_project() {
    let engine = project("history");
    let dir = engine.design().dir.clone();
    assert_eq!(run(&engine, "vcs.history_snapshot", json!({ "title": "v1" }))["committed"], true);
    let first = engine.query("vcs.history", &json!({})).unwrap()["snapshots"][0]["hash"].as_str().unwrap().to_string();
    std::fs::write(dir.join("t.kicad_sch"), "(kicad_sch changed)\n").unwrap();
    assert_eq!(run(&engine, "vcs.history_snapshot", json!({ "title": "v2" }))["committed"], true);
    assert_eq!(run(&engine, "vcs.history_snapshot", json!({ "title": "v3" }))["committed"], false);
    assert_eq!(engine.query("vcs.history", &json!({})).unwrap()["snapshots"].as_array().unwrap().len(), 2);
    run(&engine, "vcs.history_restore", json!({ "hash": first }));
    assert!(std::fs::read_to_string(dir.join("t.kicad_sch")).unwrap().starts_with("(kicad_sch (version"));
    assert_eq!(run(&engine, "vcs.history_tag_save", json!({}))["tagged"], true);
    assert!(matches!(vcs_command(Some(&engine), "vcs.history_restore", &json!({ "hash": "nope" })), Err(CommandError::Refused(_))));
}

#[test]
fn a_call_without_the_engine_answers_every_query_as_the_engine_does() {
    let engine = project("call");
    run(&engine, "vcs.init", json!({}));
    run(&engine, "vcs.commit", json!({ "paths": [".gitignore", "t.kicad_pro", "t.kicad_sch"], "message": "First", "author_name": "Ada", "author_email": "ada@example.com" }));
    let project = VcsProject::of(&engine);
    for def in VCS_QUERIES {
        let args = if def.name == "vcs.pcb_merge" { json!({ "path": "t.kicad_pcb" }) } else { json!({}) };
        let by_engine = engine.query(def.name, &args).map_err(|error| error.to_string());
        let by_call = vcs_call(Some(&project), def.name, &args).map_err(|error| error.to_string());
        assert_eq!(by_call, by_engine, "{}", def.name);
    }
    assert!(matches!(vcs_call(None, "vcs.status", &json!({})), Err(CommandError::Refused(_))));
}

#[test]
fn a_remote_with_a_password_or_key_checks_its_sign_in_before_it_changes_anything() {
    let engine = project("signin");
    run(&engine, "vcs.init", json!({}));
    let refused = |args: Value| match vcs_command(Some(&engine), "vcs.remote", &args) {
        Err(CommandError::Refused(message)) => message,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(refused(json!({ "url": "https://example.com/x.git", "password": "secret" })).contains("user name"));
    assert!(refused(json!({ "url": "git@example.com:x.git", "ssh_key": "C:/no/such/key" })).contains("cannot be read"));
    let not_a_key = crate::test_ref::scratch("vcs-not-a-key").join("key");
    std::fs::write(&not_a_key, "hello\n").unwrap();
    assert!(refused(json!({ "url": "git@example.com:x.git", "ssh_key": not_a_key.to_string_lossy() })).contains("not a valid SSH private key"));
    let repository = engine.query("vcs.repository", &json!({})).unwrap();
    assert_eq!(repository["has_remote"], false, "a refused sign-in leaves the repository without a remote");

    assert_eq!(run(&engine, "vcs.remote", json!({ "url": "https://example.com/x.git", "username": "ada" }))["origin"], "https://ada@example.com/x.git");
    let repository = engine.query("vcs.repository", &json!({})).unwrap();
    assert_eq!((repository["connection"].as_str(), repository["remote_user"].as_str(), repository["has_password"].as_bool()), (Some("https"), Some("ada"), Some(false)));
}

fn missing_source() -> String {
    std::env::temp_dir().join("vcs").join("no-such-repository.git").to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
}

fn clone_args(user: &str, password: &str, target: &std::path::Path) -> Value {
    json!({ "url": missing_source(), "path": target, "type": "https", "username": user, "password": password })
}

#[test]
#[ignore = "starts git on an http address: the offline guard of rule 30 records it; run with KELVIN_OFFLINE=0"]
fn a_clone_goes_on_without_the_credential_store_and_writes_no_password_of_a_failed_clone() {
    let target = crate::test_ref::scratch("vcs-clone-no-store");
    let user = format!("kelvin-test-{}", std::process::id());
    let error = vcs_command(None, "vcs.clone", &clone_args(&user, &"x".repeat(3000), &target)).unwrap_err().to_string();
    assert!(error.contains("Could not clone repository"), "the typed password reaches git without the store, as in KiCad: {error}");
    assert!(!error.contains("credential store"), "{error}");
    assert_eq!(crate::vcs::get_secret(&crate::vcs::remote_url(&missing_source(), &user, crate::vcs::ConnType::Https), &user), None);
}

#[test]
#[ignore = "writes to the Credential Manager of the user who runs the tests"]
fn a_failed_clone_leaves_the_credential_store_as_it_was() {
    let user = format!("kelvin-test-{}", std::process::id());
    let service = crate::vcs::remote_url(&missing_source(), &user, crate::vcs::ConnType::Https);
    let target = crate::test_ref::scratch("vcs-clone-failed");
    let error = vcs_command(None, "vcs.clone", &clone_args(&user, "typed-password", &target)).unwrap_err();
    assert!(matches!(error, CommandError::Refused(_)), "{error}");
    assert_eq!(crate::vcs::get_secret(&service, &user), None);

    assert!(crate::vcs::store_secret(&service, &user, "earlier-password"));
    vcs_command(None, "vcs.clone", &clone_args(&user, "typed-password", &target)).unwrap_err();
    assert_eq!(crate::vcs::get_secret(&service, &user).as_deref(), Some("earlier-password"));
    crate::vcs::delete_secret(&service, &user);
}
