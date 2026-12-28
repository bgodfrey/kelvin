use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use kelvin_engine::action::find_action;
use kelvin_engine::i18n::ABOUT_KELVIN;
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
    pub(crate) picked: super::palette::menu::picked::Picked,
}

fn noop(_: &mut State, _: &mut rune::Tx) {}

pub(crate) fn connect(handle: &AppHandle<State>) {
    let stored = handle.clone();
    handle.update_if(move |s, _| {
        if s.native_menu.handle.is_none() {
            s.native_menu.handle = Some(stored);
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

fn about_item(s: &State) -> MenuItem<State> {
    MenuItem::new(s.tr(ABOUT_KELVIN), noop)
        .id("about")
        .instead_of("orderFrontStandardAboutPanel:")
        .with_action(|s: &mut State, tx| super::palette::menu::pick(s, &Pick::Run(Target::Command(Action::About)), tx))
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
            Row::Item { label, keys, pick, disabled, checked } => {
                if path.len() == 1 && path[0] == s.tr("Edit") && a_standard_edit_row(pick) {
                    continue;
                }
                let leaves_its_key_to_window_close = disabled.is_some() && matches!(pick, Pick::Run(Target::Command(Action::CloseProject)));
                let shortcut = equivalent(s, pick).filter(|_| !leaves_its_key_to_window_close);
                let pick = pick.clone();
                let title = match keys.as_slice() {
                    [keys] if keys.contains(", ") => format!("{label}    {keys}"),
                    _ => label.clone(),
                };
                let mut item = MenuItem::new(title, noop)
                    .id(format!("m{next}"))
                    .path(path.iter().cloned())
                    .enabled(disabled.is_none())
                    .checked(checked.unwrap_or(false))
                    .keys_first()
                    .with_action(move |s: &mut State, tx| {
                        if let Pick::Run(target) = &pick {
                            super::bots::leave_for(s, target);
                        }
                        super::palette::menu::pick(s, &pick, tx);
                    });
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
    let mut out = vec![settings_item(s), about_item(s)];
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

pub(crate) fn offer_history(s: &State) {
    if s.away.is_some() {
        return;
    }
    let elsewhere = s.ui.palette_open || super::modal_open(s);
    let offered = |action| elsewhere || super::palette::reason_for_action(s, action).is_none();
    rune::set_undo_menu(offered(Action::Undo), offered(Action::Redo));
}

pub(crate) fn refresh(s: &mut State) {
    let Some(handle) = &s.native_menu.handle else { return };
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

    #[test]
    fn no_command_takes_a_text_editing_key_from_the_system_items() {
        let mut s = State::blank();
        s.ui.view = View::Board;
        let taken: Vec<String> = items(&s).iter().filter_map(|item| Some((item.equivalent()?.to_string(), item.title().to_owned())))
            .filter(|(keys, _)| SYSTEM_EDIT_KEYS.iter().any(|key| Shortcut::parse_on(key, KeyPlatform::Mac).unwrap().to_string() == *keys))
            .map(|(keys, title)| format!("{title} {keys}")).collect();
        assert!(taken.is_empty(), "{taken:?}");
        let mut start = State::blank();
        start.manager.shown = true;
        let close = items(&start).into_iter().find(|item| item.title() == "Close Project").unwrap();
        assert!(!close.is_enabled() && close.equivalent().is_none(), "with no project open Close Project is grey and leaves Cmd+W to Window > Close");
    }
}
