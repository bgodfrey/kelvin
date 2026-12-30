// Port of KiCad 10.0.8 pcbnew/dialogs/panel_pcbnew_action_plugins.cpp (TransferDataToWindow, TransferDataFromWindow, OnMoveUpButtonClick, OnMoveDownButtonClick, OnReloadButtonClick) and PCB_EDIT_FRAME::GetOrderedActionPlugins of pcbnew/toolbars_pcb_editor.cpp.

use rune::{Color, Cursor, El, SurfaceFit, col, el, icon, row, text};
use rune_kit::Checkbox;
use serde_json::{Value, json};

use super::pages::File;
use super::{Preferences, panel};
use crate::shell::{State, chrome, icons};
use crate::shell::palette::form::chip;
use crate::shell::plugin_runner::{Entry, ordered};
use crate::theme::{Colors, radius, space, text as ty};
use crate::shell::feedback::Kind;

const SETTING: &str = "action_plugins";
const ROW_H: f32 = space::ROW_H;
const NAME_W: f32 = 200.0;
const SHOW_W: f32 = 84.0;
const CLASS_W: f32 = 140.0;
const ICON: f32 = 16.0;

impl Preferences {
    pub fn plugin_rows(&self) -> Vec<(Entry, bool)> {
        ordered(&self.plugin_entries, self.json(File::Pcbnew, SETTING).unwrap_or(&Value::Null))
    }

    fn store_plugins(&mut self, rows: &[(Entry, bool)]) {
        self.put(File::Pcbnew, SETTING, Value::Array(rows.iter().map(|(entry, visible)| json!({ entry.path.as_str(): visible })).collect()));
    }
}

impl State {
    pub fn plugin_select(&mut self, index: usize) {
        panel(self).plugin_selected = index;
    }

    pub fn plugin_toggle(&mut self, index: usize) {
        let preferences = panel(self);
        let mut rows = preferences.plugin_rows();
        let Some(row) = rows.get_mut(index) else { return };
        row.1 = !row.1;
        preferences.plugin_selected = index;
        preferences.store_plugins(&rows);
    }

    pub fn plugin_move(&mut self, up: bool) {
        let preferences = panel(self);
        let mut rows = preferences.plugin_rows();
        let row = preferences.plugin_selected;
        let other = if up { row.checked_sub(1) } else { Some(row + 1).filter(|&other| other < rows.len()) };
        let Some(other) = other.filter(|_| row < rows.len()) else { return };
        rows.swap(row, other);
        preferences.store_plugins(&rows);
        preferences.plugin_selected = other;
    }

    pub fn plugin_reload(&mut self) {
        self.refresh_plugins();
    }

    pub(crate) fn sync_plugin_list(&mut self) {
        if self.preferences.is_none() { return; }
        let entries = self.plugins.entries.clone();
        let icons = self.plugins.icons();
        let trace = self.plugins.trace.clone();
        let python: Vec<String> = entries.iter().filter(|entry| self.plugins.has_python_environment(&entry.path)).map(|entry| entry.path.clone()).collect();
        let preferences = panel(self);
        preferences.plugin_entries = entries;
        preferences.plugin_icons = icons;
        preferences.plugin_trace = trace;
        preferences.plugin_python = python;
        preferences.plugin_errors_shown = None;
        preferences.plugin_disabled.clear();
        preferences.plugin_selected = 0;
    }

    fn plugin_disable(&mut self, path: &str) {
        let disabled = &mut panel(self).plugin_disabled;
        if disabled.iter().any(|item| item == path) {
            disabled.retain(|item| item != path);
        } else {
            disabled.push(path.to_owned());
        }
    }

    pub fn plugin_recreate_environment(&mut self) {
        let preferences = panel(self);
        let Some(path) = preferences.plugin_rows().get(preferences.plugin_selected).map(|(entry, _)| entry.path.clone()) else { return };
        let started = self.plugins.recreate_environment(&path);
        let words = if started { "The environment of the plugin is made again." } else { "The environment of the plugin cannot be made again." };
        self.say(Kind::Info, "Plugins", words);
    }
}

fn failure(p: &Preferences, c: &Colors, index: usize, trace: &str) -> El {
    let frames: Vec<_> = trace.lines().filter_map(|line| line.trim().strip_prefix("File \"")?.split_once('"').map(|(path, _)| path)).collect();
    let entry = p.plugin_entries.iter().find(|entry| {
        !entry.path.is_empty() && frames.iter().any(|path| {
            if cfg!(windows) {
                path.replace('\\', "/").eq_ignore_ascii_case(&entry.path.replace('\\', "/"))
            } else {
                *path == entry.path
            }
        })
    });
    let name = entry.map(|entry| entry.name.as_str()).or_else(|| {
        frames.iter().rev().find(|path| !path.starts_with('<')).and_then(|path| path.rsplit(['/', '\\']).next())
    }).unwrap_or("Python plugin");
    let package = trace.lines().find_map(|line| line.strip_prefix("ModuleNotFoundError: No module named "));
    let message = match package {
        Some(package) => format!("Could not load {name}. Missing Python package {}.", package.trim_matches('\'')),
        None => format!("Could not load {name}. Check the details, then reload plugins."),
    };
    let shown = p.plugin_errors_shown == Some(index);
    let details = chrome::button(&p.kit, format!("plugin-details-{index}"), if shown { "Hide details" } else { "Show details" }, chrome::Weight::Secondary)
        .on_press(move |s: &mut State| panel(s).plugin_errors_shown = (!shown).then_some(index));
    let disable = entry.map(|entry| {
        let path = entry.path.clone();
        let disabled = p.plugin_disabled.contains(&path);
        chrome::button(&p.kit, format!("plugin-disable-{index}"), if disabled { "Undo disable" } else { "Disable plugin" }, chrome::Weight::Secondary)
            .help("On Save, remove this plugin from the current session until plugins reload.")
            .on_press(move |s: &mut State| s.plugin_disable(&path))
    });
    let badge = row().gap(space::ROW_PAD).items_center()
        .child(el().size(7.0, 7.0).radius(radius::FULL).fill(c.error))
        .child(text(message).font(ty::LABEL).color(c.error).wrap().grow(1.0).min_w(0.0))
        .children(disable).child(details);
    col().key(format!("plugin-error-{index}")).px(space::ROW_PAD).gap(4.0).child(badge)
        .children(shown.then(|| chrome::scrolled(col().key(format!("plugin-trace-{index}")).max_h(ROW_H * 6.0))
            .child(text(trace).font(ty::MONO).color(c.ink).wrap())))
}

