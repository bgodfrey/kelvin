use crate::shell::chrome::Cut;
use rune::{Cursor, El, el, icon, row, spacer, text};
use rune_kit::glyphs;

use super::State;
use super::keymap::Action;
use super::palette::Target;
use super::palette::menu::{Menu, Pick, Row};
use super::workspace::{self, Memory};
use crate::theme::{motion, radius, size, space, text as ty};

pub const ANCHOR: &str = "project-title";
const RECENT_SHOWN: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub index: usize,
    pub title: String,
    pub unsaved: bool,
    pub proposes: bool,
    pub active: bool,
    pub closable: bool,
    pub note: Option<String>,
}

fn memory_note(memory: Memory) -> Option<String> {
    match memory {
        Memory::Measured(bytes) => Some(format!("{:.0} MB", bytes as f64 / 1e6)),
        Memory::Opening(_) => Some("Opening".to_owned()),
        Memory::Unknown => None,
    }
}

fn command(s: &State, label: &str, action: Action) -> Row {
    Row::Item { label: label.to_owned(), keys: s.keymap.caps(action), pick: Pick::Run(Target::Command(action)), disabled: super::palette::disabled(s, &Target::Command(action)), checked: None }
}

pub fn rows(s: &State) -> Vec<Row> {
    let tabs = workspace::tabs(s);
    let closable = tabs.len() > 1;
    let mut rows = super::layouts::section(s);
    if workspace::shared::changed(s) {
        rows.push(command(s, "Reload saved project…", Action::Revert));
    }
    let named_above = !closable && super::layouts::several(s);
    rows.extend(tabs.into_iter().filter(|_| !named_above).map(|tab| Row::Project(Project { index: tab.index, title: tab.title, unsaved: tab.unsaved, proposes: tab.agent.is_some(), active: tab.active, closable, note: memory_note(tab.memory) })));
    if !named_above {
        rows.push(Row::Separator);
    }
    let recent: Vec<Row> = s
        .manager
        .recent
        .iter()
        .take(RECENT_SHOWN)
        .map(|recent| Row::Item { label: recent.name.clone(), keys: Vec::new(), pick: Pick::OpenRecent(recent.file.clone()), disabled: (!recent.exists).then_some("The file is not there anymore"), checked: None })
        .collect();
    if !recent.is_empty() {
        rows.push(Row::Submenu { title: "Open Recent", rows: recent });
    }
    rows.push(command(s, "Open Project...", Action::OpenProject));
    rows.push(command(s, "New Project...", Action::NewProject));
    if s.board().is_some() { rows.push(Row::Item { label: "Add another board".into(), keys: vec![], pick: Pick::AddBoard, disabled: None, checked: None }); }
    rows.push(Row::Separator);
    if s.product.is_none() {
        let mut editors = super::hud::editor_rows(s);
        editors.push(command(s, "Drawing sheet editor", Action::EditDrawingSheet));
        rows.push(Row::Submenu { title: "Editors", rows: editors });
        rows.push(Row::Separator);
    }
    if super::history::available(s) {
        rows.push(Row::Item { label: "Edit history".into(), keys: Vec::new(), pick: Pick::EditHistory, disabled: None, checked: None });
    }
    if let Some(branch) = crate::vcs::branch(s) {
        rows.push(Row::Item { label: format!("Branch: {branch}"), keys: Vec::new(), pick: Pick::Branch, disabled: None, checked: None });
    }
    let reveal = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in File Manager" };
    rows.push(command(s, reveal, Action::BrowseProject));
    rows.push(command(s, "Close Project", Action::CloseProject));
    rows
}

pub fn toggle(s: &mut State) {
    toggle_at(s, ANCHOR);
}

pub fn toggle_at(s: &mut State, anchor: &'static str) {
    if s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(anchor)) {
        s.palette.menu = None;
        return;
    }
    s.manager.load_recent();
    s.pcb_layouts = super::layouts::siblings(s).into();
    s.palette.menu = Some(Menu { at: [0.0, 0.0], rows: rows(s), open: None, open_sub: None, clear: None, anchor: Some(anchor) });
}

pub fn entry(s: &State, project: &Project, key: String, height: f32) -> El {
    let c = &s.theme.c;
    let index = project.index;
    let dot = match (project.proposes, project.unsaved) {
        (true, _) => Some(c.accent),
        (false, true) => Some(c.ink_muted),
        (false, false) => None,
    };
    let close = project.closable.then(|| {
        el().key(format!("project-close-{index}"))
            .size(18.0, 18.0)
            .center()
            .radius(radius::TIP)
            .role("button")
            .label(format!("Close {}", project.title))
            .help(format!("Close {}", project.title))
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .motion(motion::FAST)
            .on_press(move |s: &mut State| {
                s.palette.menu = None;
                workspace::close_tab(s, index);
            })
            .child(icon(&glyphs::CLOSE, 10.0).color(c.ink_muted))
    });
    row()
        .key(key)
        .h(height)
        .px(8.0)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::SHEET_ROW)
        .role("menuitem")
        .label(&project.title)
        .checked(project.active)
        .focusable(true)
        .focus_fill(c.hover)
        .no_focus_ring()
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.palette.menu = None;
            s.manager.shown = false;
            workspace::show(s, index);
        })
        .child(el().w(16.0).children(project.active.then(|| icon(&glyphs::CHECK, 14.0).color(c.ink))))
        .child(Cut::Middle.text(&project.title).font(ty::BODY).color(c.ink).min_w(0.0).shrink())
        .children(dot.map(|fill| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(fill).a11y_hidden()))
        .child(spacer())
        .children(project.note.clone().map(|note| text(note).font(ty::FIGURE).color(c.ink_muted)))
        .children(close)
}
