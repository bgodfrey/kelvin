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


fn tokens(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry.kind {
            Kind::Action(name) => format!("{name}@{}", entry.order),
            Kind::Separator => format!("-@{}", entry.order),
            Kind::Submenu(title, _) | Kind::Listed(title, _) => format!("menu:{title}@{}", entry.order),
            Kind::CancelTool => format!("common.Interactive.cancel@{}", entry.order),
            Kind::Zoom => format!("menu:Zoom@{}", entry.order),
            Kind::Grid => format!("menu:Grid@{}", entry.order),
            Kind::CornerModes => format!("menu:Track Corner Mode@{}", entry.order),
            Kind::SizeCard => format!("menu:Track and Via Sizes@{}", entry.order),
            Kind::DiffPairCard => format!("menu:Differential Pair Dimensions@{}", entry.order),
            Kind::ViaSizeCard => format!("menu:Select Via Size@{}", entry.order),
        })
        .collect()
}


fn find_menu(entries: &[Entry], title: &str) -> Option<Vec<Entry>> {
    entries.iter().find_map(|entry| match entry.kind {
        Kind::Submenu(name, builder) if name == title => Some(builder()),
        Kind::Submenu(_, builder) => find_menu(&builder(), title),
        _ => None,
    })
}

fn class_tokens(file: &str, class: &str, titles: &[(&str, &str)]) -> Vec<String> {
    crate::shell::kicad_menu_source::class_menu(file, class)
        .into_iter()
        .map(|id| match id.strip_prefix("menu:") {
            Some(name) => format!("menu:{}@-1", titles.iter().find(|(class, _)| *class == name).unwrap().1),
            None if id.is_empty() => "-@-1".to_owned(),
            None => format!("{id}@-1"),
        })
        .collect()
}


#[test]
fn entries_keep_kicads_order() {
    let mut entries = Vec::new();
    for order in [1000, 1, -1, 1, -1, 150] {
        add(&mut entries, Kind::Separator, always, order);
    }
    let orders: Vec<i32> = entries.iter().map(|e| e.order).collect();
    assert_eq!(orders, vec![1, 1, 2, 4, 150, 1000]);
}

#[derive(Debug, PartialEq)]
enum Shape {
    Item(String),
    Separator,
    Submenu(String, Vec<Shape>),
}

fn kicad_3d_context_menu() -> Vec<Shape> {
    let source = crate::shell::kicad_source::read("3d-viewer/3d_viewer/tools/eda_3d_controller.cpp");
    let init = &source[source.find("bool EDA_3D_CONTROLLER::Init()").unwrap()..];
    let init = &init[..init.find("return true;").unwrap()];
    let argument = |line: &str| {
        let open = line.find("( ").unwrap() + 2;
        let name = line[open..].split([' ', ')']).next().unwrap();
        crate::shell::kicad_source::action_id(name.trim_end_matches(','))
    };
    let (mut rotate, mut moving, mut main): (Vec<Shape>, Vec<Shape>, Vec<Shape>) = (Vec::new(), Vec::new(), Vec::new());
    for line in init.lines().map(str::trim) {
        if line.starts_with("rotateSubmenu->Add(") {
            rotate.push(Shape::Item(argument(line)));
        } else if line.starts_with("rotateSubmenu->AppendSeparator") {
            rotate.push(Shape::Separator);
        } else if line.starts_with("moveSubmenu->Add(") {
            moving.push(Shape::Item(argument(line)));
        } else if line.starts_with("ctxMenu.AddItem(") {
            main.push(Shape::Item(argument(line)));
        } else if line.starts_with("ctxMenu.AddSeparator") {
            main.push(Shape::Separator);
        } else if line.starts_with("ctxMenu.AddMenu( rotateSubmenu") {
            main.push(Shape::Submenu("Rotate Board".to_owned(), std::mem::take(&mut rotate)));
        } else if line.starts_with("ctxMenu.AddMenu( moveSubmenu") {
            main.push(Shape::Submenu("Move Board".to_owned(), std::mem::take(&mut moving)));
        }
    }
    main
}

fn shape_of(s: &State, rows: &[Row]) -> Vec<Shape> {
    rows.iter()
        .map(|row| match row {
            Row::Item { pick: Pick::Run(Target::Command(action)), .. } => Shape::Item(s.keymap.binding(*action).id.to_owned()),
            Row::Item { label, .. } => panic!("the entry {label} has no command"),
            Row::Separator => Shape::Separator,
            Row::Submenu { title, rows } => Shape::Submenu((*title).to_owned(), shape_of(s, rows)),
            Row::Project(project) => panic!("the project {} is no menu entry", project.title),
            Row::Heading(title) => panic!("the heading {title} is no menu entry"),
        })
        .collect()
}


