use super::*;
use crate::parts::write_all;

fn setup(name: &str, footprint: &str) -> (Fetcher, PartLibrary) {
    let root = std::env::temp_dir().join(format!("kelvin-partreel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (cache, project) = (root.join("cache"), root.join("project"));
    std::fs::create_dir_all(cache.join("partreel")).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("demo.kicad_pro"), "{}").unwrap();
    for (file, text) in [
        ("parts.json", include_str!("fixtures/parts.json")),
        ("cern_ne555d.json", include_str!("fixtures/cern_ne555d.json")),
        ("cern_ne555d.kicad_sym", include_str!("fixtures/cern_ne555d.kicad_sym")),
        ("cern_ne555d.kicad_mod", footprint),
        ("cern_ne555d.step", include_str!("fixtures/cern_ne555d.step")),
    ] {
        std::fs::write(cache.join("partreel").join(file), text).unwrap();
    }
    (Fetcher::new(cache), PartLibrary::open(&project).unwrap())
}

const FOOTPRINT: &str = include_str!("fixtures/cern_ne555d.kicad_mod");

#[test]
fn a_found_partreel_part_is_written_linked_and_kept_on_the_next_import() {
    let (fetcher, library) = setup("import", FOOTPRINT);
    let found = search(&fetcher, "NE555D", 1, 10).unwrap();
    assert_eq!(found.items.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["cern_ne555d", "cern_ne555dg4", "antmicro_ne555dr"]);

    let planned = plan_import(&library, &fetcher, "partreel:cern_ne555d", false).unwrap();
    write_all(&planned.writes).unwrap();
    let symbol = library.symbol_for("cern_ne555d").unwrap().expect("the symbol is found again by its PartReel id");
    assert_eq!(symbol.name, "NE555D");
    assert_eq!(symbol.field(FieldId::Value).unwrap().text.text, "NE555D");
    assert_eq!(symbol.field(FieldId::Footprint).unwrap().text.text, planned.report.footprint_id);
    assert_eq!(symbol.field_by_name("License").unwrap().text.text, "CERN-OHL-P-2.0");
    let footprint = library.footprint("SOIC127P600X175-8N").expect("the footprint reads back");
    assert_eq!((planned.report.verification.pins, footprint.pads.len()), (8, 8));
    let model = footprint.models[0].filename.rsplit('/').next().unwrap();
    assert!(library.model_dir().join(model).is_file());

    let again = plan_import(&library, &fetcher, "cern_ne555d", false).unwrap();
    assert!(again.report.already_present);
    assert_eq!(again.report.symbol_id, planned.report.symbol_id);
}

#[test]
fn a_part_whose_pin_has_no_pad_is_not_written() {
    let without_pad_eight = FOOTPRINT.replace("(pad \"8\" smd rect", "(pad \"9\" smd rect");
    let (fetcher, library) = setup("refused", &without_pad_eight);
    let error = plan_import(&library, &fetcher, "cern_ne555d", false).err().expect("the import is refused").to_string();
    assert!(error.contains("pins 8 have no pad"), "{error}");
}
