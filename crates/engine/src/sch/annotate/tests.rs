// Port of KiCad 10.0.8 qa/tests/eeschema/test_sch_reference_list.cpp.

use std::path::PathBuf;

use super::*;
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic};

struct Reannotated {
    kiid: &'static str,
    original: &'static str,
    expected: &'static str,
    include: bool,
}

const fn r(kiid: &'static str, original: &'static str, expected: &'static str, include: bool) -> Reannotated {
    Reannotated { kiid, original, expected, include }
}

fn load(name: &str) -> LoadedSchematic {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path: PathBuf = [reference.as_str(), "kicad/qa/data/eeschema/netlists", name, &format!("{name}.kicad_sch")].iter().collect();
    load_schematic(&path).expect("the test schematic loads")
}

fn settings(loaded: &LoadedSchematic) -> AnnotationSettings {
    AnnotationSettings::from_project(|key| loaded.project.as_ref().and_then(|project| project.get(key)).and_then(|value| value.as_i64()))
}

fn find(schematic: &Schematic, kiid: &str) -> (SheetPath, Symbol) {
    let id = Kiid::parse(kiid).expect("a test identifier parses");
    for path in &schematic.hierarchy {
        for item in &schematic.screens[path.screen].screen.items {
            if let SchItem::Symbol(symbol) = item
                && symbol.uuid == id
            {
                return (path.clone(), symbol.clone());
            }
        }
    }
    panic!("symbol {kiid} is in the test schematic");
}

fn full_ref(schematic: &Schematic, settings: &AnnotationSettings, kiid: &str) -> String {
    let (path, symbol) = find(schematic, kiid);
    let lib = schematic.screens[path.screen].screen.lib_symbols.get(&symbol.sch_symbol_library_name());
    let part = lib.map(|lib| LibPart::new(&symbol, lib));
    let mut reference = symbol_ref(&symbol, &path.path);
    if let Some(instance) = symbol.instance(&path.path)
        && part.as_ref().is_some_and(|part| part.unit_count > 1)
    {
        reference.push_str(&sub_reference(part.as_ref(), instance.unit, true, settings));
    }
    reference
}

fn apply(schematic: &mut Schematic, references: &[Reference]) {
    for reference in references {
        for item in &mut schematic.screens[reference.screen].screen.items {
            if let SchItem::Symbol(symbol) = item
                && symbol.uuid == reference.symbol
            {
                reference.apply(symbol, true);
            }
        }
    }
}

fn selected(loaded: &LoadedSchematic, settings: &AnnotationSettings, cases: &[Reannotated]) -> (Vec<Reference>, MultiUnitMap) {
    let schematic = &loaded.schematic;
    let mut references = Vec::new();
    let mut locked = MultiUnitMap::new();
    for case in cases {
        let (path, symbol) = find(schematic, case.kiid);
        assert_eq!(full_ref(schematic, settings, case.kiid), case.original, "test case {}", case.kiid);
        if case.include {
            append_symbol(&mut references, schematic, &path, &symbol, SymbolFilter::All, false);
            append_multi_unit_symbol(&mut locked, schematic, &path, &symbol, SymbolFilter::All);
        }
    }
    (references, locked)
}

fn additional(loaded: &LoadedSchematic, references: &[Reference]) -> Vec<Reference> {
    let schematic = &loaded.schematic;
    let mut all = Vec::new();
    for &index in &loaded.hierarchy {
        sheet_symbols(&mut all, schematic, &schematic.hierarchy[index], SymbolFilter::All, false);
    }
    all.into_iter().filter(|candidate| !references.iter().any(|reference| reference.is_same_instance(candidate))).collect()
}

fn check(loaded: &LoadedSchematic, settings: &AnnotationSettings, name: &str, cases: &[Reannotated]) {
    for case in cases {
        assert_eq!(full_ref(&loaded.schematic, settings, case.kiid), case.expected, "{name}: {}", case.kiid);
    }
}

const A: &str = "cf058f25-2bad-4c49-a0c4-f059825c427f";
const B: &str = "e6c8127f-e282-4128-8744-05f7893bc3ec";
const C: &str = "db066797-b21c-4c1c-9591-8c7c549f8087";