#[test]
fn the_zone_priority_entries_are_enabled_by_the_priorities_of_the_overlapping_zones_and_run_without_a_form() {
    let path = crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro");
    let mut s = State::blank();
    s.install(crate::shell::open::open(std::path::Path::new(path), s.look(), None).unwrap());
    s.set_view(View::Board);
    let original = s.engine.as_ref().unwrap().design().pcb().zones.iter().find(|zone| !zone.is_rule_area && zone.teardrop_type == kelvin_engine::pcb::zone::TeardropType::None).expect("pic_programmer has a copper zone").uuid;
    let zone_menu = |s: &State| -> Vec<(String, bool)> {
        let Some(Row::Submenu { rows, .. }) = rows(s).into_iter().find(|row| matches!(row, Row::Submenu { title: "Zones", .. })) else { panic!("a selected zone shows the Zones menu") };
        let Some(Row::Submenu { rows, .. }) = rows.into_iter().find(|row| matches!(row, Row::Submenu { title: "Zone Priority", .. })) else { panic!("the Zones menu has the Zone Priority menu") };
        rows.into_iter().filter_map(|row| match row { Row::Item { label, disabled, .. } => Some((label, disabled.is_none())), _ => None }).collect()
    };
    s.set_selection([original].into_iter().collect());
    assert_eq!(zone_menu(&s).iter().map(|(_, on)| *on).collect::<Vec<_>>(), [false; 4], "a zone that overlaps no zone cannot move");
    s.engine_call(kelvin_engine::core::Call { command: "zone.duplicate".into(), args: serde_json::json!({ "zone": original.to_string() }) });
    let copy = s.engine.as_ref().unwrap().design().pcb().zones.last().unwrap().uuid;
    assert_ne!(copy, original);
    let priority_of = |s: &State, id| s.engine.as_ref().unwrap().design().pcb().zones.iter().find(|zone| zone.uuid == id).unwrap().priority;
    s.engine_call(kelvin_engine::core::Call { command: "zone.set_priorities".into(), args: serde_json::json!({ "priorities": { original.to_string(): 1, copy.to_string(): 2 } }) });
    s.set_selection([original].into_iter().collect());
    assert_eq!(zone_menu(&s).iter().map(|(_, on)| *on).collect::<Vec<_>>(), [true, true, false, false], "under a higher zone: move to top and raise");
    s.set_selection([copy].into_iter().collect());
    assert_eq!(zone_menu(&s).iter().map(|(_, on)| *on).collect::<Vec<_>>(), [false, false, true, true], "over a lower zone: lower and move to bottom");
    pick(&mut s, &Pick::ZonePriority("bottom"), &mut rune::Tx::default());
    assert_eq!((priority_of(&s, original), priority_of(&s, copy)), (1, 0), "the zone moves below the other without a form");
}

#[test]
fn a_lone_option_tap_opens_nothing_on_mac() {
    let alt = |pressed: bool| rune::KeyEvent {
        key: rune::Key::Modifier { modifier: rune::Modifier::AltLeft, pressed },
        mods: rune::Mods { alt: pressed, ..rune::Mods::default() },
    };
    let mut s = State::blank();
    let mut tx = rune::Tx::default();
    assert!(!super::bar::bar_key_on(&mut s, &alt(true), &mut tx, rune::KeyPlatform::Mac));
    assert!(!super::bar::bar_key_on(&mut s, &alt(false), &mut tx, rune::KeyPlatform::Mac));
    assert!(s.palette.menu.is_none());
    let f10 = rune::KeyEvent { key: rune::Key::Function(10), mods: rune::Mods::default() };
    assert!(!super::bar::bar_key_on(&mut s, &f10, &mut tx, rune::KeyPlatform::Mac));
    assert!(s.palette.menu.is_none());
    let mut s = State::blank();
    assert!(super::bar::bar_key_on(&mut s, &alt(true), &mut tx, rune::KeyPlatform::Windows));
    assert!(super::bar::bar_key_on(&mut s, &alt(false), &mut tx, rune::KeyPlatform::Windows));
    assert!(s.palette.menu.is_some());
}

#[test]
fn place_popup_opens_below_the_anchor_when_it_fits() {
    assert_eq!(place_popup([100.0, 100.0, 200.0, 140.0], [200.0, 120.0], None, [800.0, 600.0]), [100.0, 146.0]);
}

#[test]
fn place_popup_flips_above_an_anchor_at_the_bottom_edge() {
    assert_eq!(place_popup([100.0, 520.0, 200.0, 560.0], [200.0, 120.0], None, [800.0, 600.0]), [100.0, 394.0]);
}

#[test]
fn place_popup_opens_beside_the_anchor_when_the_menu_is_taller_than_the_window() {
    assert_eq!(place_popup([100.0, 100.0, 200.0, 140.0], [200.0, 700.0], None, [800.0, 600.0]), [206.0, 12.0]);
}

#[test]
fn place_popup_moves_beside_an_avoided_rect_under_its_default_place() {
    assert_eq!(place_popup([100.0, 100.0, 140.0, 120.0], [200.0, 120.0], Some([100.0, 120.0, 300.0, 180.0]), [800.0, 600.0]), [306.0, 100.0]);
}
