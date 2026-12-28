use std::path::{Path, PathBuf};

use kelvin_ax::crew;
use kelvin_engine::fab::ready::{self, Made};
use rune::{Cursor, El, TextEdit, col, icon, row, spacer, text};
use rune_kit::glyphs;

use super::super::super::super::chrome::{Cut, Weight, button, pressable};
use super::super::super::{State, accept, act};
use super::super::finished;
use crate::theme::{radius, space, step, stroke, text as ty};

const PAGE: &str = "https://cart.jlcpcb.com/quote";
const LABEL_W: f32 = 168.0;

type Key = (String, u64, Option<(u64, u64)>);

#[derive(Default)]
pub struct Own {
    pub made: Option<(Key, Made)>,
    pub panel: Option<(u32, Made)>,
    working: Option<Key>,
    worker: rune::Latest<(bool, Result<Made, String>)>,
}

impl Own {
    pub fn busy(&self) -> bool {
        self.working.is_some()
    }
}

pub(super) fn key(s: &State) -> Option<Key> {
    let chat = s.bots.chat()?;
    let open = chat.project.is_some() && crate::shell::workspace::opened_file(s) == chat.project;
    let edit = s.engine.as_ref().filter(|_| open).map(|engine| (s.engine_nonce, engine.revision()));
    Some((chat.id.clone(), chat.crew.lead()?.result, edit))
}

pub(super) fn board(s: &State) -> Result<PathBuf, String> {
    let chat = s.bots.chat().ok_or_else(String::new)?;
    let lead = chat.crew.lead().ok_or_else(String::new)?;
    let project = chat.project.as_ref().ok_or("Save the project first.")?;
    if crew::builds(lead.seat.access) && s.bots.store.delivered.get(&chat.id) != Some(&accept::result_id(lead.result)) {
        return Err("Put the changes in your project first.".to_owned());
    }
    if crate::shell::workspace::opened_file(s).as_ref() == Some(project) && crate::shell::hud::unsaved(s) {
        return Err("Save your project first.".to_owned());
    }
    Ok(project.with_extension("kicad_pcb"))
}

fn begin(s: &mut State, panel: Option<(u32, u32)>) {
    let board = match board(s) {
        Ok(board) => board,
        Err(why) => {
            s.bots.problem = Some(why);
            return;
        }
    };
    let Some(key) = key(s) else { return };
    let waker = s.waker.clone();
    let own = &mut s.bots.thread.order.files;
    if own.busy() { return; }
    own.working = Some(key);
    if let Some(waker) = waker { own.worker.set_waker(waker); }
    let out = board.with_file_name("order");
    own.worker.request((board, out), move |(board, out)| match panel {
        Some(grid) => (true, ready::panelled(&board, &out.join("panel"), grid)),
        None => (false, ready::files(&board, &out)),
    });
}

pub(super) fn make(s: &mut State) {
    begin(s, None);
}

pub(super) fn poll(s: &mut State) -> bool {
    let own = &mut s.bots.thread.order.files;
    let Some((panel, result)) = own.worker.take() else { return false };
    let Some(key) = own.working.take() else { return true };
    match result {
        Ok(made) if panel => own.panel = own.made.as_ref().filter(|(at, _)| *at == key).and_then(|(_, one)| Some((one.grid.map(|(columns, rows)| columns * rows)?, made))),
        Ok(made) => (own.made, own.panel) = (Some((key, made)), None),
        Err(problem) => s.bots.problem = Some(problem),
    }
    true
}

pub(super) fn shown(s: &State) -> Option<&Made> {
    let (at, made) = s.bots.thread.order.files.made.as_ref()?;
    (Some(at) == key(s).as_ref()).then_some(made)
}

fn open(s: &mut State, path: &Path) {
    if !cfg!(test) && !rune::is_headless() && !crate::project_manager::files::open_in_system(path.as_os_str()) {
        s.bots.problem = Some(format!("Kelvin could not open {}.", path.display()));
    }
}

fn file(s: &State, key: String, label: &str, path: &Path) -> El {
    let c = &s.theme.c;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let path = path.to_owned();
    pressable(row().key(key).h(space::CONTROL).gap(step::S3).px(step::S2).mx(-step::S2).items_center().min_w(0.0).radius(radius::CONTROL), c)
        .cursor(Cursor::Pointer).focusable(true).focus_ring(stroke::RING, -stroke::RING, c.focus_ring).role("button").label(format!("Open {label}"))
        .child(icon(&glyphs::FILE, 16.0).color(c.ink_muted).a11y_hidden())
        .child(text(label).font(ty::BODY).color(c.ink).max_lines(1))
        .child(spacer())
        .child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink_muted).max_lines(1).min_w(0.0).shrink())
        .on_press(move |s: &mut State| open(s, &path))
}