#[test]
fn reannotate() {
    let cases: Vec<(&str, &str, i32, Vec<Reannotated>)> = vec![
        ("case 1, all units", "test_multiunit_reannotate", 1, vec![r(A, "U99A", "U3A", true), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 1, unit B", "test_multiunit_reannotate", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U2B", true), r(C, "U99C", "U99C", false)]),
        ("case 1, units B and C", "test_multiunit_reannotate", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 2, all units", "test_multiunit_reannotate_2", 1, vec![r(A, "U99A", "U3A", true), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 2, unit B", "test_multiunit_reannotate_2", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U3B", true), r(C, "U99C", "U99C", false)]),
        ("case 2, units B and C", "test_multiunit_reannotate_2", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 3, all units", "test_multiunit_reannotate_3", 1, vec![r(A, "U99A", "U3A", true), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 3, unit B", "test_multiunit_reannotate_3", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U3B", true), r(C, "U99C", "U99C", false)]),
        ("case 3, units B and C", "test_multiunit_reannotate_3", 1, vec![r(A, "U99A", "U99A", false), r(B, "U99B", "U3B", true), r(C, "U99C", "U3C", true)]),
        ("case 4, not annotated", "test_multiunit_reannotate_4", 1, vec![r("549455c3-ab6e-454e-94b0-5ca9e521ae0b", "U?B", "U2B", true)]),
        (
            "case 5, one duplicate selected",
            "test_multiunit_reannotate_5",
            10,
            vec![
                r("d43a1d25-d37a-467a-8b09-10cf2e2ace09", "U2A", "U2A", false),
                r("cd562bae-2426-44e6-8196-59eee5439809", "U2B", "U2B", false),
                r("3f20a749-efe3-4804-8fef-435caaa8dacb", "U2C", "U2C", false),
                r(A, "U2A", "U2A", false),
                r(B, "U2B", "U11B", true),
                r(C, "U2C", "U2C", false),
            ],
        ),
        (
            "case 5, two duplicates selected",
            "test_multiunit_reannotate_5",
            10,
            vec![
                r("d43a1d25-d37a-467a-8b09-10cf2e2ace09", "U2A", "U2A", false),
                r("cd562bae-2426-44e6-8196-59eee5439809", "U2B", "U11B", true),
                r("3f20a749-efe3-4804-8fef-435caaa8dacb", "U2C", "U2C", false),
                r(A, "U2A", "U2A", false),
                r(B, "U2B", "U12B", true),
                r(C, "U2C", "U2C", false),
            ],
        ),
    ];
    for (name, file, start, expected) in cases {
        let mut loaded = load(file);
        let settings = settings(&loaded);
        let (mut references, locked) = selected(&loaded, &settings, &expected);
        let additional = additional(&loaded, &references);
        remove_annotation(&mut references);
        split_references(&mut references);
        assert!(annotate(&mut references, false, 0, start, &locked, &additional, false, &mut RefDesTracker::default()));
        update_annotation(&mut references);
        apply(&mut loaded.schematic, &references);
        check(&loaded, &settings, name, &expected);
    }
}

#[test]
fn reannotate_duplicates() {
    let expected = [
        r("d43a1d25-d37a-467a-8b09-10cf2e2ace09", "U2A", "U2A", false),
        r("cd562bae-2426-44e6-8196-59eee5439809", "U2B", "U2B", false),
        r("3f20a749-efe3-4804-8fef-435caaa8dacb", "U2C", "U2C", false),
        r(A, "U2A", "U3A", true),
        r(B, "U2B", "U3B", true),
        r(C, "U2C", "U3C", true),
    ];
    let mut loaded = load("test_multiunit_reannotate_5");
    let settings = settings(&loaded);
    let (mut references, _) = selected(&loaded, &settings, &expected);
    let additional = additional(&loaded, &references);
    let schematic = &loaded.schematic;
    let symbol_refs = |reference: &Reference| {
        let symbol = schematic.screens[reference.screen].screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == reference.symbol => Some(symbol),
            _ => None,
        });
        symbol_ref(symbol.expect("the reference's symbol exists"), &reference.sheet_path)
    };
    assert!(reannotate_by_options(
        &mut references,
        AnnotateOrder::Unsorted,
        AnnotateAlgo::IncrementalByRef,
        0,
        &additional,
        true,
        &symbol_refs,
        None,
        &mut RefDesTracker::default(),
    ));
    update_annotation(&mut references);
    apply(&mut loaded.schematic, &references);
    check(&loaded, &settings, "reannotate duplicates", &expected);
}

