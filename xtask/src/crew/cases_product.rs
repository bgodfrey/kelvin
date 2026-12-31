use super::*;

pub(super) fn product(base: &Path) -> Outcome {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/assembly/example/relay.kelvin-assembly");
    let original = kelvin_engine::assembly::read(&source).map_err(|e| e.to_string())?;
    let mut broken = original.links.clone();
    let other = broken[0].pins[3][1].clone();
    broken[0].pins[3][1] = broken[0].pins[0][1].clone();
    broken[0].pins[0][1] = other;
    let change = |links| format!("return kelvin.assembly.change({})", json!({"link":links}));
    let steps = scripts(vec![
        ("lead", json!([
            {"do":change(broken)},
            {"crew":{"start":[{"name":"first","bot":"reviewer","job":"Check the faulty cable"}]}},
            {"wait":["first"]},{"do":change(original.links)},
            {"crew":{"start":[{"name":"left","bot":"layout","board":"main","job":"Mark left"},{"name":"right","bot":"layout","board":"output","job":"Mark right"}]}},
            {"wait":["left","right"]},{"crew":{"take":"left"}},{"crew":{"take":"right"}},
            {"crew":{"start":[{"name":"audit","bot":"reviewer","job":"Check the assembly"}]}},
            {"wait":["audit"]},{"end":"Both marked."}
        ])),
        ("left", json!([{"edit":"LEFTMARK"},{"end":"Left done."}])),
        ("right", json!([{"edit":"RIGHTMARK"},{"end":"Right done."}])),
        ("first", json!([{"refused":{"args":{"accept_assembly":true},"expect":"Review refused"}},{"end":"Repair the cable."}])),
        ("audit", json!([{"crew":{"accept_assembly":true}},{"end":"Checked."}])),
    ]);
    let world = World::new(base, "product", false, &steps)?;
    let file = crew::make(&world.root.join("source"), &source)?;
    let mut mates = team(1);
    mates.push(Teammate { bot: "reviewer".into(), access: Job::Read, ..mates[0].clone() });
    let id = world.open(Some(file.clone()), mates, vec![], false)?;
    finish(world.run(30)?)?;
    let errors = world.lines("errors.log");
    require(errors.is_empty(), &errors.join(" / "))?;
    all_done(&world)?;
    require(world.lines("refused.log").iter().any(|line| line.starts_with("true Review refused")), "Faulty assembly passed review")?;
    require(world.lines("peak.log").iter().any(|line| line.parse::<usize>().is_ok_and(|n| n >= 3)), "Helpers did not overlap")?;
    let dir = crew::crews(&world.work()).join(id);
    let changes = crew::proposal(&dir)?;
    for (name, mark) in [("main","LEFTMARK"),("output","RIGHTMARK")] {
        let path = PathBuf::from(format!("{name}/{name}.kicad_pcb"));
        require(changes.proposed[&path].contains(mark) && !changes.original[&path].contains(mark), "Missing board mark")?;
    }
    let path = Path::new("relay.kelvin-assembly");
    let model: kelvin_engine::assembly::Assembly = serde_json::from_str(&changes.proposed[path]).map_err(|e| e.to_string())?;
    require(model.accepted.is_some(), "No acceptance")?;
    let result = crew::apply_product(&dir, &file, &changes, &Default::default(), None)?;
    require(matches!(result, crew::ProductResult::Applied), "Clean merge failed")?;
    for (name, mark) in [("main","LEFTMARK"),("output","RIGHTMARK")] {
        let path = file.parent().ok_or("No source")?.join(format!("{name}/{name}.kicad_pcb"));
        require(std::fs::read_to_string(path).map_err(|e| e.to_string())?.contains(mark), "Delivery lost a board")?;
    }
    crew::undo_product(&dir)?;
    require(kelvin_engine::assembly::read(&file).map_err(|e| e.to_string())?.accepted.is_none(), "Undo kept the review")?;
    let source_dir = file.parent().ok_or("No source")?;
    let main = Path::new("main/main.kicad_pcb");
    let output = source_dir.join("output/output.kicad_pcb");
    let other = std::fs::read(&output).map_err(|e| e.to_string())?;
    std::fs::write(source_dir.join(main), changes.proposed[main].replace("LEFTMARK", "USERMARK")).map_err(|e| e.to_string())?;
    let crew::ProductResult::Conflicts(revision, conflicts) = crew::apply_product(&dir, &file, &changes, &Default::default(), None)? else { return Err("Expected a clash".into()) };
    require(conflicts.iter().all(|(path, _)| path == main) && std::fs::read(&output).map_err(|e| e.to_string())? == other, "Clash changed the other board")?;
    let takes = [(main.to_owned(), kelvin_engine::vcs::three_way::Take::all(kelvin_engine::vcs::three_way::Side::Theirs))].into_iter().collect();
    let result = crew::apply_product(&dir, &file, &changes, &takes, Some(revision))?;
    require(matches!(result, crew::ProductResult::Applied) && std::fs::read_to_string(source_dir.join(main)).map_err(|e| e.to_string())?.contains("LEFTMARK"), "Clash choice failed")?;
    let crew = world.crew()?.crew;
    let lead = crew.lead().ok_or("Missing lead")?;
    let copy = crew::working_project(&world.work(), &lead.seat.run)?;
    let board = copy.parent().ok_or("Missing root")?.join("main/main.kicad_pcb");
    let text = std::fs::read_to_string(&board).map_err(|e| e.to_string())?;
    std::fs::write(board, text.replace("LEFTMARK", "STALE")).map_err(|e| e.to_string())?;
    require(crew::proposal(&dir).is_err(), "Stale review allowed")?;
    let mut escaped = kelvin_engine::assembly::read(&file).map_err(|e| e.to_string())?;
    escaped.boards[0].project = "../../project/p.kicad_pro".into();
    kelvin_engine::assembly::write(&file, &escaped).map_err(|e| e.to_string())?;
    let why = crew::make(&world.root.join("escape"), &file).expect_err("An outside board was copied");
    require(why.contains("outside") && why.contains("p.kicad_pro"), &why)?;
    let fresh = World::new(base, "newproduct", false, &scripts(vec![("lead", json!([
        {"crew":{"product":{"name":"Relay","boards":[{"id":"main","at":[0,0,0]},{"id":"output","at":[40,0,0]}],"links":[]}}},
        {"end":"Created."}
    ]))]))?;
    fresh.open(None, vec![], vec![], false)?;
    finish(fresh.run(30)?)?;
    let listed = fresh.crew()?;
    let path = crew::working_project(&fresh.work(), &listed.crew.lead().ok_or("No lead")?.seat.run)?;
    let made = kelvin_engine::assembly::Loaded::open(&path).map_err(|e| format!("{e}: {:?}", fresh.lines("errors.log")))?;
    require(made.boards.len() == 2 && made.missing.is_empty(), "Two new projects did not reopen")?;
    Ok("Two concurrent board helpers, refused then accepted, delivery, undo, clash, stale review, outside link and two new boards".into())
}
