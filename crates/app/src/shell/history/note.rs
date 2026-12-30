use std::collections::HashSet;

use kelvin_engine::core::{DocId, Stamp};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use rune::{El, LiveRegion, row, text};
use rune_kit::glyphs;

use crate::shell::chrome::{self, Weight};
use crate::shell::model::PropValue;
use crate::shell::{self, State, View, props};
use crate::theme::{radius, space, stroke, text as ty};

struct Seen {
    name: Option<String>,
    rows: Vec<(String, String)>,
}

pub struct Before {
    redo: bool,
    doc: DocId,
    id: Kiid,
    was: Option<Seen>,
    count: usize,
    parts: usize,
    connections: bool,
    targets: HashSet<Kiid>,
    continuing: bool,
}

struct Place {
    view: View,
    sheet: Option<usize>,
    selected: HashSet<Kiid>,
    camera: shell::view_events::Bookmark,
}

pub struct Note {
    stamp: Option<Stamp>,
    title: String,
    show: String,
    targets: HashSet<Kiid>,
    board: bool,
    several: bool,
    back: Option<Place>,
    expires: Option<f64>,
}

impl State {
    fn see(&self, doc: DocId, id: Kiid) -> Option<Seen> {
        let design = self.engine.as_ref()?.design();
        let ids = [id].into_iter().collect();
        let groups = match doc {
            DocId::Board => {
                let board = &design.board.as_ref()?.1;
                let picked = props::board_items(board, &ids);
                if picked.is_empty() { return None; }
                props::groups(&picked, 1, Some(board), Some(self.display_origin_transforms()))
            }
            DocId::Screen(screen) => {
                let (schematic, sheets) = (design.schematic.as_ref()?, self.sheets.as_ref()?);
                let sheet = sheets.holding(schematic, &ids)?;
                let picked = props::screen_items(&schematic.screens.get(screen)?.screen, &[id], &schematic.hierarchy[sheet].path);
                if picked.is_empty() { return None; }
                props::groups(&picked, 1, None, None)
            }
            _ => return None,
        };
        let rows: Vec<(String, String)> = groups.iter().flat_map(|group| &group.props).filter_map(|p| Some((p.name.clone(), self.said_value(&p.value)?))).collect();
        let name = rows.iter().find(|(name, _)| name == "Reference").map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
        Some(Seen { name, rows })
    }

    fn said_value(&self, value: &PropValue) -> Option<String> {
        match value {
            PropValue::Text(text) => Some(text.clone()),
            PropValue::Distance { iu, schematic, area: false } => Some(shell::model::length_text(if *schematic { i64::from(*iu) * 100 } else { i64::from(*iu) }, self.doc.cursor.units)),
            PropValue::Flag(on) => Some(if *on { "Yes" } else { "No" }.to_owned()),
            PropValue::Layer { name, .. } => Some(name.clone()),
            PropValue::Color { css, .. } => Some(css.clone()),
            _ => None,
        }
    }

    pub(in crate::shell) fn history_before(&self, redo: bool) -> Option<Before> {
        let engine = self.engine.as_ref()?;
        let mut unique = HashSet::new();
        let mut first = None;
        let mut part = None;
        let mut parts = HashSet::new();
        let mut connections = true;
        for (doc, id, kind) in engine.history_items(redo) {
            if !matches!(doc, DocId::Board | DocId::Screen(_)) || !unique.insert((doc, id)) {
                continue;
            }
            first.get_or_insert((doc, id));
            if matches!(kind, "footprint" | "symbol") {
                part.get_or_insert((doc, id));
                parts.insert((doc, id));
            } else {
                connections &= matches!(kind, "segment" | "arc" | "via" | "wire" | "junction");
            }
        }
        let (doc, id) = part.or(first)?;
        let count = unique.len();
        let part_count = parts.len();
        let targets = if parts.is_empty() { unique } else { parts };
        let targets = targets.into_iter().filter_map(|(owner, key)| (owner == doc).then_some(key)).collect();
        let was = self.see(doc, id);
        Some(Before { redo, doc, id, was, count, parts: part_count, connections, targets, continuing: self.current_note().is_some() })
    }

