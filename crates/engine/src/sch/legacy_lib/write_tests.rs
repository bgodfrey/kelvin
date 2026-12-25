use std::path::{Path, PathBuf};

use super::{
    LegacyLibCache, create_library, format_part, save_symbol_to_library, write_library,
};

const SAMPLE: &str = "EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n# 74LS00\n#\nDEF 74LS00 U 0 30 Y Y 4 F N\nF0 \"U\" 0 50 50 H V C CNN\nF1 \"74LS00\" 0 -50 50 H V C CNN\nF2 \"\" 0 0 50 H I C CNN\nF3 \"\" 0 0 50 H I C CNN\nALIAS 74HC00\n$FPLIST\n DIP*\n$ENDFPLIST\nDRAW\nP 3 1 1 10 -100 100 -100 -100 100 0 N\nX ~ 1 -300 50 200 R 50 50 1 1 I\nENDDRAW\nENDDEF\n#\n#End Library\n";

fn libraries(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            libraries(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "lib") {
            found.push(path);
        }
    }
}

#[test]
fn every_corpus_library_reads_again_as_it_was_written() {
    let reference = crate::test_ref::reference("kicad");
    let mut found = Vec::new();
    libraries(&reference, &mut found);
    found.sort();
    let directory = crate::test_ref::scratch("corpus");
    let (mut equal, mut different) = (0, Vec::new());
    for (index, path) in found.iter().enumerate() {
        let Ok(cache) = LegacyLibCache::load(path) else { continue };
        let library = cache.symbol_lib();
        let copy = directory.join(format!("{index}.lib"));
        std::fs::write(&copy, write_library(&library)).unwrap();
        let again = LegacyLibCache::load(&copy).unwrap().symbol_lib();
        if again.symbols.len() == library.symbols.len() && again.symbols.iter().zip(&library.symbols).all(|(a, b)| a.name == b.name && a.items.len() == b.items.len()) {
            equal += 1;
        } else {
            different.push(path.display().to_string());
        }
    }
    let _ = std::fs::remove_dir_all(&directory);
    eprintln!("legacy library writer: {equal} equal, {} different of {}", different.len(), found.len());
    assert!(equal > 0);
    assert!(different.is_empty(), "{different:?}");
}

#[test]
fn a_symbol_goes_into_a_new_library_and_comes_out_again() {
    let directory = crate::test_ref::scratch("save");
    let source = directory.join("source.lib");
    std::fs::write(&source, SAMPLE).unwrap();
    std::fs::write(source.with_extension("dcm"), "EESchema-DOCLIB  Version 2.0\n#\n$CMP 74LS00\nD Quad NAND\n$ENDCMP\n#\n#End Doc Library\n").unwrap();
    let symbol = LegacyLibCache::load(&source).unwrap().symbol_lib().symbols.into_iter().find(|symbol| symbol.name == "74LS00").unwrap();
    let target = directory.join("target.lib");
    create_library(&target, true).unwrap();
    assert!(create_library(&target, true).is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), crate::richio::text_mode("EESchema-LIBRARY Version 2.4\n#encoding utf-8\n#\n#End Library\n"));
    assert_eq!(std::fs::read_to_string(target.with_extension("dcm")).unwrap(), crate::richio::text_mode("EESchema-DOCLIB  Version 2.0\n#\n#End Doc Library\n"));
    save_symbol_to_library(&target, &symbol, true).unwrap();
    let text = std::fs::read_to_string(&target).unwrap().replace("\r\n", "\n");
    assert!(text.contains("DEF 74LS00 U 0 30 Y Y 4 F N\n"));
    assert!(text.contains("$FPLIST\n DIP*\n$ENDFPLIST\n"));
    assert!(text.contains("X ~ 1 -300 50 200 R 50 50 1 1 I\n"));
    assert_eq!(std::fs::read_to_string(target.with_extension("dcm")).unwrap(), crate::richio::text_mode("EESchema-DOCLIB  Version 2.0\n#\n$CMP 74LS00\nD Quad NAND\n$ENDCMP\n#\n#End Doc Library\n"));
    let reloaded = LegacyLibCache::load(&target).unwrap().symbol_lib();
    assert_eq!(reloaded.symbols.len(), 1);
    assert_eq!(reloaded.symbols[0].items.len(), symbol.items.len());
    assert!(text.contains(&format_part(&symbol)));
    assert_eq!(reloaded.symbols[0].fp_filters, symbol.fp_filters);
    let _ = std::fs::remove_dir_all(&directory);
}
