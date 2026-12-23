use rune::TextEdit;

use super::super::keymap::Action;
use super::super::{State, View};
use super::{COMMANDS, Dialog, Target, hits};

fn finds(s: &mut State, label: &str, target: &Target) -> bool {
    s.ui.query = TextEdit::new(&format!(">{label}"));
    hits(s).iter().any(|h| h.target == *target)
}

#[test]
fn every_command_and_handled_action_is_reachable() {
    let mut s = State::blank();
    let rows: Vec<(String, Target)> = s.keymap.binds.iter().map(|b| (b.name.clone(), Target::Command(b.action))).collect();
    assert!(!finds(&mut s, "board.inject_marker", &Target::Engine("board.inject_marker")));
    let commands = COMMANDS
        .iter()
        .filter(|def| def.name != "board.inject_marker" && Dialog::of_command(def.name).is_none())
        .flat_map(|def| [(def.title.to_owned(), Target::Engine(def.name)), (def.name.to_owned(), Target::Engine(def.name))]);
    for dialog in crate::dialogs::pcb::DIALOGS {
        let by_properties = COMMANDS.iter().any(|def| def.name == dialog.command && def.kicad_actions.contains(&"pcbnew.InteractiveEdit.properties"));
        let by_query = kelvin_engine::core::find_query(dialog.command).is_some() && s.keymap.binds.iter().any(|b| b.id == "pcbnew.InteractiveSelection.FilterSelection");
        let by_action = COMMANDS.iter().any(|def| def.name == dialog.command && def.kicad_actions.iter().any(|id| s.keymap.binds.iter().any(|b| b.id == *id)));
        assert!(by_properties || by_query || by_action || s.keymap.binds.iter().any(|b| b.command == Some(dialog.command)), "{} has no action row", dialog.title);
    }
    let sheet = crate::test_ref::scratch("palette-sheet").join("palette-sheet.kicad_wks");
    std::fs::write(&sheet, kelvin_engine::project::drawing_sheet::DEFAULT_DRAWING_SHEET).expect("the drawing sheet is written");
    let mut editing_sheet = State::blank();
    crate::shell::drawing_sheet_editor::open(&mut editing_sheet, &sheet).expect("the drawing sheet opens");
    let _ = std::fs::remove_file(&sheet);
    let views = [(View::Board, false), (View::Schematic, false), (View::Symbol, false), (View::Gerber, false), (View::Board3d, false), (View::Board, true)];
    for (label, target) in rows.into_iter().chain(commands) {
        s.ui.ai = target != Target::Command(Action::TurnAiOn);
        let label = crate::shell::chrome::ellipsis(&label);
        let reached = views.into_iter().any(|(view, manager)| {
            s.ui.view = view;
            s.manager.shown = manager;
            finds(&mut s, &label, &target)
        });
        assert!(reached || finds(&mut editing_sheet, &label, &target), "{label} is not reachable from the palette");
    }
}

#[test]
#[ignore = "release: a wall-clock bound for an idle machine: run it alone"]
fn every_typed_letter_on_the_largest_bench_board_finds_its_rows_well_inside_a_frame() {
    let source = crate::test_ref::reference("kicad/demos/jetson-agx-thor-baseboard");
    let dir = crate::test_ref::scratch("palette-speed");
    for entry in std::fs::read_dir(source).unwrap().flatten().filter(|entry| entry.path().is_file() && !entry.file_name().to_string_lossy().starts_with('~')) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let mut s = State::blank();
    s.install(crate::shell::open::open(&dir.join("jetson-agx-thor-baseboard.kicad_pro"), s.look(), None).unwrap());
    s.set_view(View::Board);
    s.ui.palette_open = true;
    let mut slow = Vec::new();
    for query in ["a", "r", "g", "as", "rule area", "repeat layout", "@u", "#g"] {
        s.ui.query = TextEdit::new(query);
        assert!(!hits(&s).is_empty(), "{query:?} finds nothing");
        let fastest = (0..5).map(|_| {
            let started = std::time::Instant::now();
            std::hint::black_box(hits(&s));
            started.elapsed().as_secs_f64() * 1000.0
        });
        let fastest = fastest.fold(f64::MAX, f64::min);
        if fastest > 4.0 {
            slow.push(format!("{query:?} {fastest:.1} ms"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(slow.is_empty(), "queries that take most of a frame: {slow:?}");
}
