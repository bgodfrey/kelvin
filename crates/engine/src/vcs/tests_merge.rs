use std::collections::BTreeSet;

use crate::kiid::Kiid;

use super::tests::{Temp, git_in, repository, write};
use super::three_way::{Take, merge_texts};
use super::*;

fn uuid(number: u32) -> Kiid {
    Kiid::parse(&format!("00000000-0000-4000-8000-{number:012}")).unwrap()
}

fn line(number: u32, end: i32, layer: &str, width: &str) -> String {
    format!(
        "(gr_line (start 0 0) (end {end} 0) (stroke (width {width}) (type default)) (layer \"{layer}\") (uuid \"00000000-0000-4000-8000-{number:012}\"))\n"
    )
}

fn board(items: &str) -> String {
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6) (legacy_teardrops no)) \
         (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user \"F.Silkscreen\") (7 \"B.SilkS\" user \"B.Silkscreen\") \
         (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) {items} (embedded_fonts no))\n"
    )
}

fn set(numbers: &[u32]) -> BTreeSet<Kiid> {
    numbers.iter().map(|number| uuid(*number)).collect()
}

fn parse(text: &str) -> crate::pcb::board::Board {
    crate::pcb::parse_board(text).unwrap()
}

#[test]
fn an_item_differs_by_what_kicad_compares_and_not_by_the_rest() {
    let base = board(&(line(1, 10, "F.SilkS", "0.1") + &line(2, 10, "F.SilkS", "0.1")));
    let changed = |items: String| compare_boards(&parse(&base), &parse(&board(&items))).changed;
    let both = |first: String| first + &line(2, 10, "F.SilkS", "0.1");
    assert!(changed(both(line(1, 10, "F.SilkS", "0.1"))).is_empty());
    assert_eq!(changed(both(line(1, 11, "F.SilkS", "0.1"))), [uuid(1)]);
    assert_eq!(changed(both(line(1, 10, "B.SilkS", "0.1"))), [uuid(1)]);
    assert_eq!(changed(both(line(1, 10, "F.SilkS", "0.2"))), [uuid(1)]);
    let colored = "(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type default) (color 255 0 0 1)) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000001\"))\n".to_string();
    assert!(changed(both(colored)).is_empty());
    let text = |content: &str, at: &str| {
        format!("(gr_text \"{content}\" (at {at} 0) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000009\") (effects (font (size 1 1) (thickness 0.15))))\n")
    };
    let with_text = board(&(text("A", "1 1") + &line(2, 10, "F.SilkS", "0.1")));
    let other_text = board(&(text("B", "1 1") + &line(2, 10, "F.SilkS", "0.1")));
    assert_eq!(compare_boards(&parse(&with_text), &parse(&other_text)).changed, [uuid(9)]);
    let moved = board(&(text("A", "2 2") + &line(2, 10, "F.SilkS", "0.1")));
    assert_eq!(compare_boards(&parse(&with_text), &parse(&moved)).changed, [uuid(9)]);
}

fn footprint(at: &str, pad_at: &str) -> String {
    format!(
        "(footprint \"Test:Part\" (layer \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000050\") (at {at}) \
         (property \"Reference\" \"U1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-000000000051\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"V\" (at 0 3 0) (layer \"F.Fab\") (uuid \"00000000-0000-4000-8000-000000000052\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at {pad_at}) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000053\")))\n"
    )
}

#[test]
fn a_footprint_differs_through_its_pads_and_not_through_its_own_position() {
    let base = parse(&board(&footprint("10 10", "0 0")));
    let same_pads = parse(&board(&footprint("10 10", "0 0")));
    assert!(compare_boards(&base, &same_pads).changed.is_empty());
    let moved_pad = parse(&board(&footprint("10 10", "1 0")));
    assert_eq!(compare_boards(&base, &moved_pad).changed, [uuid(50)]);
}

