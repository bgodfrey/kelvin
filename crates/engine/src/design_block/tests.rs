
use super::library::normalize_path;
use super::*;
use crate::project::env_vars::Environment;

fn block(name: &str) -> DesignBlock {
    DesignBlock {
        lib_id: LibId { lib_nickname: "Blocks".to_string(), item_name: name.to_string() },
        lib_description: "An \"amp\"\tstage".to_string(),
        keywords: "amp audio".to_string(),
        fields: vec![("Sheetfile".to_string(), "amp.kicad_sch".to_string()), ("Datasheet".to_string(), "~".to_string())],
        ..DesignBlock::default()
    }
}

#[test]
fn metadata_is_nlohmann_dump_zero() {
    assert_eq!(
        metadata_json(&block("amp")),
        "{\n\"description\": \"An \\\"amp\\\"\\tstage\",\n\"keywords\": \"amp audio\",\n\"fields\": {\n\"Sheetfile\": \"amp.kicad_sch\",\n\"Datasheet\": \"~\"\n}\n}"
    );
    let empty = DesignBlock { lib_id: LibId { lib_nickname: String::new(), item_name: "x".to_string() }, ..DesignBlock::default() };
    assert_eq!(metadata_json(&empty), "{\n\"description\": \"\",\n\"keywords\": \"\",\n\"fields\": {}\n}");
}

#[test]
fn save_then_load_keeps_metadata_and_field_order() {
    let library = crate::test_ref::scratch("roundtrip");
    let original = block("amp");
    apply(&save(&library, &original, Some("(kicad_sch)\n".to_string()), None).expect("save")).expect("write");
    assert_eq!(enumerate(&library).expect("enumerate"), vec!["amp".to_string()]);
    let loaded = load(&library, "amp").expect("load");
    assert_eq!(loaded.lib_id.item_name, "amp");
    assert_eq!(loaded.lib_id.lib_nickname, "");
    assert_eq!(loaded.fields, original.fields);
    assert_eq!(loaded.lib_description, original.lib_description);
    assert_eq!(loaded.schematic_file, Some(block_dir(&library, "amp").join("amp.kicad_sch")));
    assert_eq!(loaded.board_file, None);
    let resave = save(&library, &loaded, None, None).expect("metadata only");
    assert_eq!(resave.len(), 2, "the schematic is already in place and is not copied: {resave:?}");
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn unreadable_metadata_is_an_error() {
    let library = crate::test_ref::scratch("metadata");
    let dir = block_dir(&library, "bad");
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::write(dir.join("bad.json"), "{\"fields\": {\"a\": 1}}").expect("file");
    assert!(load(&library, "bad").unwrap_err().message().starts_with("Design block metadata file"));
    std::fs::write(dir.join("bad.json"), "{\"fields\": {\"a\": \"1\", \"b\": \"2\", \"a\": \"3\"}}").expect("file");
    let loaded = load(&library, "bad").expect("load");
    assert_eq!(loaded.fields, vec![("a".to_string(), "3".to_string()), ("b".to_string(), "2".to_string())]);
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn library_paths_normalize_to_the_project() {
    let project = crate::test_ref::scratch("normalize");
    let environment = Environment::new();
    let path = project.join("sub").join("Blocks.kicad_blocks");
    assert_eq!(normalize_path(&path, &environment, Some(&project)), "${KIPRJMOD}/sub/Blocks.kicad_blocks");
    let elsewhere = crate::test_ref::scratch("Other.kicad-blocks");
    assert_eq!(normalize_path(&elsewhere, &environment, Some(&project)), elsewhere.to_string_lossy());
    let _ = std::fs::remove_dir_all(&project);
}
