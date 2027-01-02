use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::flex::RigidFlex;
use crate::pcb::flex::derived::{DerivedItem, expected_with_uuids, saved_digest};
use crate::pcb::flex::fold::Folded;
use crate::pcb::flex::layout::{Layout, Level};
use crate::pcb::flex::stack::strain;
use crate::pcb::item::Drawing;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::queries::QueryDef;
use super::{CommandError, Engine, ReadScope};

pub(super) const REPORT: QueryDef = QueryDef {
    name: "board.rigid_flex",
    effects: &[],
    scope: ReadScope::Board,
    title: "Inspect rigid-flex stackups",
    description: "Read the project definition, copper layers, thicknesses, bend strain and layout problems. Lengths are in nm. Run DRC for copper and hole violations.",
    args: &[],
    run: report,
};

pub(super) const SET: CommandDef = CommandDef {
    name: "board_layers.set_rigid_flex",
    effects: &[],
    title: "Set rigid-flex stackups",
    description: "Replace the regional stackups and regenerate their board keepouts and labels in one undoable edit. Start with the definition from board.rigid_flex. Use a closed drawing for each outline and a straight line for each bend.",
    args: &[
        ArgDef::new("definition", ArgKind::Json, "Version 1. Each region needs a name, kind (rigid or flex), outline UUID, top and bottom stack layers. Bends use a name, line UUID, angle in degrees, inside radius in nm and usage (static or dynamic). Use empty arrays to clear the layout.").required(),
    ],
    kicad_actions: &[],
    run: set,
};

fn invalid(reason: impl ToString) -> CommandError {
    CommandError::argument("definition", reason.to_string())
}

fn report(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let board = engine.design().open_board()?;
    let flex = RigidFlex::read(engine.project.as_ref().map(|project| &project.file)).map_err(invalid)?.unwrap_or_else(RigidFlex::empty);
    Ok(summary(board, &flex))
}

fn summary(board: &Board, flex: &RigidFlex) -> Value {
    let layout = Layout::new(board, flex);
    let folded = Folded::new(&layout, 1.0);
    let stacks: Vec<_> = layout.areas.iter().map(|area| json!({
        "name": flex.regions[area.region].name,
        "thickness_nm": area.stack.thickness(),
        "copper": area.stack.copper().into_iter().map(|layer| layer.name()).collect::<Vec<_>>(),
    })).collect();
    let bends: Vec<_> = layout.bands.iter().map(|band| json!({
        "name": band.name, "width_nm": band.width, "neutral_radius_nm": band.neutral_radius,
        "copper_strain": strain(&layout.areas[band.area].stack, band.neutral_radius),
    })).collect();
    let collisions = crate::pcb::flex::collision::check(flex, &layout, &folded);
    let problems: Vec<_> = layout.problems.iter().chain(&folded.problems).chain(&collisions).map(|finding| json!({
        "severity": if finding.level == Level::Error { "error" } else { "warning" },
        "message": finding.text, "at": [finding.at.x, finding.at.y],
        "items": finding.items.iter().map(ToString::to_string).collect::<Vec<_>>(),
    })).collect();
    json!({"definition": flex.json(), "stacks": stacks, "bends": bends, "problems": problems})
}

fn board_item(item: DerivedItem) -> Item {
    Item::Board(match item {
        DerivedItem::Area(zone) => BoardItem::Zone(zone),
        DerivedItem::Text(text) => BoardItem::Drawing(Drawing::Text(Box::new(text))),
    })
}

