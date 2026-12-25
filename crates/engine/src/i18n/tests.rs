use super::*;

fn catalog_bytes(entries: &[(&str, &str)], big_endian: bool) -> Vec<u8> {
    let word = |value: u32| if big_endian { value.to_be_bytes() } else { value.to_le_bytes() };
    let count = entries.len() as u32;
    let tables = 28;
    let mut strings = Vec::new();
    let mut original_table = Vec::new();
    let mut translation_table = Vec::new();
    let strings_start = tables + 16 * count;
    for (original, _) in entries {
        original_table.extend_from_slice(&word(original.len() as u32));
        original_table.extend_from_slice(&word(strings_start + strings.len() as u32));
        strings.extend_from_slice(original.as_bytes());
        strings.push(0);
    }
    for (_, translation) in entries {
        translation_table.extend_from_slice(&word(translation.len() as u32));
        translation_table.extend_from_slice(&word(strings_start + strings.len() as u32));
        strings.extend_from_slice(translation.as_bytes());
        strings.push(0);
    }
    let mut bytes = Vec::new();
    for value in [0x9504_12de, 0, count, tables, tables + 8 * count, 0, 0] {
        bytes.extend_from_slice(&word(value));
    }
    bytes.extend_from_slice(&original_table);
    bytes.extend_from_slice(&translation_table);
    bytes.extend_from_slice(&strings);
    bytes
}

#[test]
fn a_damaged_catalogue_is_refused_with_its_cause() {
    assert_eq!(MsgCatalog::from_bytes(&[0; 8]).unwrap_err(), CatalogError::TooShort);
    assert_eq!(MsgCatalog::from_bytes(&[0; 40]).unwrap_err(), CatalogError::BadMagic);
    let mut bytes = catalog_bytes(&[("A", "B")], false);
    bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(MsgCatalog::from_bytes(&bytes).unwrap_err(), CatalogError::OutOfRange { entry: 0 });
}

#[test]
fn the_german_catalogue_of_the_install_translates_a_message() {
    let roots: Vec<_> = locale_data_path().into_iter().collect();
    assert!(!roots.is_empty(), "KICAD_CLI must point to an install that has share/kicad/internat");
    let mut translations = Translations::english();
    translations.set_language("Deutsch", &roots, None).expect("the German catalogue is installed");
    assert_eq!(translations.gettext("Set Language"), "Sprache");
    assert_eq!(translations.gettext("Preferences"), "Einstellungen");
    assert_eq!(translations.gettext("Undo"), "Rückgängig");
    assert_eq!(translations.gettext("A message that KiCad does not have"), "A message that KiCad does not have");
}
