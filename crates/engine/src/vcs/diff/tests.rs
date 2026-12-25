use serde_json::json;

use crate::ax::{Compared, DiffReport, DocumentDiff, Fault, Hint, diff_targets, toon};
use crate::core::pcb_item::move_footprint;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint_rotate::set_footprint_orientation;
use crate::pcb::trigo::EdaAngle;
use crate::vcs::review::{NewPin, Review};
use crate::vcs::tests::{git_in, repository, write, Temp};

use super::*;

const FOOTPRINT: &str = "(footprint \"R\" (layer \"F.Cu\") (uuid \"11111111-0000-4000-8000-000000000001\") (at 10 10)
 (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"11111111-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15))))
 (property \"Value\" \"10k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"11111111-0000-4000-8000-000000000003\") (effects (font (size 1 1) (thickness 0.15))))
 (fp_line (start -1 -1) (end 1 -1) (stroke (width 0.12) (type solid)) (layer \"F.SilkS\") (uuid \"11111111-0000-4000-8000-000000000004\"))
 (pad \"1\" smd rect (at -1 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Mask\") (net \"GND\") (uuid \"11111111-0000-4000-8000-000000000005\"))
 (pad \"2\" smd rect (at 1 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Mask\") (net \"SIG\") (uuid \"11111111-0000-4000-8000-000000000006\")))";
const GROUND: &str = "(segment (start 9 10) (end 5 10) (width 0.25) (layer \"F.Cu\") (net \"GND\") (uuid \"22222222-0000-4000-8000-000000000001\"))";
const INNER: &str = "(segment (start 11 10) (end 20 10) (width 0.25) (layer \"In1.Cu\") (net \"SIG\") (uuid \"22222222-0000-4000-8000-000000000002\"))";

fn board_text(items: &[&str]) -> String {
    let empty = crate::pcb::write_board(&Board::default());
    let open = empty.trim_end().strip_suffix(')').expect("a board is one list");
    format!("{open}\n{}\n)\n", items.join("\n"))
}

fn board(items: &[&str]) -> Board {
    crate::pcb::parse_board(&board_text(items)).expect("the test board parses")
}

fn base() -> Board {
    board(&[FOOTPRINT, GROUND, INNER])
}

fn reread(board: &Board) -> Board {
    crate::pcb::parse_board(&crate::pcb::write_board(board)).expect("a written board parses")
}

#[test]
fn a_moved_and_rotated_footprint_is_one_move_with_offset_and_angle() {
    let mut after = base();
    let max_error = after.design.max_error;
    let footprint = &mut after.footprints[0];
    set_footprint_orientation(footprint, EdaAngle(90.0), max_error);
    move_footprint(footprint, V2::new(5_000_000, 0));
    let diff = diff_boards(&base(), &reread(&after));
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    let change = &diff.changes[0];
    assert_eq!((change.status, change.name.as_str()), (Status::Moved, "R1"));
    let motion = change.motion.expect("a move has a motion");
    assert_eq!((motion.by(), motion.turn, motion.flipped), (V2::new(5_000_000, 0), 90.0, false));
    assert!(change.properties.is_empty(), "{:?}", change.properties);
    assert_eq!(diff.entries[0].headline, "moved 5 mm, rotated 90\u{b0}");
}

#[test]
fn a_new_value_names_the_property() {
    let after = board(&[&FOOTPRINT.replace("\"10k\"", "\"4k7\""), GROUND, INNER]);
    let diff = diff_boards(&base(), &after);
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    assert_eq!((diff.entries[0].status, diff.entries[0].headline.as_str()), (Status::Changed, "value 10k \u{2192} 4k7"));
}

#[test]
fn a_deleted_track_on_an_inner_layer_names_the_layer_and_the_net() {
    let diff = diff_boards(&base(), &board(&[FOOTPRINT, GROUND]));
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    let entry = &diff.entries[0];
    assert_eq!((entry.status, entry.category, entry.name.as_str()), (Status::Removed, Category::Routing, "SIG"));
    assert_eq!(entry.headline, "1 track segment removed on In1.Cu");
}

#[test]
fn a_track_drawn_again_with_the_same_geometry_is_not_a_change() {
    let again = INNER.replace("000000000002", "000000000009");
    assert!(diff_boards(&base(), &board(&[FOOTPRINT, GROUND, &again])).is_empty());
}

const TEARDROP: &str = "(zone (net \"SIG\") (layer \"F.Cu\") (uuid \"44444444-0000-4000-8000-000000000001\") (name \"$teardrop_padvia$\") (hatch edge 0.5) (priority 30000)
 (attr (teardrop (type padvia))) (connect_pads yes (clearance 0)) (min_thickness 0.0254) (filled_areas_thickness no) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
 (polygon (pts (xy 11 10) (xy 12 10.5) (xy 12 9.5))))";

#[test]
fn a_teardrop_drawn_again_is_not_a_change_and_a_lost_one_has_no_place_of_its_own() {
    let before = board(&[FOOTPRINT, GROUND, INNER, TEARDROP]);
    let again = TEARDROP.replace("44444444-0000-4000-8000-000000000001", "44444444-0000-4000-8000-000000000002");
    assert!(diff_boards(&before, &board(&[FOOTPRINT, GROUND, INNER, &again])).is_empty());
    let diff = diff_boards(&before, &base());
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    assert_eq!((diff.entries[0].name.as_str(), diff.entries[0].status, diff.entries[0].area), ("Teardrops", Status::Removed, None));
}

#[test]
fn a_font_outline_cache_is_not_a_change() {
    let text = |x: &str| format!("(gr_text \"BAT\" (at 20 20) (layer \"F.SilkS\") (uuid \"55555555-0000-4000-8000-000000000001\") (effects (font (face \"Ubuntu Sans\") (size 1 1))) (render_cache \"BAT\" 0 (polygon (pts (xy {x} 19) (xy 21 19) (xy 21 21)))))");
    let diff = diff_boards(&board(&[&text("19")]), &board(&[&text("19.5")]));
    assert!(diff.is_empty(), "{:?}", diff.changes);
}

const ROOT: &str = "33333333-0000-4000-8000-0000000000ff";
const WIRE: &str = "(wire (pts (xy 50.8 46.99) (xy 63.5 46.99)) (stroke (width 0) (type default)) (uuid \"33333333-0000-4000-8000-000000000010\"))";
const LABEL: &str = "(label \"SIG\" (at 55.88 46.99 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"33333333-0000-4000-8000-000000000011\"))";

fn resistor(index: u32, x: f64, value: &str) -> String {
    format!(
        "(symbol (lib_id \"Device:R\") (at {x} 50.8 0) (unit 1) (uuid \"33333333-0000-4000-8000-00000000000{index}\")
         (property \"Reference\" \"R{index}\" (at {x} 50.8 0) (effects (font (size 1.27 1.27))))
         (property \"Value\" \"{value}\" (at {x} 52.8 0) (effects (font (size 1.27 1.27))))
         (pin \"1\" (uuid \"33333333-0000-4000-8000-0000000001{index}1\")) (pin \"2\" (uuid \"33333333-0000-4000-8000-0000000001{index}2\"))
         (instances (project \"t\" (path \"/{ROOT}\" (reference \"R{index}\") (unit 1)))))"
    )
}

fn schematic_text(items: &[&str]) -> String {
    format!(
        "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{ROOT}\") (paper \"A4\")
         (lib_symbols (symbol \"Device:R\" (symbol \"R_1_1\"
           (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\") (number \"1\"))
           (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\") (number \"2\")))))
         {}
         (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))\n",
        items.join("\n")
    )
}

fn schematic_diff(before: &[&str], after: &[&str]) -> Diff {
    let temp = Temp::new();
    let load = |name: &str, items: &[&str]| {
        write(temp.path(), &format!("{name}/t.kicad_sch"), &schematic_text(items));
        crate::sch::eeschema_helpers::load_schematic(&temp.path().join(name).join("t.kicad_sch")).expect("the test schematic loads")
    };
    diff_schematics(&load("before", before), &load("after", after)).expect("the schematics compare")
}

#[test]
fn a_removed_wire_removes_the_wiring_and_its_net() {
    let (one, two) = (resistor(1, 50.8, "10k"), resistor(2, 63.5, "10k"));
    assert!(schematic_diff(&[&one, &two, WIRE, LABEL], &[&one, &two, WIRE, LABEL]).is_empty());
    let diff = schematic_diff(&[&one, &two, WIRE, LABEL], &[&one, &two, LABEL]);
    let net = diff.entries.iter().find(|entry| entry.category == Category::Net).expect("the net is listed");
    assert_eq!((net.status, net.name.as_str()), (Status::Removed, "/SIG"));
    assert_eq!(net.headline, "connected R1.1, R2.1");
    assert!(diff.entries.iter().any(|entry| entry.name == "Wiring" && entry.status == Status::Removed), "{:?}", diff.entries);
}

#[test]
fn a_new_symbol_value_and_a_moved_symbol_are_told_apart() {
    let (one, two) = (resistor(1, 50.8, "10k"), resistor(2, 63.5, "10k"));
    let diff = schematic_diff(&[&one, &two], &[&resistor(1, 50.8, "4k7"), &resistor(2, 76.2, "10k")]);
    let by_name = |name: &str| diff.entries.iter().find(|entry| entry.name == name).unwrap_or_else(|| panic!("{name} in {:?}", diff.entries));
    assert_eq!((by_name("R1").status, by_name("R1").headline.as_str()), (Status::Changed, "value 10k \u{2192} 4k7"));
    assert_eq!((by_name("R2").status, by_name("R2").headline.as_str()), (Status::Moved, "moved 12.7 mm"));
}

#[test]
fn versions_resolve_from_git_and_from_files() {
    let temp = Temp::new();
    repository(temp.path(), &[("hw/b.kicad_pcb", &board_text(&[FOOTPRINT, GROUND, INNER]))]);
    write(temp.path(), "hw/b.kicad_pcb", &board_text(&[FOOTPRINT, GROUND]));
    let here = temp.path().join("hw");
    let resolve = |args: &[&str]| resolve_pair(DocKind::Board, &args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(), &here);
    let working = resolve(&["b.kicad_pcb"]).unwrap();
    assert_eq!((working.after.label().as_str(), working.diff().unwrap().entries.len()), ("working tree", 1));
    assert!(working.before.label().ends_with(" first"), "{}", working.before.label());
    git_in(temp.path(), &["commit", "-q", "-am", "second"]);
    assert_eq!(resolve(&["HEAD~1", "b.kicad_pcb"]).unwrap().diff().unwrap().entries.len(), 1);
    assert_eq!(resolve(&["HEAD~1..HEAD", "b.kicad_pcb"]).unwrap().diff().unwrap().entries.len(), 1);
    assert_eq!(resolve(&["HEAD~1", "HEAD", "b.kicad_pro"]).unwrap().diff().unwrap().entries.len(), 1);
    assert!(resolve(&["HEAD~1:b.kicad_pcb"]).unwrap().diff().unwrap().entries.len() == 1);
    write(temp.path(), "hw/copy.kicad_pcb", &board_text(&[FOOTPRINT, GROUND]));
    assert!(resolve(&["b.kicad_pcb", "copy.kicad_pcb"]).unwrap().diff().unwrap().is_empty());
    assert!(resolve(&["nope", "b.kicad_pcb"]).unwrap_err().to_string().contains("is not a commit"));
    assert!(resolve(&["HEAD", "copy.kicad_pcb"]).unwrap_err().to_string().contains("does not exist in HEAD"));
}

fn change_list(sources: &[&str], cwd: &std::path::Path, limit: usize) -> DiffReport {
    let sources: Vec<String> = sources.iter().map(|source| source.to_string()).collect();
    let documents = diff_targets(&sources, None, cwd)
        .unwrap()
        .into_iter()
        .map(|target| match target {
            Compared::Both(pair) => DocumentDiff { kind: pair.kind, file: pair.name(), outcome: Ok(pair.diff().unwrap()) },
            Compared::OneSided { kind, file, absent } => DocumentDiff { kind, file, outcome: Err(absent) },
        })
        .collect();
    DiffReport { compared: "a \u{2192} b".into(), documents, limit, pictures: Vec::new(), picture_error: None }
}

#[test]
fn a_change_list_counts_cuts_with_the_recovery_call_and_says_when_nothing_differs() {
    let temp = Temp::new();
    repository(temp.path(), &[("b.kicad_pcb", &board_text(&[FOOTPRINT, GROUND, INNER]))]);
    let clean = change_list(&["b.kicad_pro"], temp.path(), 50);
    assert_eq!(toon::to_string(&clean), format!("compared: a \u{2192} b\ndifferences: 0\nsummary: {}\ndocuments[1]{{view,file,added,removed,moved,changed}}:\n  board,b.kicad_pcb,0,0,0,0", report::NO_CHANGES));
    write(temp.path(), "b.kicad_pcb", &board_text(&[&FOOTPRINT.replace("\"10k\"", "\"4k7\"")]));
    let cut = change_list(&["b.kicad_pro"], temp.path(), 1);
    let total = cut.differences();
    assert!(total > 1, "{total}");
    let text = toon::to_string(&cut);
    assert!(text.contains(&format!("\nboard_showing: 1 of {total}\nboard[1]{{status,category,name,change}}:\n  changed,Parts,R1,")), "{text}");
    let hints = cut.next(&[("versions", json!(["b.kicad_pro"]))]);
    assert_eq!(hints, [Hint::new("diff", "the same comparison with every change listed").arg("versions", json!(["b.kicad_pro"])).arg("limit", total)]);
}

#[test]
fn a_document_of_one_version_only_is_named_and_one_of_neither_is_left_out() {
    let temp = Temp::new();
    repository(temp.path(), &[("readme", "x")]);
    write(temp.path(), "b.kicad_pcb", &board_text(&[FOOTPRINT]));
    git_in(temp.path(), &["add", "b.kicad_pcb"]);
    let new = change_list(&["b.kicad_pro"], temp.path(), 50);
    assert_eq!(toon::to_string(&new), "compared: a \u{2192} b\ndifferences: 1\nboard_one_sided: \"b.kicad_pcb is not in HEAD, so its items are not listed\"");
    let missing = diff_targets(&["c.kicad_pro".to_owned()], None, temp.path()).err().unwrap();
    assert_eq!((missing.error, missing.target.as_deref()), (Fault::NotFound, Some("c.kicad_pro")));
    let view = diff_targets(&["b.kicad_pcb".to_owned()], Some(DocKind::Schematic), temp.path()).err().unwrap();
    assert_eq!(view.cause, "b.kicad_pcb holds no schematic");
}

#[test]
fn review_pins_live_beside_the_project_and_leave_no_file_behind() {
    let temp = Temp::new();
    let path = Review::sidecar(temp.path(), "t");
    let pin = NewPin { file: "t.kicad_pcb".into(), x_mm: 12.5, y_mm: 7.25, author: "Ada".into(), note: " check the clearance ".into() };
    let id = Review::update(&path, |review| review.add(pin.clone())).unwrap();
    assert!(Review::update(&path, |review| review.add(NewPin { note: "  ".into(), ..pin.clone() })).is_err());
    Review::update(&path, |review| review.resolve(id, true)).unwrap();
    let read = Review::load(&path).unwrap();
    assert_eq!((read.pins.len(), read.pins[0].note.as_str(), read.pins[0].resolved), (1, "check the clearance", true));
    Review::update(&path, |review| review.remove(id)).unwrap();
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn pins_placed_at_the_same_moment_are_all_kept() {
    let temp = Temp::new();
    let path = Review::sidecar(temp.path(), "t");
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let path = &path;
            scope.spawn(move || {
                for _ in 0..3 {
                    let pin = NewPin { file: "t.kicad_pcb".into(), x_mm: 1.0, y_mm: 1.0, author: writer.to_string(), note: "n".into() };
                    Review::update(path, |review| review.add(pin)).unwrap();
                }
            });
        }
    });
    let mut ids: Vec<u32> = Review::load(&path).unwrap().pins.iter().map(|pin| pin.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, (1..=12).collect::<Vec<_>>());
}

fn without_ids(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("(uuid \"") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        rest = &rest[rest.find(')').expect("the uuid list closes") + 1..];
    }
    out.push_str(rest);
    out
}

const LINE: &str = "(gr_line (start 0 0) (end 30 0) (stroke (width 0.1) (type default)) (layer \"Edge.Cuts\") (uuid \"66666666-0000-4000-8000-000000000001\"))";
const ZONE: &str = "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"66666666-0000-4000-8000-000000000002\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (filled_areas_thickness no) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 30 0) (xy 30 30))))";

#[test]
fn items_without_a_uuid_are_matched_by_content() {
    let text = without_ids(&board_text(&[FOOTPRINT, &FOOTPRINT.replace("\"R1\"", "\"R2\"").replace("(at 10 10)", "(at 20 10)"), GROUND, INNER, LINE, ZONE]));
    let load = || crate::pcb::parse_board(&text).expect("a board without uuids parses");
    let diff = diff_boards(&load(), &load());
    assert!(diff.is_empty(), "{:?}", diff.changes);
    let moved = crate::pcb::parse_board(&text.replace("(at 20 10)", "(at 21 10)")).expect("the moved board parses");
    let diff = diff_boards(&load(), &moved);
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    assert_eq!((diff.entries[0].name.as_str(), diff.entries[0].headline.as_str()), ("R2", "moved 1 mm"));
}

#[test]
fn a_schematic_without_uuids_equals_itself() {
    let (one, two) = (resistor(1, 50.8, "10k"), resistor(2, 63.5, "10k"));
    let sheet_pin = "(sheet (at 100 100) (size 20 20) (uuid \"33333333-0000-4000-8000-000000000020\")
        (property \"Sheetname\" \"s\" (at 100 99 0)) (property \"Sheetfile\" \"s.kicad_sch\" (at 100 121 0))
        (pin \"IN\" input (at 100 105 180) (uuid \"33333333-0000-4000-8000-000000000021\")))";
    let items = [one.as_str(), two.as_str(), WIRE, LABEL, sheet_pin];
    let temp = Temp::new();
    let text = schematic_text(&items);
    let stripped: String = text.lines().map(|line| if line.contains("(path ") { line.to_string() } else { without_ids(line) }).collect::<Vec<_>>().join("\n");
    write(temp.path(), "t.kicad_sch", &stripped);
    write(temp.path(), "s.kicad_sch", &schematic_text(&[]));
    let load = || crate::sch::eeschema_helpers::load_schematic(&temp.path().join("t.kicad_sch")).expect("the test schematic loads");
    let diff = diff_schematics(&load(), &load()).expect("the schematics compare");
    assert!(diff.is_empty(), "{:?}", diff.changes);
}

#[test]
fn a_renamed_net_is_one_entry_that_ranks_first() {
    let after = board(&[&FOOTPRINT.replace("\"SIG\"", "\"CLK\""), GROUND, &INNER.replace("\"SIG\"", "\"CLK\"")]);
    let diff = diff_boards(&base(), &after);
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    let entry = &diff.entries[0];
    assert_eq!((entry.category, entry.name.as_str(), entry.headline.as_str()), (Category::Rename, "SIG \u{2192} CLK", "renamed \u{b7} 1 pad, 1 track segment"));
    let moved = FOOTPRINT.replace("\"SIG\"", "\"CLK\"").replace("(at 10 10)", "(at 12 10)");
    let diff = diff_boards(&base(), &board(&[&moved, GROUND, &INNER.replace("\"SIG\"", "\"CLK\"")]));
    assert_eq!(diff.entries[0].category, Category::Rename, "{:?}", diff.entries);
    assert_eq!(diff.entries.len(), 2, "{:?}", diff.entries);
}

#[test]
fn a_custom_pad_outline_read_twice_is_not_a_change() {
    let custom = FOOTPRINT.replace("(pad \"1\" smd rect (at -1 0) (size 0.8 0.9) (layers \"F.Cu\" \"F.Mask\")", "(pad \"1\" smd custom (at -1 0) (size 0.2 0.2) (layers \"F.Cu\" \"F.Mask\") (options (clearance outline) (anchor rect)) (primitives (gr_poly (pts (xy 0 0) (xy 1 0) (xy 1 1)) (width 0.1) (fill yes)))");
    let diff = diff_boards(&board(&[&custom]), &board(&[&custom]));
    assert!(diff.is_empty(), "{:?}", diff.changes);
    let diff = diff_boards(&board(&[&custom]), &board(&[&custom.replace("(xy 1 1)", "(xy 1 2)")]));
    assert_eq!(diff.entries.len(), 1, "{:?}", diff.changes);
    assert_eq!(diff.entries[0].headline, "pad 1 custom shape outline");
}

#[test]
fn a_brd_file_that_is_not_a_kicad_board_is_refused_with_the_way_to_convert_it() {
    let temp = Temp::new();
    write(temp.path(), "a.brd", "<?xml version=\"1.0\"?><eagle></eagle>");
    let args = ["a.brd".to_string(), "a.brd".to_string()];
    let error = resolve_pair(DocKind::Board, &args, temp.path()).expect("the files exist").diff().unwrap_err().to_string();
    assert!(error.contains("not a KiCad legacy board") && error.contains("kelvin pcb import"), "{error}");
}

#[test]
#[ignore = "release: Diffs every corpus board/schematic against itself"]
fn every_corpus_file_equals_itself() {
    use rayon::prelude::*;
    let root = crate::test_ref::reference("kicad");
    let mut files = Vec::new();
    let mut folders = vec![root.join("demos"), root.join("qa/data")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("the corpus folder lists").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e, "kicad_pcb" | "brd" | "kicad_sch" | "sch")) {
                files.push(path);
            }
        }
    }
    files.sort();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(8).stack_size(64 << 20).build().expect("a thread pool");
    let results: Vec<(String, Option<bool>, Result<usize, String>)> = pool.install(|| {
        files
            .par_iter()
            .map(|path| {
                let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_string();
                let kind = if matches!(extension.as_str(), "kicad_pcb" | "brd") { DocKind::Board } else { DocKind::Schematic };
                let outcome = std::panic::catch_unwind(|| {
                    let name = path.to_string_lossy().into_owned();
                    let pair = resolve_pair(kind, &[name.clone(), name], &root).map_err(|error| error.to_string())?;
                    let older = match kind {
                        DocKind::Board => pair.before.board().map_err(|error| error.to_string())?.file_format_version_at_load < 20_250_000,
                        DocKind::Schematic => pair.before.schematic().map_err(|error| error.to_string())?.schematic.screens.iter().any(|s| s.screen.version < 20_250_000),
                    };
                    let diff = pair.diff().map_err(|error| error.to_string())?;
                    if !diff.is_empty() {
                        eprintln!("DIFFERS {}: {}", path.display(), text_report(&diff, "", 4));
                    }
                    Ok::<_, String>((older, diff.entries.len()))
                });
                match outcome {
                    Ok(Ok((older, entries))) => (extension, Some(older), Ok(entries)),
                    Ok(Err(error)) => (extension, None, Err(format!("{}: {error}", path.display()))),
                    Err(_) => (extension, None, Err(format!("panic on {}", path.display()))),
                }
            })
            .collect()
    });
    let mut totals: std::collections::BTreeMap<(String, &str), [usize; 3]> = Default::default();
    let mut rejected: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut real_failures = Vec::new();
    for ((extension, older, outcome), path) in results.iter().zip(&files) {
        let age = match older {
            Some(true) => "older",
            Some(false) => "current",
            None => "not loaded",
        };
        let total = totals.entry((extension.clone(), age)).or_default();
        total[0] += 1;
        match outcome {
            Ok(0) => total[1] += 1,
            Ok(_) => total[2] += 1,
            Err(error) => match rejection_class(path, error) {
                Some(class) => *rejected.entry(class).or_default() += 1,
                None => real_failures.push(error.clone()),
            },
        }
    }
    for ((extension, age), [all, equal, different]) in &totals {
        eprintln!("{extension:10} {age:10} {all:5} files, {equal:5} equal to themselves, {different} with differences");
    }
    let loaded: usize = totals.iter().filter(|((_, age), _)| *age != "not loaded").map(|(_, [all, ..])| all).sum();
    eprintln!("corpus self-diff: loaded {loaded} / rejected {rejected:?} / real failures {}", real_failures.len());
    assert!(real_failures.is_empty(), "{real_failures:#?}");
    assert!(results.iter().all(|(_, _, outcome)| !matches!(outcome, Ok(entries) if *entries > 0)));
}

fn rejection_class(path: &std::path::Path, error: &str) -> Option<&'static str> {
    use crate::import::schematic_format::{guess_schematic_file_type, SchematicFileType};
    let name = path.file_name()?.to_str()?;
    let extension = path.extension()?.to_str()?;
    if error.contains("newer than KiCad 10") || error.contains("written by a newer KiCad") {
        return Some("newer than KiCad 10");
    }
    let foreign_board = extension == "brd" && (crate::import::allegro::can_read_board(path) || crate::import::eagle::pcb_io_eagle::can_read_board(path));
    let foreign_schematic = extension == "sch" && guess_schematic_file_type(path).is_some_and(|kind| !matches!(kind, SchematicFileType::Legacy | SchematicFileType::Kicad));
    if foreign_board || foreign_schematic {
        return Some("foreign format");
    }
    const NEGATIVE_FIXTURES: [&str; 5] = ["fakeboard.brd", "fakeboard.kicad_pcb", "random.sch", "legacy_kicad.sch", "v13_header.brd"];
    NEGATIVE_FIXTURES.contains(&name).then_some("negative fixture")
}

#[test]
fn a_footprint_without_reference_and_value_fields_equals_itself() {
    let bare = "(footprint \"TestPad\" (layer \"F.Cu\") (at 6.5 5) (pad \"1\" smd rect (at 0 0) (size 1.5 1.5) (layers \"F.Cu\" \"F.Mask\")))";
    let text = board_text(&[bare]);
    let (first, second) = (crate::pcb::parse_board(&text).expect("parses"), crate::pcb::parse_board(&text).expect("parses"));
    let diff = diff_boards(&first, &second);
    assert!(diff.is_empty(), "{:?}", diff.changes);
}