fn problems(s: &State, made: &Made) -> El {
    let c = &s.theme.c;
    finished::section(s, "Not ready to order").gap(step::S2).pb(step::S4).children(made.problems.iter().map(|(title, detail)| col().min_w(0.0).gap(step::HALF)
        .child(text(title).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere())
        .child(text(detail).font(ty::BODY).color(c.error).wrap_anywhere().selectable(true))))
}

pub(super) fn view(s: &State, made: &Made, boards: u32) -> Vec<El> {
    let c = &s.theme.c;
    if !made.problems.is_empty() { return vec![problems(s, made)]; }
    let own = &s.bots.thread.order.files;
    let panel = own.panel.as_ref();
    let grid = made.grid.filter(|_| panel.is_none()).map(|grid| {
        let words = if own.busy() { "Making the panel…".to_owned() } else { format!("Assembly is easier on a panel. {} of these fit on one.", grid.0 * grid.1) };
        row().gap(step::S3).pt(step::S1).items_center().min_w(0.0)
            .child(text(words).font(ty::BODY).color(c.ink).wrap().grow(1.0).min_w(0.0).role("status"))
            .children((!own.busy()).then(|| button(&s.theme.kit, "bots-order-panel", "Make a panel", Weight::Secondary).on_press(move |s: &mut State| begin(s, Some(grid)))))
    });
    let bad = panel.filter(|(_, panel)| !panel.problems.is_empty()).map(|(_, panel)| problems(s, panel));
    let good = panel.filter(|(_, panel)| panel.problems.is_empty());
    let files = made.files.iter().enumerate().map(|(index, (label, path))| file(s, format!("bots-order-file-{index}"), label, path))
        .chain(good.into_iter().flat_map(|(count, panel)| panel.files.iter().enumerate().map(move |(index, (label, path))| file(s, format!("bots-order-panel-file-{index}"), &format!("{label}, panel of {count}"), path))));
    let mut asked = vec![("Quantity".to_owned(), good.map_or_else(|| boards.to_string(), |(count, _)| format!("{boards}, as {} panels", boards.div_ceil(*count))))];
    asked.extend(good.map_or(&made.sheet, |(_, panel)| &panel.sheet).iter().filter(|(label, _)| label != "Panel").cloned());
    let sheet = finished::section(s, "Enter this at JLCPCB").gap(step::S1H).pb(step::S4).children(asked.into_iter().map(|(label, value)| row().gap(step::S3).min_w(0.0)
        .child(text(label).font(ty::BODY).color(c.ink_muted).w(LABEL_W).max_lines(1))
        .child(text(value).font(ty::BODY).color(c.ink).wrap_anywhere().selectable(true).grow(1.0).min_w(0.0))));
    [Some(finished::section(s, "Order files").pb(step::S3).children(files).children(grid)), bad, Some(sheet)].into_iter().flatten().collect()
}

pub(super) fn foot(s: &State, made: &Made) -> El {
    let folder = made.folder.clone();
    let bar = finished::foot(row().gap(space::BUTTON_GAP).items_center().flex_wrap().min_w(0.0)).child(spacer())
        .child(button(&s.theme.kit, "bots-order-folder", "Open the folder", Weight::Secondary).h(space::PRIMARY_H).on_press(move |s: &mut State| open(s, &folder)));
    if made.problems.is_empty() {
        return bar.child(button(&s.theme.kit, "bots-order-page", "Open JLCPCB", Weight::Primary).h(space::PRIMARY_H)
            .on_press_tx(|s: &mut State, tx| if let Err(error) = tx.open_url(PAGE) { s.bots.problem = Some(error.to_string()); }));
    }
    let words = std::iter::once("The order files are not ready. Fix this, then check it again:".to_owned()).chain(made.problems.iter().map(|(title, detail)| format!("- {title}: {detail}"))).collect::<Vec<_>>().join("\n");
    bar.child(button(&s.theme.kit, "bots-order-mend", "Fix it", Weight::Primary).h(space::PRIMARY_H).on_press(move |s: &mut State| {
        s.bots.edit = TextEdit::new(&words);
        act::send(s);
    }))
}
