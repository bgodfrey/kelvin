
use crate::project::{Project, env_vars::Environment};

fn project_with_settings(name: &str, vars: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let root = crate::test_ref::scratch(name);
    let settings = root.join("settings");
    let project = root.join("board");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(settings.join("kicad_common.json"), format!("{{\"environment\":{{\"vars\":{vars}}}}}")).unwrap();
    std::fs::write(project.join("b.kicad_pro"), "{\"meta\":{\"version\":3}}").unwrap();
    (root, settings, project.join("b.kicad_pro"))
}

#[test]
fn issue_23_reloading_the_environment_takes_the_edited_value_and_drops_a_removed_variable() {
    let (root, settings, project_file) = project_with_settings("issue23-reload", "{\"JEP_3DMODEL_DIR\":\"/old path/JEP\",\"GONE_DIR\":\"/gone\"}");
    let mut project = Project::open_with(&project_file, Environment::new(), Some(settings.clone()), None).unwrap();
    assert_eq!(project.environment.get("JEP_3DMODEL_DIR"), Some("/old path/JEP"));

    std::fs::write(settings.join("kicad_common.json"), "{\"environment\":{\"vars\":{\"JEP_3DMODEL_DIR\":\"/new/JEP\"}}}").unwrap();
    project.reload_environment(Some(&settings));

    assert_eq!(project.environment.get("JEP_3DMODEL_DIR"), Some("/new/JEP"));
    assert_eq!(project.environment.get("GONE_DIR"), None);
    assert_eq!(project.environment.get("PROJECTNAME"), Some("b"));
    let _ = std::fs::remove_dir_all(&root);
}
