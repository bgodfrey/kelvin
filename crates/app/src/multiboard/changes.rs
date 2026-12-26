// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/dialog_mb_connection_manager.cpp
// (DIALOG_MB_ECO_PREVIEW): the changes between the system and its child boards, to choose from before they are made.

use std::path::Path;

use kelvin_engine::multiboard::eco::EcoAction;
use kelvin_engine::multiboard::schematic::Schematic;
use kelvin_engine::same_file::same_file_on_disk;
use rune::{El, col, row, text};
use rune_kit::Checkbox;

use crate::shell::State;
use crate::shell::chrome::{Cut, scrolled};
use crate::shell::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, space, text as ty};

const HEIGHT: [f32; 2] = [220.0, 460.0];
const AROUND_ROWS: f32 = 140.0;

pub(super) struct Preview {
    pub push: bool,
    rows: Vec<Row>,
}

struct Row {
    action: EcoAction,
    picked: bool,
    possible: bool,
}

impl Preview {
    pub fn new(push: bool, actions: Vec<EcoAction>, model: &Schematic, open_board: Option<&Path>) -> Preview {
        let reachable = |action: &EcoAction| !push || model.module(&action.module_id).zip(open_board).is_some_and(|(module, board)| same_file_on_disk(board, &model.resolve_path(&module.pcb_path)));
        let row = |action: EcoAction| {
            let possible = reachable(&action);
            Row { action, picked: possible, possible }
        };
        Preview { push, rows: actions.into_iter().map(row).collect() }
    }

    pub fn chosen(&self) -> Vec<EcoAction> {
        self.rows.iter().filter(|row| row.picked).map(|row| row.action.clone()).collect()
    }

    fn pick_all(&mut self, on: bool) {
        self.rows.iter_mut().filter(|row| row.possible).for_each(|row| row.picked = on);
    }
}

fn preview(s: &mut State) -> Option<&mut Preview> {
    s.system().preview.as_mut()
}

fn close(s: &mut State) {
    s.system().preview = None;
}

fn change_row(s: &State, at: usize, change: &Row, c: &Colors) -> El {
    let action = &change.action;
    let tick = Checkbox::new(change.picked).label(action.description.clone()).hide_label().disabled(!change.possible).on_toggle(move |s: &mut State| {
        if let Some(row) = preview(s).and_then(|preview| preview.rows.get_mut(at)) {
            row.picked = !row.picked;
        }
    }).build(&s.theme.kit).key(format!("mb-change-{at}"));
    let ink = if change.possible { c.ink } else { c.ink_muted };
    row().h(space::ROW_H)
        .px(space::DIALOG_PAD)
        .gap(space::EDGE)
        .items_center()
        .child(tick)
        .child(Cut::Middle.text(action.module_id.clone()).font(ty::LABEL).color(c.ink_muted).w(148.0))
        .child(Cut::Middle.text(if action.entry.is_empty() { "Board file".to_owned() } else { action.target() }).font(ty::FIGURE).color(ink).w(88.0))
        .child(text(action.category()).font(ty::LABEL).color(ink).w(180.0))
        .child(Cut::Middle.text(format!("{} \u{2192} {}", action.old_value, action.new_value)).font(ty::FIGURE).color(ink).min_w(0.0).grow(1.0).help(action.description.clone()))
}

pub(super) fn view(s: &State, shown: &Preview, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let away = shown.rows.iter().filter(|row| !row.possible).count();
    let about = if away > 0 {
        Some("The changes of a board that is not open here are grey. Open that board, then update it from there.")
    } else {
        None
    };
    let content = col().h_full().min_h(0.0)
        .children(about.map(|about| text(about).font(ty::LABEL).color(c.ink_muted).px(space::DIALOG_PAD).py(space::ROW_PAD).wrap()))
        .child(scrolled(col().key("mb-changes").grow(1.0).min_h(0.0).py(space::STRIP_PAD)).children(shown.rows.iter().enumerate().map(|(at, change)| change_row(s, at, change, c))));
    let spec = Spec {
        key: "mb-change-list",
        scrim: "mb-change-scrim",
        content: "mb-change-content",
        width: Width::Wide { ideal: 760.0, max: 1100.0 },
        height_hint: Some((shown.rows.len() as f32 * space::ROW_H + AROUND_ROWS).clamp(HEIGHT[0], HEIGHT[1])),
        ..crate::dialogs::sheet_spec(if shown.push { "Update the child boards" } else { "Import changes from the child boards" }, close)
    };
    let count = shown.rows.iter().filter(|row| row.picked).count();
    let changes = if count == 1 { "change" } else { "changes" };
    let label = if shown.push { format!("Change {count} {}", if count == 1 { "pad" } else { "pads" }) } else { format!("Import {count} {changes}") };
    let primary = if count > 0 {
        Primary::Ready { key: "mb-apply-changes".to_owned(), label, press: State::system_apply_preview }
    } else {
        Primary::Blocked { key: "mb-apply-changes".to_owned(), label, reason: "Select at least one change.".to_owned() }
    };
    let pick = |on: bool| move |s: &mut State, _: &mut rune::Tx| {
        if let Some(preview) = preview(s) {
            preview.pick_all(on);
        }
    };
    let extra = vec![Action::new("mb-all", "Select all", pick(true)), Action::new("mb-none", "Select none", pick(false))];
    dialog(s, window, spec, Body::Fill(content), Footer::Actions { summary: None, error: false, extra, cancel: Some(("Cancel", close)), primary })
}