pub fn view(p: &Preferences, c: &Colors) -> El {
    if !p.common.values.api_enable_server {
        let open = chrome::button(&p.kit, "plugin-open-api", "KiCad API settings", chrome::Weight::Secondary)
            .on_press(|s: &mut State| s.preferences_page(super::pages::page_index("KiCad API")));
        return col().gap(space::ROW_PAD).px(space::ROW_PAD).items_start()
            .child(text("Enable the KiCad API to use Python plugins.").font(ty::LABEL).color(c.ink))
            .child(open);
    }
    let rows = p.plugin_rows();
    let selected = p.plugin_selected.min(rows.len().saturating_sub(1));
    let python = rows.get(selected).is_some_and(|(entry, _)| p.plugin_python.contains(&entry.path));
    let empty = (rows.is_empty() && p.plugin_trace.is_empty()).then(|| text("No action plugins are installed. Put them in the scripting folders and press Reload.").font(ty::LABEL).color(c.ink_muted).wrap().px(12.0).py(6.0));
    let header_cell = |label: &str| text(label).font(ty::LABEL_STRONG).color(c.ink_muted);
    let header = row()
        .key("preferences-plugin-header")
        .px(space::ROW_PAD + 12.0)
        .gap(12.0)
        .items_center()
        .h(ROW_H)
        .child(header_cell("Action").w(NAME_W))
        .child(header_cell("Show Button").w(SHOW_W))
        .child(header_cell("Plugin").w(CLASS_W))
        .child(header_cell("Description").grow(1.0).min_w(0.0));
    let items = rows.into_iter().enumerate().map(|(index, (entry, visible))| {
        let on = index == selected;
        let disabled = p.plugin_disabled.contains(&entry.path);
        let check = Checkbox::new(visible && !disabled).disabled(disabled).on_toggle(move |s: &mut State| s.plugin_toggle(index)).build(&p.kit).key(format!("preferences-plugin-visible-{index}")).label(format!("Show {} in the toolbar", entry.name));
        let picture = match p.plugin_icons.get(&entry.path) {
            Some(pixels) => el().key(format!("preferences-plugin-icon-{index}")).w(ICON).h(ICON).pixels_fit(pixels, SurfaceFit::Fit),
            None => icon(&icons::PLUGIN, ICON).key(format!("preferences-plugin-icon-{index}")).color(c.ink_muted),
        };
        row()
            .key(format!("preferences-plugin-{index}"))
            .h(ROW_H)
            .px(12.0)
            .gap(12.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.active } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("option")
            .checked(on)
            .label(entry.name.clone())
            .on_press(move |s: &mut State| s.plugin_select(index))
            .child(row().gap(6.0).items_center().w(NAME_W).child(picture).child(text(entry.name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).truncate().help_when_truncated(entry.name).grow(1.0).min_w(0.0)))
            .child(row().w(SHOW_W).child(check))
            .child(text(entry.class_name.clone()).font(ty::LABEL).color(c.ink_muted).w(CLASS_W).truncate().help_when_truncated(entry.class_name))
            .child(text(entry.description.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(entry.description).grow(1.0).min_w(0.0))
    });
    let button = |key: &str, label: &str, on_press: fn(&mut State)| chip(format!("preferences-plugin-{key}"), label.to_owned(), false, c).on_press(on_press);
    let actions = row()
        .gap(6.0)
        .px(space::ROW_PAD)
        .flex_wrap()
        .child(button("up", "Move up", |s| s.plugin_move(true)))
        .child(button("down", "Move down", |s| s.plugin_move(false)))
        .child(button("directory", "Open plugin directory", State::open_plugin_directory))
        .child(button("reload", "Reload plugins", State::plugin_reload))
        .children(python.then(|| button("environment", "Recreate plugin environment", State::plugin_recreate_environment)));
    let starts = p.plugin_trace.match_indices("Traceback (most recent call last):").map(|(at, _)| at).filter(|at| *at > 0);
    let mut start = 0;
    let errors = starts.chain([p.plugin_trace.len()]).enumerate().filter_map(|(index, end)| {
        let trace = &p.plugin_trace[start..end];
        start = end;
        (!trace.trim().is_empty()).then(|| failure(p, c, index, trace))
    });
    col()
        .gap(4.0)
        .children(errors)
        .child(header)
        .child(chrome::scrolled(col().key("preferences-plugin-list").gap(1.0).px(space::ROW_PAD).max_h(ROW_H * 9.0)).children(items).children(empty))
        .child(actions)
}
