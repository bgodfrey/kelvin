use super::*;

fn split_before(mut entries: Vec<Entry>, name: &str) -> (Vec<Entry>, Vec<Entry>) {
    let at = entries.iter().position(|entry| matches!(entry.kind, Kind::Action(action) if action == name)).unwrap_or(entries.len());
    let tail = entries.split_off(at);
    (entries, tail)
}

fn board_groups() -> Vec<(&'static str, Vec<Entry>)> {
    let (moving, rest) = split_before(edit::tool_entries(), "pcbnew.InteractiveEdit.rotateCcw");
    let (editing, clipboard) = split_before(rest, "pcbnew.EditorControl.EditFpInFpEditor");
    [
        ("Items and Groups", board_tools::selection_tool_entries()),
        ("Move and Route", moving),
        ("Edit Items", editing),
        ("Footprints and Clipboard", clipboard),
        ("Pads", board_tools::pad_tool_entries()),
        ("Corners and Points", board_tools::point_editor_entries()),
        ("Board", board_tools::board_editor_control_entries()),
        ("Inspect", board_tools::inspection_entries()),
        ("Arrange Items", board_tools::align_entries()),
        ("Convert", board_tools::convert_entries()),
        ("Generators", board_tools::generator_entries()),
    ]
    .into_iter()
    .map(|(title, entries)| (title, ordered(entries)))
    .collect()
}

fn schematic_groups() -> Vec<(&'static str, Vec<Entry>)> {
    [
        ("Items and Groups", sch_tools::selection_tool_entries()),
        ("Bus Unfold", sch_tools::bus_unfold_entries()),
        ("Move", sch_tools::move_entries()),
        ("Arrange", sch_tools::align_entries()),
        ("Modify Items", sch_tools::edit_entries()),
        ("Tables", sch_tools::table_entries()),
        ("Inspect", sch_tools::inspection_entries()),
        ("Corners and Points", sch_tools::point_editor_entries()),
    ]
    .into_iter()
    .map(|(title, entries)| (title, ordered(entries)))
    .collect()
}

fn ordered(entries: Vec<Entry>) -> Vec<Entry> {
    let mut e = Vec::new();
    for entry in entries {
        add_entry(&mut e, entry);
    }
    e
}

fn without(rows: Vec<Row>, elsewhere: &[Pick]) -> Vec<Row> {
    let mut kept: Vec<Row> = Vec::new();
    for row in rows {
        match row {
            Row::Item { ref pick, .. } if elsewhere.contains(pick) => {}
            Row::Submenu { title, rows } => {
                let rows = without(rows, elsewhere);
                if !rows.is_empty() {
                    kept.push(Row::Submenu { title, rows });
                }
            }
            Row::Separator => {
                if !matches!(kept.last(), None | Some(Row::Separator)) {
                    kept.push(Row::Separator);
                }
            }
            item => kept.push(item),
        }
    }
    if kept.last() == Some(&Row::Separator) {
        kept.pop();
    }
    kept
}

pub fn selection_rows(s: &State, elsewhere: &[Pick]) -> Vec<Row> {
    let (groups, tools): (Vec<(&'static str, Vec<Entry>)>, Vec<(&'static str, Vec<Entry>)>) = match s.ui.view {
        View::Board => (board_groups(), vec![("While Routing", router_menu()), ("While Drawing", draw_menu())]),
        View::Schematic => (
            schematic_groups(),
            vec![("While Drawing Wires", wire_tool_menu()), ("While Drawing Shapes", drawing_tool_menu()), ("While Placing", other_tool_menu())],
        ),
        View::Symbol => (vec![("Symbol", symbol_menu())], vec![("While a Tool Runs", symbol_tool_menu())]),
        View::Footprint => {
            let (moving, rest) = split_before(footprint::menu(), "pcbnew.InteractiveEdit.rotateCcw");
            let (editing, clipboard) = split_before(rest, "common.Interactive.cut");
            (vec![("Move and Rotate", moving), ("Edit Items", editing), ("Clipboard and Pads", clipboard)], vec![("While a Tool Runs", draw_menu())])
        }
        _ => return Vec::new(),
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut listed: Vec<&str> = Vec::new();
    for (title, entries) in &groups {
        listed.extend(all_names(entries));
        let own = without(evaluate_with(s, entries, true), elsewhere);
        if !own.is_empty() {
            rows.push(Row::Submenu { title: *title, rows: own });
        }
    }
    let running = tools::any_active(s);
    let mut while_running: Vec<Row> = Vec::new();
    for (title, entries) in &tools {
        let mut extra = Vec::new();
        for name in all_names(entries) {
            if listed.contains(&name) {
                continue;
            }
            listed.push(name);
            if let Some(mut item) = action_item(s, name, None).or_else(|| command_item(s, name, None)) {
                if let Row::Item { disabled, .. } = &mut item
                    && !running
                {
                    *disabled = Some(NOT_NOW);
                }
                extra.push(item);
            }
        }
        let extra = without(extra, elsewhere);
        if !extra.is_empty() {
            while_running.push(Row::Submenu { title: *title, rows: extra });
        }
    }
    if !while_running.is_empty() {
        rows.push(Row::Separator);
        rows.extend(while_running);
    }
    rows
}
