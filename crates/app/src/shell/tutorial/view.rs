use rune::{El, col, row, text};

use super::super::chrome::{self, Cut, Weight};
use super::super::frame::Frame;
use super::super::keymap::Action;
use super::super::whats_new::canvas_ground;
use super::super::{State, View};
use super::{Open, ROW, Step};
use crate::theme::{step, text as ty};

const STEPS: usize = 9;

fn keys(s: &State, action: Action) -> String {
    let caps = s.keymap.caps(action);
    if caps.is_empty() { String::new() } else { format!(" ({})", caps.join(" ")) }
}

fn copy(s: &State, open: &Open) -> (usize, &'static str, String) {
    match open.step {
        Step::Parts => (1, "Place the parts", format!("Still needed: {}. Choose Place symbol{}, search Tutorial: and click the sheet to place each one.", open.facts.missing.join(", "), keys(s, Action::PlaceSymbol))),
        Step::Wire => (2, "Wire the loop", format!("Draw three wires{}: connector to resistor, resistor to LED pin A, LED pin K back to the connector.", keys(s, Action::DrawWires))),
        Step::Footprints => (3, "Assign footprints", format!("Select each part, search Tutorial: and choose Assign, then Save to Schematic. {} of 3 assigned.", open.facts.assigned)),
        Step::Update => (4, "Send the circuit to the board", format!("Update PCB from schematic{}, choose Update PCB, then close the dialog. Click the board to drop the parts.", keys(s, Action::UpdatePcbFromSchematic))),
        Step::Arrange => (5, "Arrange the parts", format!("Move each part inside the board outline. Click it, press Move{}, then click where it goes.", keys(s, Action::Move))),
        Step::Route => (6, "Route the tracks", format!("Route{} from pad to pad until no ratsnest lines remain.", keys(s, Action::RouteSingleTrack))),
        Step::Check => (7, "Check the board", "Run the design rules check. Fix any error it lists, then run it again.".to_owned()),
        Step::Look => (8, "See it in 3D", "Open the 3D view to look over the board you made.".to_owned()),
        Step::Export => (9, "Export for manufacturing", match open.exported {
            [false, false] => "Plot the Gerber files into the project folder, then write the drill files there.".to_owned(),
            [true, _] => "Gerbers are written. Now write the drill files into the same project folder.".to_owned(),
            [false, true] => "Drill files are written. Now write the Gerbers into the project folder.".to_owned(),
        }),
        Step::Done => (STEPS, "Your first board is ready", "Send the Gerber and drill files in the project folder to a board maker.".to_owned()),
    }
}

fn run_in(view: View, action: Action) -> impl Fn(&mut State, &mut rune::Tx) {
    move |s, tx| {
        tx.instant();
        if s.ui.view != view {
            s.set_view(view);
        }
        s.run(action);
    }
}

fn saved_then(action: Action) -> impl Fn(&mut State, &mut rune::Tx) {
    let run = run_in(View::Board, action);
    move |s, tx| {
        s.save_tutorial();
        run(s, tx);
    }
}

fn button(s: &State, key: &str, label: &str, weight: Weight) -> El {
    chrome::button(&s.theme.kit, key, label, weight).h(28.0)
}

fn primary(s: &State, label: &str, view: View, action: Action) -> El {
    button(s, "tutorial-do", label, Weight::Primary).on_press_tx(run_in(view, action))
}

fn actions(s: &State, open: &Open) -> Vec<El> {
    match open.step {
        Step::Parts => vec![primary(s, "Place symbol", View::Schematic, Action::PlaceSymbol)],
        Step::Wire => vec![primary(s, "Draw wires", View::Schematic, Action::DrawWires)],
        Step::Footprints => vec![primary(s, "Assign footprints", View::Schematic, Action::AssignFootprints)],
        Step::Update => vec![primary(s, "Update PCB", View::Schematic, Action::UpdatePcbFromSchematic)],
        Step::Arrange => vec![primary(s, "Show board", View::Board, Action::ZoomFit)],
        Step::Route => vec![primary(s, "Route track", View::Board, Action::RouteSingleTrack)],
        Step::Check => vec![primary(s, "Run DRC", View::Board, Action::RunDrc)],
        Step::Look => vec![primary(s, "Open 3D view", View::Board, Action::View3d)],
        Step::Export => {
            let next = if open.exported[0] { ("Export drill files", Action::GenerateDrill) } else { ("Export Gerbers", Action::GenerateGerbers) };
            vec![button(s, "tutorial-do", next.0, Weight::Primary).on_press_tx(saved_then(next.1))]
        }
        Step::Done => {
            let folder = open.project.parent().map(std::path::Path::to_path_buf);
            vec![button(s, "tutorial-do", "Show files", Weight::Primary).on_press(move |_: &mut State| {
                if let Some(folder) = &folder {
                    crate::project_manager::files::launch(folder);
                }
            })]
        }
    }
}

pub(in crate::shell) fn line(s: &State, frame: &Frame) -> Option<El> {
    let open = s.tutorial_showing()?;
    let c = &s.theme.c;
    let (number, title, sentence) = copy(s, open);
    let heading = if open.step == Step::Done { format!("Done \u{b7} {title}") } else { format!("Step {number} of {STEPS} \u{b7} {title}") };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(step::S1)
        .child(chrome::cut(text(heading.clone()).font(ty::BODY_STRONG).color(c.ink), heading, Cut::Tail))
        .child(text(sentence.clone()).font(ty::LABEL).color(c.ink_muted).wrap().max_lines(2).help_when_truncated(sentence));
    let pause = if open.step == Step::Done { "Close guide" } else { "Pause" };
    let pause = button(s, "tutorial-pause", pause, Weight::Secondary).on_press_tx(|s: &mut State, tx| {
        tx.instant();
        s.pause_tutorial();
    });
    let strip = row().key("tutorial-row").role("status").h(ROW).px(step::S3).gap(12.0).items_center().fill(canvas_ground(s)).child(words).children(actions(s, open)).child(pause);
    Some(strip.pin(Some(frame.sidebar), Some(frame.below_tabs()), Some(frame.inspector), None))
}
