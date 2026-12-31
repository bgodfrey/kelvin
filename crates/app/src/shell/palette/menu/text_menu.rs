use super::{Menu, Pick, Row, SHEETS, first_item};
use crate::shell::State;
use crate::shell::keymap::mod_name;

#[derive(Clone, Debug, PartialEq)]
pub enum LinkPick {
    Open(String),
    Copy(String),
}

pub fn open(s: &mut State, menu: rune::TextMenu, tx: &mut rune::Tx) {
    if s.first_run.is_some() {
        return;
    }
    let rows: Vec<Row> = menu
        .items()
        .map(|item| {
            let Some(item) = item else { return Row::Separator };
            let key = match item.id() {
                "cut" => Some("X"),
                "copy" => Some("C"),
                "paste" => Some("V"),
                "select-all" => Some("A"),
                _ => None,
            };
            Row::Item {
                label: item.title().to_owned(),
                keys: key.map(|key| vec![mod_name().to_owned(), key.to_owned()]).unwrap_or_default(),
                pick: Pick::Text(item.id().to_owned()),
                disabled: (!item.is_enabled()).then_some("Nothing is selected"),
                checked: item.is_checked().then_some(true),
            }
        })
        .collect();
    show(s, menu.at(), rows, tx);
    s.palette.text_menu = Some(menu);
}

fn show(s: &mut State, (x, y): (f32, f32), rows: Vec<Row>, tx: &mut rune::Tx) {
    tx.focus_when_shown(format!("{}-{}", SHEETS[0], first_item(&rows)), tx.focus_visible());
    s.palette.menu = Some(Menu { at: [x, y], rows, open: None, open_sub: None, clear: Some([x, y, x, y]), anchor: None });
}

pub(super) fn pick_link(s: &mut State, choice: &LinkPick, tx: &mut rune::Tx) {
    match choice {
        LinkPick::Open(url) => open_link(s, url, tx),
        LinkPick::Copy(url) => tx.copy(url),
    }
}

fn web_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
}

pub(in crate::shell) fn open_link(s: &mut State, url: &str, tx: &mut rune::Tx) {
    use crate::shell::feedback::Kind;
    if !web_link(url) {
        s.say(Kind::Info, "Link type not supported", "For security reasons, this type of link can only be copied.");
    } else if tx.open_url(url).is_err() {
        s.say(Kind::Info, "Could not open link", "Copy the link and paste it into your browser.");
    }
}

pub(in crate::shell) fn link_menu(s: &mut State, url: &str, point: rune::PointerPress, tx: &mut rune::Tx) {
    let item = |label: &str, pick| Row::Item { label: label.into(), keys: Vec::new(), pick, disabled: None, checked: None };
    let mut rows = Vec::new();
    if web_link(url) {
        rows.push(item("Open link", Pick::Link(LinkPick::Open(url.into()))));
    }
    rows.push(item("Copy link", Pick::Link(LinkPick::Copy(url.into()))));
    s.palette.text_menu = None;
    show(s, (point.x, point.y), rows, tx);
}

pub(crate) fn is_open(s: &State) -> bool {
    s.palette.menu.as_ref().is_some_and(|menu| menu.rows.iter().any(|row| matches!(row, Row::Item { pick: Pick::Text(_) | Pick::Link(_), .. })))
}

pub(super) fn pick(s: &mut State, id: &str, tx: &mut rune::Tx) {
    if let Some(menu) = &s.palette.text_menu {
        tx.pick_text_menu(menu, id);
    }
}

pub fn field_keeps_focus(s: &mut State) -> bool {
    is_open(s) || s.palette.text_menu.take().is_some()
}

pub(crate) fn layer(s: &State, window: [f32; 2]) -> Option<rune::El> {
    is_open(s).then(|| super::view(s, window, None)).flatten()
}