fn set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let old = RigidFlex::read(Some(commit.project_file()?)).map_err(invalid)?.unwrap_or_else(RigidFlex::empty);
    let mut next = RigidFlex::from_json(args.json("definition")).map_err(invalid)?;
    if !next.derived.is_empty() && next.derived != old.derived {
        return Err(invalid("Generated item IDs have changed. Read board.rigid_flex again."));
    }
    let board = commit.design().open_board()?;
    let layout = Layout::new(board, &next);
    if !next.is_empty() && let Some(problem) = layout.problems.iter().find(|problem| problem.level == Level::Error) {
        return Err(invalid(&problem.text));
    }
    let before = commit.project_file()?.get("kelvin.rigid_flex_digests").and_then(Value::as_object);
    let mut after: BTreeMap<_, _> = expected_with_uuids(&next, &layout, &old.derived).into_iter().collect();
    next.derived = after.iter().map(|(key, item)| (key.clone(), item.uuid())).collect();
    let digests: BTreeMap<_, _> = after.iter().map(|(key, item)| (key.clone(), item.digest(board))).collect();
    let mut changes = Vec::new();
    for (key, &id) in &old.derived {
        if !commit.design().board_items().any(|(_, item)| item.uuid() == id) {
            continue;
        }
        let kind = key.rsplit(':').next().unwrap_or_default();
        let previous = before.and_then(|map| map.get(key)).and_then(Value::as_str);
        if !saved_digest(board, &id, kind).is_some_and(|digest| Some(digest.as_str()) == previous) {
            return Err(invalid(format!("The generated item {key} changed. Review it before updating the stackup.")));
        }
        if let Some(new) = after.remove(key) {
            if digests.get(key).map(String::as_str) != previous {
                changes.push((id, Some(board_item(new))));
            }
        } else {
            changes.push((id, None));
        }
    }
    for (id, change) in changes {
        match change {
            Some(item) => commit.replace(DocId::Board, id, item)?,
            None => commit.remove(DocId::Board, id)?,
        }
    }
    for item in after.into_values() {
        commit.add(DocId::Board, board_item(item))?;
    }
    commit.edit_project(|file| {
        next.write(file);
        if digests.is_empty() {
            file.remove("kelvin.rigid_flex_digests");
        } else {
            file.set("kelvin.rigid_flex_digests", json!(digests));
        }
        Ok(())
    })?;
    commit.output(summary(commit.design().open_board()?, &next));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use crate::core::{Call, Engine};

    fn replace(engine: &mut Engine, definition: &Value) -> bool {
        engine.apply_batch(&[Call { command: "board_layers.set_rigid_flex".into(), args: json!({ "definition": definition }) }]).is_ok()
    }

    #[test]
    fn moving_a_fold_regenerates_its_areas_without_overwriting_a_hand_edit_or_missing_a_nearby_drill() {
        let dir = crate::test_ref::scratch("fold-line");
        let file = dir.join("bend.kicad_pcb");
        fs::write(dir.join("bend.kicad_pro"), "{}").unwrap();
        fs::write(&file, r#"(kicad_pcb (version 20260206) (generator "pcbnew")
 (general (thickness 1.6))
 (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)
 (17 "Dwgs.User" user "User.Drawings") (25 "Edge.Cuts" user))
 (setup (pad_to_mask_clearance 0))
 (gr_rect (start 10 10)(end 110 40)(stroke(width 0.05)(type default))(fill no)(layer "Edge.Cuts")(uuid "50000000-0000-4000-8000-000000000001"))
 (gr_rect (start 40 10)(end 80 40)(stroke(width 0.05)(type default))(fill no)(layer "Dwgs.User")(uuid "50000000-0000-4000-8000-000000000002"))
 (gr_line (start 60 10)(end 60 40)(stroke(width 0.05)(type default))(layer "Dwgs.User")(uuid "50000000-0000-4000-8000-000000000003"))

 (via (at 39 20) (size 0.6) (drill 0.2) (layers "F.Cu" "B.Cu") (net 0) (uuid "50000000-0000-4000-8000-000000000004"))
 (via (at 38 30) (size 0.6) (drill 0.2) (layers "F.Cu" "B.Cu") (net 0) (uuid "50000000-0000-4000-8000-000000000005")))"#).unwrap();
        let definition = json!({
            "version": 1,
            "regions": [{
                "name": "Ribbon", "kind": "flex", "outline": "50000000-0000-4000-8000-000000000002",
                "top": "In1.Cu", "bottom": "In2.Cu", "top_cover": [], "bottom_cover": []
            }],
            "bends": [{
                "name": "Fold", "line": "50000000-0000-4000-8000-000000000003",
                "angle": 90, "radius": 6000000, "usage": "static"
            }]
        });
        let mut engine = Engine::open(&file).unwrap();
        assert!(replace(&mut engine, &definition));
        engine.save().unwrap();
        let previous = fs::read_to_string(&file).unwrap();
        let moved = previous.replace("(start 60 10)", "(start 61 10)").replace("(end 60 40)", "(end 61 40)");
        assert_ne!(previous, moved);
        fs::write(&file, moved).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        assert!(replace(&mut engine, &definition));
        let markers = engine.query("drc.markers", &json!({})).unwrap();
        let holes: Vec<_> = markers["pages"][0]["markers"].as_array().unwrap().iter()
            .filter(|marker| marker["text"].as_str().unwrap().contains("from the flex transition"))
            .map(|marker| marker["items"][0]["id"].as_str().unwrap()).collect();
        assert_eq!(holes, ["50000000-0000-4000-8000-000000000004"]);
        engine.save().unwrap();
        let edited = fs::read_to_string(&file).unwrap().replace("Fold: no vias, pads or parts", "Manual clearance");
        fs::write(&file, &edited).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        assert!(!replace(&mut engine, &json!({ "version": 1 })));
        engine.save().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), edited);
        fs::remove_dir_all(dir).unwrap();
    }
}
