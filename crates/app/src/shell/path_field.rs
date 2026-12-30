use std::path::Path;

use rune::{Cursor, El, TextEdit, Tx, col, row, text};
use rune_kit::glyphs;

use super::State;
use super::chrome::{Cut, cut, icon_button};
use super::home::shown;
use crate::theme::{Colors, radius, space, step, text as ty};

pub use rune::FileDialogKind as PathKind;

fn message(value: &str, kind: &PathKind) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.contains('$') {
        return None;
    }
    let path = Path::new(value);
    match kind {
        PathKind::Open => (!path.is_file()).then(|| "Select an existing file.".to_owned()),
        PathKind::Folder => {
            if path.exists() && !path.is_dir() {
                Some("That path is a file, not a folder.".to_owned())
            } else {
                None
            }
        }
        PathKind::Save => {
            let parent = path.parent()?;
            if parent.as_os_str().is_empty() {
                return None;
            }
            if !parent.exists() {
                Some("Folder does not exist.".to_owned())
            } else if !parent.is_dir() {
                Some("That path is a file, not a folder.".to_owned())
            } else if cfg!(unix) && parent.metadata().is_ok_and(|meta| meta.permissions().readonly()) {
                Some("Folder is not writable.".to_owned())
            } else {
                None
            }
        }
    }
}

pub fn path_field(c: &Colors, key: &str, input: El, edit: &TextEdit, kind: PathKind, access: fn(&mut State) -> &mut TextEdit, browse: fn(&mut State, &mut Tx)) -> El {
    let value = &edit.text;
    let overlay = (!value.is_empty() && !edit.focused && !value.contains('$')).then(|| {
        let full = value.clone();
        row()
            .key(format!("{key}-shown"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius::FIELD)
            .fill(c.hover)
            .px(step::S2H)
            .items_center()
            .cursor(Cursor::Text)
            .on_press(move |s: &mut State| access(s).focused = true)
            .child(cut(text(shown(Path::new(&full))).font(ty::FIGURE).color(c.ink), &full, Cut::Middle).grow(1.0).min_w(0.0))
    });
    let boxed = row()
        .key(format!("{key}-box"))
        .h(space::FIELD_H)
        .px(step::S2H)
        .gap(space::BUTTON_GAP)
        .items_center()
        .fill(c.hover)
        .radius(radius::FIELD)
        .focus_within_ring(1.0, -1.0, c.ink);
    let input = input.opacity(if overlay.is_some() { 0.0 } else { 1.0 }).grow(1.0).min_w(0.0);
    let boxed = if value.is_empty() { boxed } else { boxed.help(value) }.child(input).children(overlay);
    let button = icon_button(c, format!("{key}-browse"), &glyphs::FOLDER_OPEN, space::ICON_BUTTON, false)
        .label(match kind {
            PathKind::Folder => "Choose a folder",
            PathKind::Open => "Choose a file",
            PathKind::Save => "Choose where to save",
        })
        .help("Browse\u{2026}")
        .on_press_tx(browse);
    let line = row().w_full().gap(space::BUTTON_GAP).items_center().child(boxed.grow(1.0).min_w(0.0)).child(button);
    match message(value, &kind) {
        Some(words) => col()
            .key(format!("{key}-field"))
            .w_full()
            .gap(step::S1H)
            .child(line)
            .child(text(words).key(format!("{key}-message")).font(ty::LABEL).color(c.warning).wrap()),
        None => col().key(format!("{key}-field")).w_full().child(line),
    }
}
