use std::path::{Path, PathBuf};

use super::*;

const SLOT: &str = r#"(pad "1" thru_hole oval (at 0 0) (size 2 3) (drill oval 1 2) (layers "*.Cu"))"#;
const HOLE: &str = r#"(pad "" np_thru_hole circle (at 0 0) (size 2 2) (drill 2) (layers "*.Cu"))"#;
const EDGE: &str = r#"(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts"))"#;

fn board(dir: &Path, name: &str, slot: &str, hole: &str, edge: &str) -> PathBuf {
    let part = |x: u32, y: u32, pad: &str| format!(r#"(footprint "P" (layer "F.Cu") (at {x} {y}) {pad})"#);
    let smd = r#"(pad "1" smd rect (at 0 0) (size 1.5 1) (layers "F.Cu"))"#;
    let back = r#"(pad "1" smd rect (at 0 0) (size 2 1) (layers "B.Cu"))"#;
    let text = format!(
        r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
{edge} {} {} {} {} {} {})"#,
        part(110, 110, slot),
        part(130, 112, hole),
        part(115, 122, smd),
        part(123, 118, smd),
        part(133, 124, back),
        part(105, 105, HOLE),
    );
    let file = dir.join(format!("{name}.kicad_pcb"));
    std::fs::write(&file, text).unwrap();
    file
}

fn plots(dir: &Path, board_file: &Path, keep: impl Fn(&str) -> bool) -> PathBuf {
    let out = dir.join(format!("old-{}", crate::kiid::Kiid::random()));
    let scratch = out.join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    export(board_file, &scratch).unwrap();
    let old = out.join("gerbers");
    std::fs::create_dir(&old).unwrap();
    for entry in std::fs::read_dir(scratch.join("plots")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep(&name) {
            std::fs::copy(entry.path(), old.join(name)).unwrap();
        }
    }
    old
}

#[test]
fn a_changed_hole_or_edge_or_an_unread_part_never_passes_as_the_same_board() {
    let dir = crate::test_ref::scratch("factory-check");
    let original = board(&dir, "original", SLOT, HOLE, EDGE);
    let old = plots(&dir, &original, |_| true);
    let against = |board_file: &Path, old: &Path| check_board(board_file, &[old.to_path_buf()]);

    let same = against(&original, &old);
    assert_eq!((same.verdict, same.result.outline_compared, same.result.old_holes), (Verdict::Fine, true, 3), "{same:#?}");

    let changes = [
        ("round", r#"(pad "1" thru_hole circle (at 0 0) (size 2 3) (drill 1) (layers "*.Cu"))"#, HOLE, EDGE, Kind::HoleSize),
        ("turned", r#"(pad "1" thru_hole oval (at 0 0) (size 2 3) (drill oval 2 1) (layers "*.Cu"))"#, HOLE, EDGE, Kind::HoleSize),
        ("plated", SLOT, r#"(pad "1" thru_hole circle (at 0 0) (size 2.6 2.6) (drill 2) (layers "*.Cu"))"#, EDGE, Kind::HolePlating),
        ("cutout", SLOT, HOLE, concat!(r#"(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts"))"#, r#"(gr_circle (center 120 108) (end 123 108) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts"))"#), Kind::OutlineExtra),
    ];
    for (name, slot, hole, edge, kind) in changes {
        let checked = against(&board(&dir, name, slot, hole, edge), &old);
        assert!(checked.verdict == Verdict::Differences && checked.result.totals.contains_key(&kind), "{name}: {checked:#?}");
    }

    let larger = board(&dir, "larger", SLOT, HOLE, r#"(gr_rect (start 80 80) (end 180 170) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts"))"#);
    for (name, checked, missing) in [
        ("larger", against(&larger, &old), "board edge"),
        ("no edge file", against(&original, &plots(&dir, &original, |name| !name.contains("Edge"))), "board edge"),
        ("no drill file", against(&original, &plots(&dir, &original, |name| !name.ends_with(".drl"))), "holes"),
        ("no bottom file", against(&original, &plots(&dir, &original, |name| !name.contains("B_Cu"))), "B.Cu"),
    ] {
        assert!(checked.verdict == Verdict::Partly && checked.summary.contains(missing) && !checked.summary.contains("Same as"), "{name}: {checked:#?}");
    }

    let inside = dir.join("project");
    std::fs::create_dir_all(&inside).unwrap();
    for entry in std::fs::read_dir(&old).unwrap().flatten() {
        let name = entry.file_name();
        let to = if name.to_string_lossy().ends_with(".drl") { dir.join("drill-private.drl") } else { inside.join(name) };
        std::fs::copy(entry.path(), to).unwrap();
    }
    let holes = |checked: FactoryCheck| checked.result.old_holes;
    assert_eq!(holes(check_import_within(&original, &original, &inside, &inside)), 0, "a drill file above the project folder was read");
    assert_eq!(holes(check_import_within(&original, &original, &inside, &dir)), 3);
    #[cfg(unix)]
    {
        let linked = inside.join("linked");
        std::fs::create_dir(&linked).unwrap();
        for entry in std::fs::read_dir(&old).unwrap().flatten() {
            std::os::unix::fs::symlink(entry.path(), linked.join(entry.file_name())).unwrap();
        }
        assert_eq!(check_import_within(&original, &original, &linked, &inside).old_files, None, "a link out of the project folder was read");
    }
}