#[test]
fn a_conflicted_board_file_is_merged_from_the_three_stages_of_the_index() {
    let temp = Temp::new();
    let item = |number, end| line(number, end, "F.SilkS", "0.1");
    let repo = repository(temp.path(), &[("b.kicad_pcb", &board(&[item(1, 10), item(2, 10), item(3, 10), item(4, 10)].concat()))]);
    git_in(temp.path(), &["checkout", "-q", "-b", "theirs"]);
    write(temp.path(), "b.kicad_pcb", &board(&[item(1, 12), item(2, 12), item(4, 10)].concat()));
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "theirs"]);
    git_in(temp.path(), &["checkout", "-q", "main"]);
    write(temp.path(), "b.kicad_pcb", &board(&[item(1, 11), item(3, 11), item(4, 10)].concat()));
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "ours"]);
    let merged = std::process::Command::new("git").arg("-C").arg(temp.path()).args(["merge", "theirs"]).output().unwrap();
    assert!(!merged.status.success());
    let merge = repo.pcb_merge("b.kicad_pcb").unwrap();
    assert_eq!((merge.both_modified, merge.they_modified_we_deleted, merge.we_modified_they_deleted), (set(&[1]), set(&[2]), set(&[3])));
    assert!(matches!(repo.pcb_merge("missing.kicad_pcb"), Err(PcbMergeError::NotFound(_))));
}

