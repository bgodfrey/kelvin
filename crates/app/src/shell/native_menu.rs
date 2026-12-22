use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use kelvin_engine::action::find_action;
use rune::{AppHandle, KeyPlatform, MenuItem, Shortcut};

use super::keymap::{Action, MAC_RESERVED, Preset, kicad_chord};
use super::palette::menu::{Pick, Row};
use super::palette::menubar;
use super::palette::Target;
use super::State;

// Forced by AppKit: a disabled item swallows its key equivalent, so a text field never sees it.
const SYSTEM_EDIT_KEYS: [&str; 6] = ["mod+a", "mod+c", "mod+v", "mod+x", "mod+z", "shift+mod+z"];

#[derive(Default)]
pub(crate) struct Refresh {
    handle: Option<AppHandle<State>>,
    signature: u64,
    at: f64,
    failed: Option<String>,
}

fn noop(_: &mut State, _: &mut rune::Tx) {}

pub(crate) fn connect(handle: &AppHandle<State>) {
    let stored = handle.clone();
    handle.update_if(move |s, _| {
        if s.native_menu.handle.is_none() {
            s.native_menu.handle = Some(stored.clone());
        }
        false
    });
}

fn rows(s: &State) -> Vec<Row> {
    if s.manager.shown {
        menubar::manager::manager_rows(s)
    } else {
        menubar::bar_rows(s)
    }
}

fn equivalent(s: &State, pick: &Pick) -> Option<Shortcut> {
    let spec = match pick {
        Pick::Run(Target::Command(action)) => s
            .keymap
            .binding(*action)
            .keys
            .chords_on(KeyPlatform::Mac)
            .first()
            .map(|chord| chord.to_string()),
        Pick::Run(Target::Menu(name)) if s.keymap.preset == Preset::KiCad => {
            find_action(name).and_then(|action| kicad_chord(action.get_default_hot_key()))
        }
        _ => None,
    }?;
    let system = matches!(pick, Pick::Run(Target::Command(Action::CloseProject | Action::OpenPreferences)));
    if !system && MAC_RESERVED.contains(&spec.as_str()) {
        return None;
    }
    let shortcut = Shortcut::parse_on(&spec, KeyPlatform::Mac).ok()?;
    let edits_text = SYSTEM_EDIT_KEYS.iter().any(|keys| Shortcut::parse_on(keys, KeyPlatform::Mac).is_ok_and(|system| system.to_string() == shortcut.to_string()));
    (!edits_text).then_some(shortcut)
}

fn settings_item(s: &State) -> MenuItem<State> {
    let mut item = MenuItem::new(s.tr("Settings..."), noop).id("settings").keys_first();
    let spec = s
        .keymap
        .binding(Action::OpenPreferences)
        .keys
        .chords_on(KeyPlatform::Mac)
        .first()
        .map(|chord| chord.to_string());
    if let Some(spec) = spec
        && let Ok(shortcut) = Shortcut::parse_on(&spec, KeyPlatform::Mac)
    {
        item = item.key_equivalent(shortcut);
    }
    item.with_action(|s: &mut State, _| s.run_soon(Action::OpenPreferences))
}

fn a_standard_edit_row(pick: &Pick) -> bool {
    matches!(pick, Pick::Run(Target::Command(Action::Undo | Action::Redo | Action::Cut | Action::Copy | Action::Paste | Action::SelectAll)))
}

fn walk(s: &State, rows: &[Row], path: &mut Vec<String>, out: &mut Vec<MenuItem<State>>, next: &mut usize) {
    for row in rows {
        match row {
            Row::Separator => {
                if !path.is_empty() {
                    out.push(MenuItem::separator().path(path.iter().cloned()));
                }
            }
            Row::Project(_) | Row::Heading(_) => {}
            Row::Submenu { title, rows } => {
                path.push(s.tr(title).to_owned());
                walk(s, rows, path, out, next);
                path.pop();
            }
            Row::Item { label, pick, disabled, checked, .. } => {
                if path.len() == 1 && path[0] == s.tr("Edit") && a_standard_edit_row(pick) {
                    continue;
                }
                let shortcut = equivalent(s, pick);
                let pick = pick.clone();
                let mut item = MenuItem::new(label.clone(), noop)
                    .id(format!("m{next}"))
                    .path(path.iter().cloned())
                    .enabled(disabled.is_none())
                    .checked(checked.unwrap_or(false))
                    .keys_first()
                    .with_action(move |s: &mut State, tx| super::palette::menu::pick(s, &pick, tx));
                *next += 1;
                if let Some(shortcut) = shortcut {
                    item = item.key_equivalent(shortcut);
                }
                out.push(item);
            }
        }
    }
}

pub(crate) fn items(s: &State) -> Vec<MenuItem<State>> {
    let mut out = vec![settings_item(s)];
    walk(s, &rows(s), &mut Vec::new(), &mut out, &mut 0);
    out
}