#[test]
fn check_annotation_reports_extra_units_and_different_unit_values() {
    let loaded = load("test_multiunit_reannotate_same_value");
    let settings = settings(&loaded);
    let path = loaded.schematic.hierarchy[loaded.hierarchy[0]].clone();
    let ids = ["aa000001-0000-0000-0000-000000000001", "aa000001-0000-0000-0000-000000000002", "aa000001-0000-0000-0000-000000000003"];
    let references = || {
        let mut references = Vec::new();
        for id in ids {
            let (_, symbol) = find(&loaded.schematic, id);
            append_symbol(&mut references, &loaded.schematic, &path, &symbol, SymbolFilter::All, false);
        }
        references
    };
    let kinds = |references: &mut Vec<Reference>| check_annotation(references, &settings).into_iter().map(|error| error.kind).collect::<Vec<_>>();
    assert_eq!(kinds(&mut references()), vec![]);
    let mut other_value = references();
    other_value[1].value = "another value".to_string();
    assert_eq!(kinds(&mut other_value), vec![AnnotationErrorKind::DifferentUnitValue]);
    let mut extra_unit = references();
    extra_unit[2].unit = 99;
    assert_eq!(kinds(&mut extra_unit)[0], AnnotationErrorKind::ExtraUnits);
}

#[test]
fn reannotate_same_value_multi_unit_preserves_grouping() {
    let mut loaded = load("test_multiunit_reannotate_same_value");
    let settings = settings(&loaded);
    let path = loaded.schematic.hierarchy[loaded.hierarchy[0]].clone();
    let ids = [
        "aa000001-0000-0000-0000-000000000001",
        "aa000001-0000-0000-0000-000000000002",
        "aa000001-0000-0000-0000-000000000003",
        "bb000002-0000-0000-0000-000000000001",
        "bb000002-0000-0000-0000-000000000002",
        "bb000002-0000-0000-0000-000000000003",
    ];
    let initial = ["U1A", "U1B", "U1C", "U2A", "U2B", "U2C"];
    for (id, reference) in ids.iter().zip(initial) {
        assert_eq!(full_ref(&loaded.schematic, &settings, id), reference);
    }
    let mut references = Vec::new();
    let mut locked = MultiUnitMap::new();
    for id in ids {
        let (_, symbol) = find(&loaded.schematic, id);
        append_symbol(&mut references, &loaded.schematic, &path, &symbol, SymbolFilter::All, false);
        append_multi_unit_symbol(&mut locked, &loaded.schematic, &path, &symbol, SymbolFilter::All);
    }
    assert_eq!(references.len(), 6);
    assert_eq!(locked.len(), 2);
    assert_eq!(locked["U1"].len(), 3);
    assert_eq!(locked["U2"].len(), 3);
    remove_annotation(&mut references);
    split_references(&mut references);
    assert!(annotate(&mut references, false, 0, 1, &locked, &[], false, &mut RefDesTracker::default()));
    update_annotation(&mut references);
    apply(&mut loaded.schematic, &references);
    let base = |id: &str| {
        let (path, symbol) = find(&loaded.schematic, id);
        symbol_ref(&symbol, &path.path)
    };
    assert_eq!(base(ids[0]), base(ids[1]));
    assert_eq!(base(ids[1]), base(ids[2]));
    assert_eq!(base(ids[3]), base(ids[4]));
    assert_eq!(base(ids[4]), base(ids[5]));
    assert_ne!(base(ids[0]), base(ids[3]));
}
