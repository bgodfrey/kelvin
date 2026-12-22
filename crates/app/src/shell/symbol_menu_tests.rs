use kelvin_engine::action::find_action;

use super::palette::menu::{Row, rows};
use super::State;
use crate::shell::symbol_editor::tests::editor;

const ABSENT: &[(&str, &str)] = &[];

const GRID: &str = "Grid";
const ZOOM: &str = "Zoom";
const RULE: &str = "-";

fn shown(state: &State) -> Vec<String> {
    rows(state)
        .iter()
        .map(|row| match row {
            Row::Item { label, .. } => label.clone(),
            Row::Separator => RULE.to_owned(),
            Row::Submenu { title, .. } => (*title).to_owned(),
            Row::Project(project) => project.title.clone(),
            Row::Heading(title) => (*title).to_owned(),
        })
        .collect()
}

fn label_of(entry: &str) -> String {
    match entry {
        GRID | ZOOM | RULE => entry.to_owned(),
        id => find_action(id).unwrap_or_else(|| panic!("{id} is an action of KiCad")).get_menu_label().to_owned(),
    }
}

fn without_absent(expected: &[&str], absent: &[(&str, &str)]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for entry in expected.iter().filter(|e| !absent.iter().any(|(name, _)| name == *e)) {
        let label = label_of(entry);
        if label == RULE && kept.last().is_none_or(|last| last == RULE) {
            continue;
        }
        kept.push(label);
    }
    while kept.last().is_some_and(|last| last == RULE) {
        kept.pop();
    }
    kept
}

fn select_where(state: &mut State, wanted: &[&str]) {
    let ids = wanted.iter().map(|prefix| state.symbol_editor.parts.iter().find(|p| p.label.starts_with(prefix)).map(|p| p.id).unwrap_or_else(|| panic!("the symbol has a part {prefix}"))).collect();
    state.set_selection(ids);
}

fn check(state: &State, expected: &[&str]) {
    let want = without_absent(expected, ABSENT);
    assert_eq!(shown(state), want);
}


#[test]
fn a_symbol_polyline_offers_create_corner_and_remove_corner_only_with_the_pointer_on_a_corner_and_the_actions_edit_its_points() {
    use kelvin_engine::geom::V2;
    use serde_json::json;
    let mut s = editor();
    s.open_library_symbol("Device:R".into(), true);
    assert!(s.symbol_call("lib_shape.add", json!({ "kind": "polyline", "points": [[-5_000_000, -5_000_000], [-5_000_000, 5_000_000], [5_000_000, 5_000_000]] })));
    s.set_selection(Default::default());
    select_where(&mut s, &["Polyline"]);
    s.canvases[crate::shell::SYMBOL].jump_to(([0.0, 0.0], 1.0e-4));
    let corner = |label: &str| label_of(&format!("eeschema.PointEditor.{label}"));
    s.ui.pointer = Some(super::tools::screen(&s, V2::new(-50_000, 0)));
    assert!(shown(&s).contains(&corner("addCorner")) && !shown(&s).contains(&corner("removeCorner")), "{:?}", shown(&s));
    s.ui.pointer = Some(super::tools::screen(&s, V2::new(50_000, 50_000)));
    assert!(shown(&s).contains(&corner("removeCorner")), "{:?}", shown(&s));
    s.run_kicad_action("eeschema.PointEditor.removeCorner");
    assert!(s.symbol_editor.parts.iter().any(|part| part.label == "Polyline, 2 points"), "{:?}", s.symbol_editor.parts.iter().map(|part| &part.label).collect::<Vec<_>>());
    select_where(&mut s, &["Polyline"]);
    s.ui.pointer = Some(super::tools::screen(&s, V2::new(0, 0)));
    s.run_kicad_action("eeschema.PointEditor.addCorner");
    assert!(s.symbol_editor.parts.iter().any(|part| part.label == "Polyline, 3 points"), "{:?}", s.symbol_editor.parts.iter().map(|part| &part.label).collect::<Vec<_>>());
}