    pub(in crate::shell) fn note_history(&mut self, before: Before, description: String) {
        let Before { redo, doc, id, was, count, parts, connections, mut targets, continuing } = before;
        let now = self.see(doc, id);
        let Some(primary) = now.as_ref().or(was.as_ref()) else {
            return self.note_history_message(description);
        };
        let board = doc == DocId::Board;
        let name = primary.name.as_deref().unwrap_or_default();
        let several = count > 1;
        let title = if name.is_empty() {
            description
        } else if several {
            let subject = if count == parts {
                format!("{count} {}", if board { "footprints" } else { "symbols" })
            } else if parts == 1 && connections {
                format!("{name} and {}", if board { "tracks" } else { "wires" })
            } else {
                format!("{name} and {} more", count - 1)
            };
            format!("{subject} {}", if redo { "changed again" } else { "restored" })
        } else {
            match (was.as_ref(), now.as_ref()) {
                (Some(was), Some(is)) => {
                    let mut differing = is.rows.iter().filter(|(row, value)| was.rows.iter().any(|(other, old)| other == row && old != value));
                    match (differing.next(), differing.next()) {
                        (Some((row, value)), None) => {
                            let row = if row == "Value" { String::new() } else { format!(" {row}") };
                            let value = if value.is_empty() { "empty" } else { value.as_str() };
                            if redo { format!("{name}{row} set to {value} again") } else { format!("{name}{row} restored to {value}") }
                        }
                        _ => format!("{name} {}", if redo { "changed again" } else { "restored" }),
                    }
                }
                (None, Some(_)) => format!("{name} restored"),
                _ => format!("{name} removed"),
            }
        };
        let show = if targets.len() == 1 && !name.is_empty() { format!("Show {name}") } else { "Show".to_owned() };
        if let Some(engine) = &self.engine {
            targets.retain(|&key| engine.design().locate(doc, key).is_some());
        }
        self.ui.feedback.history_note = Some(Box::new(Note {
            stamp: self.engine.as_ref().map(|engine| engine.stamp()),
            title,
            show,
            targets,
            board,
            several: several || continuing,
            back: None,
            expires: Some(self.ui.now + 2.0 * shell::toasts::LIFETIME),
        }));
    }

    pub(in crate::shell) fn note_history_message(&mut self, title: String) {
        self.ui.feedback.history_note = Some(Box::new(Note {
            stamp: self.engine.as_ref().map(|engine| engine.stamp()),
            title,
            show: String::new(),
            targets: HashSet::new(),
            board: true,
            several: false,
            back: None,
            expires: Some(self.ui.now + shell::toasts::LIFETIME),
        }));
    }

    pub(in crate::shell) fn expire_history_note(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Some(note) = self.ui.feedback.history_note.as_deref_mut() else { return false };
        if note.back.is_some() || self.ui.feedback.history_open || (tx.focus_visible() && tx.focused().is_some_and(|key| key.starts_with("history-"))) {
            if note.expires.is_some() {
                note.expires = Some(now + shell::toasts::LIFETIME);
            }
            return false;
        }
        let Some(due) = note.expires else { return false };
        if now < due {
            tx.wake_at(due);
            return false;
        }
        self.ui.feedback.history_note = None;
        true
    }

    fn current_note(&self) -> Option<&Note> {
        let note = self.ui.feedback.history_note.as_deref()?;
        let now = self.engine.as_ref().map(|engine| engine.stamp());
        (now == note.stamp).then_some(note)
    }

    fn note_box(&self) -> Option<[f32; 4]> {
        let note = self.current_note()?;
        if note.targets.is_empty() || self.ui.view != if note.board { View::Board } else { View::Schematic } {
            return None;
        }
        let (lo, hi): (V2, V2) = match (note.board, &self.pcb, &self.sheets) {
            (true, Some(pcb), _) => pcb.bounds(&self.canvases[shell::BOARD].scene, &note.targets)?,
            (false, _, Some(sheets)) => sheets.bounds(&self.canvases[shell::SHEET].scene, &note.targets)?,
            _ => return None,
        };
        let [x, y, w, h] = shell::tools::screen_bounds(self, lo, hi);
        let [width, height] = self.canvases[self.ui.view.canvas()].viewport().map(|side| side as f32);
        let [left, top, right, bottom] = self.panel_insets(self.ui.view).map(|side| side as f32);
        let (middle_x, middle_y) = (x + w / 2.0, y + h / 2.0);
        (middle_x >= left && middle_x <= width - right && middle_y >= top && middle_y <= height - bottom).then_some([x, y, w, h])
    }