fn hash_rows(rows: &[Row], hasher: &mut DefaultHasher) {
    for row in rows {
        match row {
            Row::Item { label, keys, disabled, checked, .. } => {
                0u8.hash(hasher);
                label.hash(hasher);
                keys.hash(hasher);
                disabled.is_some().hash(hasher);
                checked.hash(hasher);
            }
            Row::Separator => 1u8.hash(hasher),
            Row::Submenu { title, rows } => {
                2u8.hash(hasher);
                title.hash(hasher);
                hash_rows(rows, hasher);
            }
            Row::Project(_) | Row::Heading(_) => 3u8.hash(hasher),
        }
    }
}

fn signature(s: &State, rows: &[Row]) -> u64 {
    let mut hasher = DefaultHasher::new();
    s.ui.view.name().hash(&mut hasher);
    s.manager.shown.hash(&mut hasher);
    crate::project_manager::welcome_shown(s).hash(&mut hasher);
    s.keymap.preset.name().hash(&mut hasher);
    for bind in &s.keymap.binds {
        bind.id.hash(&mut hasher);
        bind.keys.spec_on(KeyPlatform::Mac).hash(&mut hasher);
    }
    hash_rows(rows, &mut hasher);
    hasher.finish()
}

pub(crate) fn refresh(s: &mut State) {
    let Some(handle) = s.native_menu.handle.clone() else { return };
    if !cfg!(target_os = "macos") && !rune::is_headless() {
        return;
    }
    if s.native_menu.signature != 0 && s.ui.now - s.native_menu.at < 0.25 {
        return;
    }
    let found = rows(s);
    let signature = signature(s, &found);
    s.native_menu.at = s.ui.now;
    if signature == s.native_menu.signature {
        return;
    }
    s.native_menu.signature = signature;
    match handle.set_menu(items(s)) {
        Ok(()) => s.native_menu.failed = None,
        Err(error) => {
            let shown = error.to_string();
            if s.native_menu.failed.as_deref() != Some(&shown) {
                eprintln!("kelvin: the native menu was not installed: {shown}");
                s.native_menu.failed = Some(shown);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::View;

    fn shown(item: &MenuItem<State>) -> (Vec<String>, String, bool) {
        (item.menu_path().to_vec(), item.title().to_owned(), item.is_enabled())
    }

    fn flat(rows: &[Row], path: &mut Vec<String>, out: &mut Vec<(Vec<String>, String, bool)>) {
        for row in rows {
            match row {
                Row::Item { label, pick, disabled, .. } if !(path.len() == 1 && path[0] == "Edit" && a_standard_edit_row(pick)) => out.push((path.clone(), label.clone(), disabled.is_none())),
                Row::Item { .. } => {}
                Row::Submenu { title, rows } => {
                    path.push(title.to_string());
                    flat(rows, path, out);
                    path.pop();
                }
                Row::Separator | Row::Project(_) | Row::Heading(_) => {}
            }
        }
    }

    #[test]
    fn the_native_menu_holds_every_row_of_the_bar() {
        for view in [View::Board, View::Schematic] {
            let mut s = State::blank();
            s.ui.view = view;
            let mut want = Vec::new();
            flat(&menubar::bar_rows(&s), &mut Vec::new(), &mut want);
            let got: Vec<_> = items(&s).iter().filter(|item| !item.is_separator() && !item.menu_path().is_empty()).map(shown).collect();
            assert_eq!(got, want, "{view:?}");
        }
    }

    #[test]
    fn a_native_item_shows_the_keymap_key() {
        let s = State::blank();
        let at = |path: &[&str], title: &str, item: &MenuItem<State>| -> Option<Shortcut> {
            let want: Vec<String> = path.iter().map(|part| part.to_string()).collect();
            (item.menu_path() == want && item.title() == title).then(|| item.equivalent().cloned()).flatten()
        };
        let find = |path: &[&str], title: &str| items(&s).iter().find_map(|item| at(path, title, item)).expect("the row is in the native menu");
        assert_eq!(find(&["File"], "Save").to_string(), Shortcut::parse_on("mod+s", KeyPlatform::Mac).unwrap().to_string());
        let doubled: Vec<String> = items(&s).iter().filter(|item| item.menu_path() == ["Edit"] && ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"].contains(&item.title())).map(|item| item.title().to_owned()).collect();
        assert!(doubled.is_empty(), "the system's Edit items already hold these: {doubled:?}");
    }

    #[test]
    fn no_command_takes_a_text_editing_key_from_the_system_items() {
        let mut s = State::blank();
        s.ui.view = View::Board;
        let taken: Vec<String> = items(&s).iter().filter_map(|item| Some((item.equivalent()?.to_string(), item.title().to_owned())))
            .filter(|(keys, _)| SYSTEM_EDIT_KEYS.iter().any(|key| Shortcut::parse_on(key, KeyPlatform::Mac).unwrap().to_string() == *keys))
            .map(|(keys, title)| format!("{title} {keys}")).collect();
        assert!(taken.is_empty(), "{taken:?}");
    }
}
