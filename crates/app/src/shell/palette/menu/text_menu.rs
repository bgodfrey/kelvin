use super::{Menu, Pick, Row, SHEETS, first_item};
use crate::shell::State;
use crate::shell::keymap::mod_name;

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
    let (x, y) = menu.at();
    tx.focus_when_shown(format!("{}-{}", SHEETS[0], first_item(&rows)), tx.focus_visible());
    s.palette.menu = Some(Menu { at: [x, y], rows, open: None, open_sub: None, clear: Some([x, y, x, y]), anchor: None });
    s.palette.text_menu = Some(menu);
}

pub(crate) fn is_open(s: &State) -> bool {
    s.palette.menu.as_ref().is_some_and(|menu| menu.rows.iter().any(|row| matches!(row, Row::Item { pick: Pick::Text(..), .. })))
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