    fn show_history_target(&mut self, tx: &mut rune::Tx) {
        let Some(note) = self.current_note() else { return };
        let (targets, view) = (note.targets.clone(), if note.board { View::Board } else { View::Schematic });
        let sheet = self.sheets.as_ref().filter(|_| self.ui.view == View::Schematic).map(|sheets| sheets.current);
        let camera = self.bookmark(self.ui.view.canvas());
        let place = Place { view: self.ui.view, sheet, selected: (*self.selected).clone(), camera };
        self.set_view(view);
        if view == View::Schematic
            && let Some(holding) = self.sheets.as_ref().zip(self.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).and_then(|(sheets, schematic)| sheets.holding(schematic, &targets))
        {
            self.go_to_sheet(holding);
        }
        self.set_selection(targets);
        self.focus_on_selection();
        if let Some(note) = self.ui.feedback.history_note.as_deref_mut() {
            note.back = Some(place);
            if tx.focus_visible() {
                tx.focus_when_shown("history-back", true);
            } else if let Some(canvas) = shell::canvas_key(self) {
                tx.focus_when_shown(canvas, false);
            }
        }
    }

    fn leave_history_target(&mut self, tx: &mut rune::Tx) {
        let Some(place) = self.ui.feedback.history_note.as_deref_mut().and_then(|note| note.back.take()) else { return };
        self.set_view(place.view);
        if let Some(sheet) = place.sheet {
            self.go_to_sheet(sheet);
        }
        self.restore_bookmark(place.view.canvas(), place.camera);
        self.set_selection(place.selected);
        if let Some(key) = shell::canvas_key(self) {
            tx.focus_when_shown(key, tx.focus_visible());
        }
    }
}

pub(in crate::shell) fn outline(s: &State) -> Option<El> {
    let [x, y, w, h] = s.note_box()?;
    let gap = crate::theme::step::S2H;
    Some(rune::el().key("history-mark").pin(Some(x - gap), Some(y - gap), None, None).size(w + gap * 2.0, h + gap * 2.0).radius(gap).border(stroke::RING, s.theme.c.accent).inert().a11y_hidden())
}

pub(in crate::shell) fn noticed(s: &State, frame: &shell::frame::Frame, notices: El, shown: &mut bool) -> El {
    let note = view(s, frame);
    *shown |= note.is_some();
    notices.children(note.map(|note| row().key("history-note-row").justify_center().child(note)))
}

fn view(s: &State, frame: &shell::frame::Frame) -> Option<El> {
    let note = s.current_note()?;
    let width = (frame.focus_rect(s)[2] - 2.0 * space::EDGE).max(0.0);
    let c = &s.theme.c;
    let k = &s.theme.kit;
    let jump = if note.back.is_some() {
        Some(chrome::button(k, "history-back", "Back", Weight::Secondary).on_press_tx(State::leave_history_target))
    } else if !note.targets.is_empty() && s.note_box().is_none() {
        Some(chrome::button(k, "history-show", &note.show, Weight::Secondary).on_press_tx(State::show_history_target))
    } else {
        None
    };
    let history = note.several.then(|| chrome::button(k, "history-open", "History", Weight::Secondary).on_press(|s: &mut State| s.ui.feedback.history_open = true));
    let close = chrome::icon_button(c, "history-note-close".to_owned(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Dismiss history notice")
        .help("Dismiss")
        .on_press(|s: &mut State| s.ui.feedback.history_note = None);
    Some(chrome::pill(c)
        .key("history-note")
        .max_w(width)
        .min_w(0.0)
        .role("status")
        .label(&note.title)
        .on_hover_change(|s: &mut State, inside, _tx| {
            if let Some(note) = s.ui.feedback.history_note.as_deref_mut() {
                note.expires = (!inside).then_some(s.ui.now + shell::toasts::LIFETIME);
            }
        })
        .pl(space::EDGE)
        .pr(crate::theme::step::S1)
        .gap(space::ROW_PAD)
        .radius(radius::ROW)
        .live_region(LiveRegion::Polite)
        .child(text(&note.title).font(ty::LABEL_STRONG).color(c.ink).truncate().help_when_truncated(&note.title).min_w(0.0).shrink())
        .children(jump)
        .children(history)
        .child(close))
}
