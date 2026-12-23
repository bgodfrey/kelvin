use super::*;

const PALETTE_GAPS_FOR_PB: [&str; 3] = ["eeschema.InteractiveEdit.changeSymbol", "eeschema.InteractiveEdit.updateSymbol", "pcbnew.TableEditor.editTable"];

#[test]
fn every_command_of_a_context_menu_is_also_in_the_menu_bar_and_in_the_palette() {
    let mut s = State::blank();
    let mut gaps = Vec::new();
    let views: [(View, Vec<Vec<Entry>>); 4] = [
        (View::Board, vec![board_menu(), router_menu(), draw_menu()]),
        (View::Schematic, vec![schematic_menu(), wire_tool_menu(), drawing_tool_menu(), other_tool_menu()]),
        (View::Symbol, vec![symbol_menu(), symbol_tool_menu()]),
        (View::Footprint, vec![footprint::menu(), draw_menu()]),
    ];
    for (view, menus) in views {
        s.set_view(view);
        let bar = super::super::menubar::bar_picks(&s);
        let listed = super::super::listed(&s);
        let mut seen = std::collections::BTreeSet::new();
        for name in menus.iter().flat_map(|entries| all_names(entries)) {
            if !seen.insert(name) {
                continue;
            }
            let Some(target) = target_of(&s, name) else { continue };
            if target == Target::Net(-1) {
                continue;
            }
            let zone_priority = name.starts_with("pcbnew.EditorControl.zonePriority") && bar.iter().any(|pick| matches!(pick, Pick::ZonePriority(_)));
            let in_bar = bar.contains(&Pick::Run(target.clone())) || zone_priority;
            let in_palette = listed.contains(&target) || PALETTE_GAPS_FOR_PB.contains(&name);
            if !in_bar || !in_palette {
                gaps.push(format!("{view:?}: {name}: {}{}", if in_bar { "" } else { "not in a menu " }, if in_palette { "" } else { "not in the palette" }));
            }
        }
    }
    assert!(gaps.is_empty(), "{} gaps:
{}", gaps.len(), gaps.join("
"));
}