#[test]
fn a_pull_keeps_both_peoples_work_and_changes_nothing_until_clashes_are_answered() {
    let text = |number: u32, words: &str, at: &str| {
        format!("\t(gr_text \"{words}\"\n\t\t(at {at} 0)\n\t\t(layer \"F.SilkS\")\n\t\t(uuid \"00000000-0000-4000-8000-{number:012}\")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1 1)\n\t\t\t\t(thickness 0.15)\n\t\t\t)\n\t\t)\n\t)\n")
    };
    let file = |items: &[String]| board(&format!("\n{}", items.concat()));
    let temp = Temp::new();
    let (repo, work, other) = super::tests::tracked(&temp);
    let commit = |dir: &std::path::Path, contents: String| {
        write(dir, "b.kicad_pcb", &contents);
        write(dir, "c.kicad_pcb", &contents);
        git_in(dir, &["add", "b.kicad_pcb", "c.kicad_pcb"]);
        git_in(dir, &["commit", "-q", "-m", "board"]);
    };
    commit(&work, file(&[text(1, "one", "1 1"), text(2, "two", "2 2")]));
    git_in(&work, &["push", "-q", "origin", "main"]);
    git_in(&other, &["pull", "-q", "origin", "main"]);
    commit(&other, file(&[text(1, "theirs", "1 1"), text(2, "two", "9 9"), text(3, "new from them", "3 3")]));
    git_in(&other, &["push", "-q", "origin", "main"]);
    let mine = file(&[text(1, "ours", "1 1"), text(2, "two, ours", "2 2"), text(4, "new from us", "4 4")]);
    commit(&work, mine.clone());
    let head = git_in(&work, &["rev-parse", "HEAD"]);
    let limit = std::time::Duration::from_secs(300);

    git_in(&work, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    write(&work, "side.txt", "staged");
    git_in(&work, &["add", "side.txt"]);
    git_in(&work, &["commit", "-q", "-m", "side"]);
    git_in(&work, &["checkout", "-q", "main"]);
    git_in(&work, &["merge", "-q", "--no-ff", "--no-commit", "side"]);
    assert_eq!(repo.pull(limit).result, PullResult::DirtyWorkdir);
    assert_eq!(git_in(&work, &["status", "--porcelain"]).trim(), "A  side.txt");
    git_in(&work, &["merge", "--abort"]);

    let asked = repo.pull(limit);
    assert_eq!(asked.result, PullResult::Conflict);
    assert_eq!(asked.clashes.iter().map(|(_, clash)| clash.id.clone()).collect::<Vec<_>>(), [uuid(1).to_string(), uuid(1).to_string()]);
    assert_eq!(git_in(&work, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_in(&work, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(work.join("b.kicad_pcb")).unwrap(), mine);

    let ids: Vec<_> = asked.clashes.iter().map(|(file, clash)| crate::core::clash_json(file, clash)["id"].as_str().unwrap().to_owned()).collect();
    let take = crate::core::take_of(Some(&serde_json::json!({ &ids[0]: "theirs", &ids[1]: "ours" }))).unwrap();
    let joined = repo.pull_taking(limit, &take);
    assert_eq!(joined.result, PullResult::Success, "{}", joined.message);
    let written = std::fs::read_to_string(work.join("b.kicad_pcb")).unwrap();
    for held in ["\"theirs\"", "\"two, ours\"", "(at 9 9 0)", "new from them", "new from us"] {
        assert!(written.contains(held), "{held} is missing from {written}");
    }
    assert!(!written.contains("\"ours\""));
    let second = std::fs::read_to_string(work.join("c.kicad_pcb")).unwrap();
    assert!(second.contains("\"ours\"") && !second.contains("\"theirs\""), "{second}");
    assert_eq!(parse(&written).drawings.len(), 4);
    assert_eq!(git_in(&work, &["rev-list", "--parents", "-n", "1", "HEAD"]).split_whitespace().count(), 3);
    competing_and_one_sided_settings_are_never_lost();
    filled_task_conflicts();
}

fn joined(name: &str, [base, ours, theirs]: [&str; 3]) -> (Vec<String>, String) {
    let merged = merge_texts(std::path::Path::new(name), base, ours, theirs, &Take::default()).unwrap();
    (merged.clashes.iter().flat_map(|clash| clash.fields.clone()).collect(), merged.text)
}

fn competing_and_one_sided_settings_are_never_lost() {
    let part = |name: &str, x: u32, layer: &str, sheet: &str, note: &str, filter: &str| {
        format!(
            "(footprint \"{name}\" (version 20260206) (generator \"pcbnew\") (layer \"{layer}\") (descr \"{sheet}\") {note}(property ki_fp_filters \"{filter}\") \
             (pad \"1\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000001\")))\n"
        )
    };
    let base = part("A", 0, "F.Cu", "d", "", "f");
    let (clashes, text) = joined("p.kicad_mod", [&base, &part("A", 1, "F.Cu", "d", "", "f"), &part("B", 0, "B.Cu", "new", "(tags \"t\") ", "g")]);
    assert!(clashes.is_empty(), "{clashes:?}");
    assert_eq!(text, part("B", 1, "B.Cu", "new", "(tags \"t\") ", "g"));
    let ours = part("C", 0, "B.Cu", "mine", "(tags \"a\") ", "h");
    let (clashes, text) = joined("p.kicad_mod", [&base, &ours, &part("B", 0, "In1.Cu", "yours", "(tags \"b\") ", "i")]);
    assert_eq!(clashes, ["name", "layer", "descr", "content", "ki_fp_filters"]);
    assert_eq!(text, ours);
    let titled = |one: &str, two: &str| board(&format!("(title_block {one} {two})"));
    let base = titled("(comment 1 \"a\")", "(comment 2 \"b\")");
    let (clashes, text) = joined("b.kicad_pcb", [&base, &titled("", "(comment 2 \"b\")"), &titled("(comment 1 \"a\")", "(comment 2 \"c\")")]);
    assert!(clashes.is_empty(), "{clashes:?}");
    assert!(text.contains("\"c\"") && !text.contains("comment 1"), "{text}");
    let zone = |polygons: &[u32]| {
        let outlines: String = polygons.iter().map(|at| format!("(polygon (pts (xy {at} 0) (xy 9 0) (xy 9 9)))")).collect();
        board(&format!("(zone (net \"GND\") (layer \"F.Cu\") (uuid \"00000000-0000-4000-8000-000000000002\") {outlines})"))
    };
    let (clashes, _) = joined("b.kicad_pcb", [&zone(&[1, 2]), &zone(&[2]), &zone(&[1])]);
    assert_eq!(clashes.len(), 1, "{clashes:?}");
}

fn filled_task_conflicts() {
    use crate::core::{Engine, task_merge::{self, Prepared}};
    use super::three_way::Side;

    let dir = Temp::new();
    let filled = r#"(zone (net "GND") (layer "F.Cu") (uuid "00000000-0000-4000-8000-000000000002")
        (polygon (pts (xy 2 0) (xy 9 0) (xy 9 9)))
        (filled_polygon (layer "F.Cu") (pts (xy 3 1) (xy 8 1) (xy 8 7))))"#;
    write(dir.path(), "b.kicad_pcb", &board(&(line(1, 10, "F.SilkS", "0.1") + filled)));
    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    let live = task_merge::snapshot(&engine).unwrap();
    let (path, text) = live.first_key_value().unwrap();
    assert!(text.contains("(filled_polygon") && text.contains("(xy 2 0)") && text.contains("(end 10 0)"), "{text}");
    let changed = |end, corner| [(path.clone(), text.replace("(end 10 0)", end).replace("(xy 2 0)", corner))].into();
    let proposed = changed("(end 12 0)", "(xy 4 0)");
    let base = changed("(end 11 0)", "(xy 2 0)");
    let moved = changed("(end 11 0)", "(xy 4 0)");
    let Prepared::Ready(draft) = task_merge::prepare(&mut engine, &base, &moved, &Default::default(), None).unwrap() else { panic!() };
    assert_eq!(task_merge::snapshot(&engine).unwrap(), live);
    engine.commit_parked(draft, "separate edits", crate::core::Author::Human).unwrap();
    let saved = &task_merge::snapshot(&engine).unwrap()[path];
    assert!(saved.contains("(end 10 0)") && saved.contains("(xy 4 0)") && !saved.contains("(xy 3 1)"), "{saved}");
    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    let without = |end| {
        let mut board = text.replace("(end 10 0)", end);
        let span = crate::sexpr::parse(&board).unwrap().child("zone").unwrap().span.clone();
        board.replace_range(span, "");
        [(path.clone(), board)].into()
    };
    let Prepared::Ready(removed) = task_merge::prepare(&mut engine, &base, &without("(end 11 0)"), &Default::default(), None).unwrap() else { panic!() };
    engine.commit_parked(removed, "remove the zone", crate::core::Author::Human).unwrap();
    let bare = task_merge::snapshot(&engine).unwrap();
    assert!(bare[path].contains("(end 10 0)") && !bare[path].contains("(zone "));
    let Prepared::Ready(added) = task_merge::prepare(&mut engine, &without("(end 11 0)"), &moved, &Default::default(), None).unwrap() else { panic!() };
    engine.commit_parked(added, "add the zone", crate::core::Author::Human).unwrap();
    assert_eq!(&task_merge::snapshot(&engine).unwrap()[path], saved);
    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    let blocked = task_merge::prepare(&mut engine, &base, &proposed, &Default::default(), None).err().expect("a known zone blocker precedes the line conflict");
    assert!(blocked.contains("b.kicad_pcb") && blocked.contains("zone"), "{blocked}");
    let base = changed("(end 11 0)", "(xy 1 0)");
    let Prepared::Conflicts(first) = task_merge::prepare(&mut engine, &base, &proposed, &Default::default(), None).unwrap() else { panic!() };
    assert_eq!(first.iter().map(|(_, c)| c.kind.as_str()).collect::<Vec<_>>(), ["zone"]);
    let revision = Some(engine.revision());
    let take = |side| [(path.clone(), Take { each: [(first[0].1.id.clone(), side)].into(), ..Default::default() })].into();
    assert!(task_merge::prepare(&mut engine, &base, &proposed, &take(Side::Theirs), revision).is_err());
    let Prepared::Conflicts(rest) = task_merge::prepare(&mut engine, &base, &proposed, &take(Side::Ours), revision).unwrap() else { panic!() };
    assert_eq!(rest.iter().map(|(_, c)| c.kind.as_str()).collect::<Vec<_>>(), ["gr_line"]);
    let mut reviewed = take(Side::Ours);
    reviewed.get_mut(path).unwrap().each.insert(rest[0].1.id.clone(), Side::Theirs);
    let Prepared::Ready(draft) = task_merge::prepare(&mut engine, &base, &proposed, &reviewed, revision).unwrap() else { panic!() };
    assert_eq!(task_merge::snapshot(&engine).unwrap(), live);
    engine.commit_parked(draft, "reviewed", crate::core::Author::Human).unwrap();
    assert_eq!(task_merge::snapshot(&engine).unwrap(), changed("(end 12 0)", "(xy 2 0)"));

    let dir = Temp::new();
    write(dir.path(), "b.kicad_pcb", &board(""));
    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    let live = task_merge::snapshot(&engine).unwrap();
    let (path, text) = live.first_key_value().unwrap();
    let titled = |title: &str| {
        [(
            path.clone(),
            text.replacen(
                "(paper \"A4\")",
                &format!("(paper \"A4\") (title_block (title \"{title}\"))"),
                1,
            ),
        )]
        .into()
    };
    let proposed = titled("Bot");
    let Prepared::Ready(draft) =
        task_merge::prepare(&mut engine, &live, &proposed, &Default::default(), None).unwrap()
    else {
        panic!()
    };
    engine
        .commit_parked(draft, "title", crate::core::Author::Human)
        .unwrap();
    assert!(task_merge::snapshot(&engine).unwrap()[path].contains("(title \"Bot\")"));
    engine.undo().unwrap();
    assert_eq!(task_merge::snapshot(&engine).unwrap(), live);

    let unsupported = [(
        path.clone(),
        text.replacen("(paper \"A4\")", "(paper \"A4\") (embedded_files)", 1),
    )]
    .into();
    let unsupported_error = task_merge::prepare(&mut engine, &live, &unsupported, &Default::default(), None)
        .err()
        .expect("an empty embedded_files list is not a board setting");
    assert!(
        unsupported_error.contains("differs from the merge at embedded_files"),
        "{unsupported_error}"
    );
    assert_eq!(task_merge::snapshot(&engine).unwrap(), live);

    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    engine
        .apply_batch(&[crate::core::Call {
            command: "board.set_title_block".into(),
            args: serde_json::json!({ "title": "User" }),
        }])
        .unwrap();
    let layered = [(
        path.clone(),
        text.replace(
            "(2 \"B.Cu\" signal)",
            "(4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal)",
        )
        .replace(
            "(embedded_fonts no)",
            &format!("{}(embedded_fonts no)", line(1, 10, "F.SilkS", "0.1")),
        ),
    )]
    .into();
    let before_merge = task_merge::snapshot(&engine).unwrap();
    let Prepared::Ready(draft) =
        task_merge::prepare(&mut engine, &live, &layered, &Default::default(), None).unwrap()
    else {
        panic!()
    };
    engine
        .commit_parked(draft, "layers", crate::core::Author::Human)
        .unwrap();
    let merged = &task_merge::snapshot(&engine).unwrap()[path];
    assert!(
        merged.contains("(title \"User\")")
            && merged.contains("\"In1.Cu\"")
            && merged.contains("\"In2.Cu\"")
            && merged.contains("(end 10 0)"),
        "{merged}"
    );
    engine.undo().unwrap();
    assert_eq!(task_merge::snapshot(&engine).unwrap(), before_merge);

    let mut engine = Engine::open(&dir.path().join("b.kicad_pcb")).unwrap();
    let untouched = task_merge::snapshot(&engine).unwrap();
    engine
        .apply_batch(&[crate::core::Call {
            command: "board.set_title_block".into(),
            args: serde_json::json!({ "title": "User" }),
        }])
        .unwrap();
    let before_clash = task_merge::snapshot(&engine).unwrap();
    let Prepared::Conflicts(conflicts) = task_merge::prepare(
        &mut engine,
        &live,
        &titled("Bot"),
        &Default::default(),
        None,
    )
    .unwrap() else {
        panic!()
    };
    assert!(!conflicts.is_empty());
    assert_eq!(task_merge::snapshot(&engine).unwrap(), before_clash);
    assert_ne!(before_clash, untouched);

    let teardrop_dir = Temp::new();
    let teardrop = |x: u32| {
        format!(
            "(zone (net \"GND\") (layer \"F.Cu\") (attr (teardrop (type track_end))) (polygon (pts (xy {x} 0) (xy 9 0) (xy 9 9))))"
        )
    };
    write(
        teardrop_dir.path(),
        "b.kicad_pcb",
        &board(&(teardrop(1) + "\n" + &teardrop(2))).replace("legacy_teardrops no", "legacy_teardrops yes"),
    );
    let mut engine = Engine::open(&teardrop_dir.path().join("b.kicad_pcb")).unwrap();
    let live = task_merge::snapshot(&engine).unwrap();
    let (path, text) = live.first_key_value().unwrap();
    assert_eq!(text.matches("(teardrop").count(), 2, "{text}");
    let changed_copper = text.replacen("(xy 9 9)", "(xy 8 9)", 1);
    assert_ne!(changed_copper, *text);
    let with_title = changed_copper.replacen("(paper \"A4\")", "(paper \"A4\") (title_block (title \"Changed\"))", 1);
    for proposed in [changed_copper, with_title] {
        let result = task_merge::prepare(&mut engine, &live, &[(path.clone(), proposed)].into(), &Default::default(), None);
        assert!(matches!(result, Err(ref reason) if reason.contains("Unsupported task changes")), "the proposed polygon must not be discarded");
        assert_eq!(task_merge::snapshot(&engine).unwrap(), live);
    }
    let swapped = {
        let root = crate::sexpr::parse(text).unwrap();
        let zones: Vec<_> = root
            .children()
            .filter(|node| node.name() == "zone")
            .map(|node| node.span.clone())
            .collect();
        assert_eq!(zones.len(), 2);
        let mut out = String::new();
        let mut from = 0;
        for (at, source) in zones.iter().zip([&zones[1], &zones[0]]) {
            out.push_str(&text[from..at.start]);
            out.push_str(&text[source.clone()]);
            from = at.end;
        }
        out.push_str(&text[from..]);
        out
    };
    assert!(matches!(
        task_merge::prepare(
            &mut engine,
            &live,
            &[(path.clone(), swapped)].into(),
            &Default::default(),
            None
        )
        .unwrap(),
        Prepared::Unchanged
    ));
    assert_eq!(task_merge::snapshot(&engine).unwrap(), live);

    let project_dir = Temp::new();
    write(project_dir.path(), "b.kicad_pcb", &board(""));
    write(project_dir.path(), "b.kicad_pro", "{}");
    let mut engine = Engine::open(&project_dir.path().join("b.kicad_pcb")).unwrap();
    engine
        .apply_batch(&[
            crate::core::Call {
                command: "constraints.set".into(),
                args: serde_json::json!({ "min_clearance_mm": 0.15 }),
            },
            crate::core::Call {
                command: "mask_paste.set".into(),
                args: serde_json::json!({ "solder_mask_expansion": 50_000 }),
            },
        ])
        .unwrap();
    let project_before = engine.project.as_ref().unwrap().file.write();
    let mask_before = engine
        .query("setup", &serde_json::json!({ "page": "mask_paste" }))
        .unwrap();
    let live = task_merge::snapshot(&engine).unwrap();
    let (path, text) = live.first_key_value().unwrap();
    let proposed = [(
        path.clone(),
        text.replacen(
            "(paper \"A4\")",
            "(paper \"A4\") (title_block (title \"Bot\"))",
            1,
        ),
    )]
    .into();
    let Prepared::Ready(draft) =
        task_merge::prepare(&mut engine, &live, &proposed, &Default::default(), None).unwrap()
    else {
        panic!()
    };
    engine
        .commit_parked(draft, "title", crate::core::Author::Human)
        .unwrap();
    assert_eq!(
        engine.project.as_ref().unwrap().file.write(),
        project_before
    );
    assert_eq!(
        engine
            .query("setup", &serde_json::json!({ "page": "mask_paste" }))
            .unwrap(),
        mask_before
    );
}
