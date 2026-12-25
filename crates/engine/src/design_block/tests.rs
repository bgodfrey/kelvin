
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
fn save_refuses_a_block_without_files_or_name() {
    let library = crate::test_ref::scratch("refuse");
    assert_eq!(save(&library, &block("amp"), None, None).unwrap_err().0, "Design block does not have a schematic or board file.");
    let unnamed = DesignBlock::default();
    assert_eq!(save(&library, &unnamed, Some(String::new()), None).unwrap_err().0, "Design block does not have a valid library ID.");
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn enumerate_cuts_at_the_first_dot_and_skips_files() {
    let library = crate::test_ref::scratch("enumerate");
    std::fs::create_dir_all(library.join("b.v2.kicad_block")).expect("folder");
    std::fs::create_dir_all(library.join("a.kicad_block")).expect("folder");
    std::fs::create_dir_all(library.join("other")).expect("folder");
    std::fs::write(library.join("c.kicad_block"), "").expect("file");
    assert_eq!(enumerate(&library).expect("enumerate"), vec!["a".to_string(), "b".to_string()]);
    assert!(enumerate(&library.join("missing")).is_err());
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn unreadable_metadata_is_an_error() {
    let library = crate::test_ref::scratch("metadata");
    let dir = block_dir(&library, "bad");
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::write(dir.join("bad.json"), "{\"fields\": {\"a\": 1}}").expect("file");
    assert!(load(&library, "bad").unwrap_err().0.starts_with("Design block metadata file"));
    std::fs::write(dir.join("bad.json"), "{\"fields\": {\"a\": \"1\", \"b\": \"2\", \"a\": \"3\"}}").expect("file");
    let loaded = load(&library, "bad").expect("load");
    assert_eq!(loaded.fields, vec![("a".to_string(), "3".to_string()), ("b".to_string(), "2".to_string())]);
    let _ = std::fs::remove_dir_all(&library);
}

#[test]
fn names_and_fields_follow_the_properties_dialog() {
    assert!(check_name("Amp stage").is_ok());
    assert_eq!(check_name("a/b").unwrap_err().0, "Illegal character '/' in name 'a/b'.");
    assert_eq!(check_name("a:b").unwrap_err().0, "Illegal character ':' in name 'a:b'.");
    let rows = vec![("Sheet   file \n".to_string(), "x".to_string())];
    assert_eq!(fields_from_grid(&rows).expect("fields"), vec![("Sheet  file".to_string(), "x".to_string())]);
    let duplicate = vec![("A".to_string(), "1".to_string()), ("A ".to_string(), "2".to_string())];
    assert_eq!(fields_from_grid(&duplicate).unwrap_err().0, "Duplicate fields are not allowed.");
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
