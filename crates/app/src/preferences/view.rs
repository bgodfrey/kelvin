// Port of KiCad 10.0.8 common/dialogs/dialog_configure_preferences.cpp: the page list and the page of Preferences in Kelvin's look.

use kelvin_engine::settings::color4d::Color4d;
use rune::{Color, Cursor, El, Key, col, el, row, text};
use rune_kit::{Checkbox, Select, SelectAppearance, TextInput};

use super::pages::{FP_LAYERS, File, Maintenance, PAGES, Row};
use super::text_items::text_item_of;
use super::toolbars::toolbar_filter_of;
use crate::shell::toolbar_config::ToolbarEditor;
use super::{COLOR_PREVIEW_SIZE, Preferences, TITLE, edit_of, filter_of};
use kelvin_app::canvas::CANVAS_MARK;
use crate::shell::{List, PREVIEW, State};
use crate::shell::chrome::{self, Weight, group_label};
use crate::shell::parts;
use crate::shell::dialog_shell;
use crate::shell::inspector::color::{self, Host};
use crate::shell::palette::{form::chip, hotkeys};
use crate::theme::{Colors, motion, radius, space, text as ty};

const WIDTH: f32 = 980.0;
const HEIGHT: f32 = 680.0;
const TREE_W: f32 = 220.0;
const LABEL_W: f32 = 240.0;
const FIELD_W: f32 = 120.0;
const TEXT_W: f32 = 340.0;
const OPTION_H: f32 = space::ROW_H;
const ROW_H: f32 = space::ROW_H;

fn page_title(page: &super::pages::Page) -> String {
    match page.group {
        "Colors" => format!("{} · Colors", page.title),
        "Common" | "Program" | "Plugins" => page.title.to_owned(),
        _ => format!("{} · {}", page.group, page.title),
    }
}

fn tree(s: &State, p: &Preferences, c: &Colors) -> El {
    let search = TextInput::new(&p.filter).width(None).label("Search settings").placeholder(" Search settings").text_style(ty::LABEL).height(28.0).on_edit(filter_of).build(&p.kit).key("preferences-search");
    let pages = crate::shell::chrome::scrolled(col().key("preferences-pages").grow(1.0).min_h(0.0).gap(2.0));
    let mut groups: Vec<&str> = Vec::new();
    for page in &PAGES {
        if !groups.contains(&page.group) {
            groups.push(page.group);
        }
    }
    let order = ["Common", "Symbol Editor", "Schematic Editor", "Footprint Editor", "PCB Editor",
        "3D Viewer", "Gerber Viewer", "Drawing Sheet Editor", "Colors", "Plugins", "Program"];
    groups.sort_by_key(|group| order.iter().position(|entry| entry == group).unwrap_or(order.len()));
    let searching = !p.filter.text.trim().is_empty();
    let listed = groups.iter().flat_map(|&group| PAGES.iter().enumerate().filter(move |(_, page)| page.group == group));
    let mut rows = Vec::new();
    let mut group = "";
    for (index, page) in listed {
        if page.group != group {
            group = page.group;
            let count = PAGES.iter().filter(|item| item.group == group).count();
            rows.push(row().h(ROW_H).px(space::ROW_PAD).items_center()
                .child(parts::section_heading(c, group)).child(rune::spacer())
                .child(text(count.to_string()).font(ty::FIGURE).color(c.ink_muted)));
        }
        let on = index == p.page && !searching;
        let title = match page.title {
            "Common" => "General".to_owned(),
            "Display Options" | "Editing Options" | "Origin & Axes" | "Grids" | "Toolbars" => {
                let editor = page.group.trim_end_matches(" Editor").trim_end_matches(" Viewer");
                format!("{editor} · {}", page.title.trim_end_matches(" Options"))
            }
            _ => page.title.to_owned(),
        };
        let broken = p.invalid.iter().any(|(bad, _)| *bad == index);
        rows.push(
            row().key(format!("preferences-page-{index}"))
                .h(ROW_H)
                .pl(space::DIALOG_PAD)
                .pr(space::ROW_PAD)
                .gap(8.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if on { c.active } else { Color::TRANSPARENT })
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .focusable(true)
                .role("tab")
                .checked(on)
                .label(if broken { format!("{}, has an invalid value", page_title(page)) } else { page_title(page) })
                .motion(motion::FAST)
                .child(text(&title).font(if on { ty::LABEL_STRONG } else { ty::LABEL })
                    .color(if on { c.ink } else { c.ink_muted }).min_w(0.0).shrink().truncate().help_when_truncated(title))
                .children(broken.then(|| el().w(6.0).h(6.0).radius(radius::FULL).fill(c.error)))
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    s.preferences_page(index);
                }),
        );
    }
    let pages = pages.child(chrome::glide(List::PreferencePages, chrome::hovered(s, List::PreferencePages), ROW_H, rows.len(), rows, c));
    col().w(TREE_W).px(8.0).pt(8.0).gap(2.0).border_sides([0.0, 0.5, 0.0, 0.0], c.rule).child(row().pb(6.0).child(search.grow(1.0).min_w(0.0))).child(pages.pb(8.0))
}

fn labelled(c: &Colors, label: impl AsRef<str>, control: El) -> El {
    labelled_with_keys(c, label.as_ref(), &[], control)
}

fn labelled_with_keys(c: &Colors, label: &str, keys: &[String], control: El) -> El {
    let title = row().min_h(OPTION_H).items_center().w(LABEL_W).shrink().gap(space::BUTTON_GAP)
        .child(text(label).font(ty::LABEL).color(c.ink).wrap())
        .children((!keys.is_empty()).then(|| crate::shell::chrome::caps(c, keys)));
    row().gap(12.0).items_start().px(space::ROW_PAD).min_h(OPTION_H).child(title).child(control)
}

fn select(p: &Preferences, key: String, label: &str, names: &[impl AsRef<str>], current: Option<&str>) -> Select {
    let open = p.select_open.as_ref() == Some(&key);
    Select::new(&key, names)
        .appearance(SelectAppearance::Field)
        .label(label)
        .current(current)
        .open(open)
        .on_toggle(move |s: &mut State| super::panel(s).select_open = (!open).then(|| key.clone()))
        .on_close(|s: &mut State| super::panel(s).select_open = None)
}

fn layer_select(p: &Preferences, key: String, value: &str, layer: &mut Vec<El>, choose: impl Fn(&mut State, &'static str) + Clone + 'static) -> El {
    let names = FP_LAYERS.iter().map(|(_, name)| *name).collect::<Vec<_>>();
    let current = FP_LAYERS.iter().find(|(id, _)| *id == value).map_or(value, |(_, name)| *name);
    select(p, key, "Layer", &names, Some(current)).width(TREE_W)
        .on_choose(move |s: &mut State, name, _| {
            super::panel(s).select_open = None;
            if let Some(&(id, _)) = FP_LAYERS.iter().find(|(_, label)| *label == name) {
                choose(s, id);
            }
        }).build(&p.kit, layer)
}

fn option(c: &Colors, (page, index): (usize, usize), value: i64, label: &str, on: bool) -> El {
    chip(format!("preferences-{page}-{index}-{value}"), label.to_owned(), on, c).on_press(move |s: &mut State| s.preferences_pick(page, index, value))
}

fn field(p: &Preferences, (page, index): (usize, usize), unit: &str, width: f32, c: &Colors) -> El {
    let item = &PAGES[page].rows[index];
    let invalid = p.invalid.contains(&(page, index));
    let input = TextInput::new(&p.edits[page][index])
        .width(Some(width))
        .label(item.label().unwrap_or("Value"))
        .text_style(if matches!(item, Row::Number { .. }) { ty::FIGURE } else { ty::LABEL })
        .height(28.0)
        .invalid(invalid)
        .disabled(p.greyed(page, index))
        .on_edit(move |s: &mut State| edit_of(s, page, index))
        .on_change(move |s: &mut State, _| s.preferences_edited(page, index));
    let input = if unit.is_empty() { input } else { input.trailing(text(unit).font(ty::LABEL).color(c.ink_muted)) };
    let input = input.build(&p.kit)
        .key(format!("preferences-field-{page}-{index}"));
    let message = match item {
        Row::Number { range: Some((min, max)), unit, .. } if super::length_scale(unit).is_none() => format!("Enter a number from {min} to {max}."),
        _ => "Enter a number.".to_owned(),
    };
    row().gap(8.0).items_center().child(input).children(invalid.then(|| text(message).role("alert").font(ty::LABEL).color(c.error)))
}

fn body_row(s: &State, p: &Preferences, at: (usize, usize), layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let c = &t.c;
    let (page, index) = at;
    let file = PAGES[page].file;
    let item = &PAGES[page].rows[index];
    match item {
        Row::Group(title) => group_label(c, title).mt(10.0),
        Row::Note(note) => text(super::pages::note(note)).font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD),
        Row::Check(label, path) => {
            let on = p.flag(item, file);
            let shown = if *path == "editing.ctrl_click_highlight" {
                format!("{}: {}", crate::shell::keymap::mod_name(), label)
            } else {
                (*label).to_owned()
            };
            let check = Checkbox::new(on).disabled(p.greyed(page, index)).on_toggle(move |s: &mut State| s.preferences_toggle(page, index)).build(&p.kit).key(format!("preferences-check-{page}-{index}")).label(shown.clone());
            row().gap(8.0).items_center().px(space::ROW_PAD).min_h(ROW_H).child(check).child(text(shown).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
        }
        Row::Inverted(label, _) | Row::Flag(label, _, _) | Row::Sketch(label, _) => {
            let on = p.flag(item, file);
            let check = Checkbox::new(on).disabled(p.greyed(page, index)).on_toggle(move |s: &mut State| s.preferences_toggle(page, index)).build(&p.kit).key(format!("preferences-check-{page}-{index}")).label(*label);
            row().gap(8.0).items_center().px(space::ROW_PAD).min_h(ROW_H).child(check).child(text(*label).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
        }
        Row::Pick(label, path, options) => {
            let now = p.number_of(file, path);
            labelled(c, label, row().role("radiogroup").label(*label).flex_wrap().gap(6.0).grow(1.0).min_w(0.0).children(options.iter().map(|(value, name)| option(c, at, *value, name, *value == now)))).pb(8.0)
        }
        Row::Grid(label, super::grid_list::CURRENT) => {
            if p.filter.text.trim().is_empty() {
                return el();
            }
            chrome::button(&p.kit, format!("preferences-open-grid-{page}"), label, Weight::Secondary)
                .on_press(move |s: &mut State| s.preferences_page(page))
        }
        Row::Grid(label, path) => {
            let now = p.number_of(file, path);
            let sizes = p.grid_names(file);
            let keys: &[String] = match *path {
                "window.grid.fast_grid_1" => &p.fast_grid_keys[0],
                "window.grid.fast_grid_2" => &p.fast_grid_keys[1],
                _ => &[],
            };
            let current = sizes.get(now as usize).map(String::as_str);
            let picker = select(p, format!("preferences-grid-choice-{page}-{index}"), label, &sizes, current)
                .on_choose(move |s: &mut State, name, _| {
                    let p = super::panel(s);
                    p.select_open = None;
                    if let Some(value) = p.grid_names(file).iter().position(|choice| choice == name) {
                        s.preferences_pick(page, index, value as i64);
                    }
                }).build(&p.kit, layer);
            labelled_with_keys(c, label, keys, picker)
        }
        Row::Name(label, path, names) if *names == FP_LAYERS => {
            let value = p.json(file, path).and_then(serde_json::Value::as_str).unwrap_or_default();
            let picker = layer_select(p, format!("preferences-layer-{page}-{index}"), value, layer,
                move |s, id| s.preferences_name(page, index, id));
            labelled(c, label, picker)
        }
        Row::Name(label, path, names) => {
            let now = p.json(file, path).and_then(serde_json::Value::as_str).unwrap_or_default();
            let files = p.colors.choices.iter().filter_map(|choice| choice.file.as_ref().map(|file| (file.clone(), choice.name.clone())));
            let listed = names.iter().flat_map(|&(value, name)| if value == super::pages::THEME_FILES { files.clone().collect::<Vec<_>>() } else { vec![(value.to_owned(), name.to_owned())] });
            if *path == "appearance.color_theme" {
                let names = listed.collect::<Vec<_>>();
                let current = names.iter().find(|(value, _)| value == now).map(|(_, name)| name.as_str());
                let labels = names.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>();
                let linked = p.symbol_editor.values.use_eeschema_color_settings;
                let picker = select(p, "preferences-theme".to_owned(), label, &labels, current)
                    .disabled(linked)
                    .on_choose(move |s: &mut State, name, _| {
                        super::panel(s).select_open = None;
                        if let Some((value, _)) = names.iter().find(|(_, title)| title == name) {
                            s.preferences_name(page, index, value);
                        }
                    }).build(&p.kit, layer);
                let note = if linked { "The schematic theme follows the PCB Editor." } else { "Only the Symbol Editor uses this choice." };
                return labelled(c, label, col().gap(4.0).child(picker).child(text(note).font(ty::LABEL).color(c.ink_muted).wrap()));
            }
            let chips = listed.map(|(value, name)| {
                let on = value == now;
                chip(format!("preferences-{page}-{index}-{value}"), name, on, c).on_press(move |s: &mut State| s.preferences_name(page, index, &value))
            });
            labelled(c, label, row().role("radiogroup").label(*label).flex_wrap().gap(6.0).grow(1.0).min_w(0.0).children(chips)).pb(8.0)
        }
        Row::Number { label, path, unit, .. } if path.starts_with("render.raytrace_light") => {
            let angle = p.number_of(file, path) as f32;
            let diagram = super::samples::direction(angle, path.contains("Elevation"), c);
            labelled(c, label, row().items_center().gap(space::ROW_PAD).child(field(p, at, unit, FIELD_W, c)).child(diagram))
        }
        Row::Number { label, unit, range, .. } => {
            let suffix = match (*unit, range) {
                _ if super::length_scale(unit).is_some() => p.units_of(file).short_name().to_owned(),
                ("deg", Some((min, max))) => format!("°  {min}–{max}"),
                ("deg", None) => "°".to_owned(),
                (unit, Some((min, max))) => format!("{unit}  {min}–{max}"),
                (unit, None) => unit.to_owned(),
            };
            labelled(c, label, field(p, at, &suffix, FIELD_W, c))
        }
        Row::Text(label, "appearance.default_font") => {
            let names = p.fonts.get_or_init(|| kelvin_engine::font::font_choices(false));
            let name = &p.edits[page][index].text;
            let current = if name.is_empty() { kelvin_engine::font::KICAD_FONT_NAME } else { name.as_str() };
            let key = format!("preferences-font-{page}-{index}");
            let picker = select(p, key.clone(), label, names, Some(current))
                .on_choose(move |s: &mut State, name, _| {
                    super::panel(s).select_open = None;
                    *edit_of(s, page, index) = rune::TextEdit::new(name);
                    s.preferences_edited(page, index);
                }).build(&p.kit, layer);
            let choose = chrome::button(&p.kit, "preferences-font-choose", "Choose…", Weight::Secondary)
                .on_press(move |s: &mut State| super::panel(s).select_open = Some(key.clone()));
            labelled(c, label, col().child(row().items_center().gap(space::ROW_PAD).child(picker).child(choose))
                .child(super::samples::font(current, c)))
        }
        Row::Text(label, _) => labelled(c, label, field(p, at, "", TEXT_W, c)),
        Row::Preset(label, _) => row().px(space::ROW_PAD).py(2.0).child(chip(format!("preferences-preset-{page}-{index}"), (*label).to_owned(), false, c).on_press(move |s: &mut State| s.preferences_preset(page, index))),
        Row::Button(label, kind) => {
            let kind = *kind;
            let asking = kind == Maintenance::ResetAll && p.confirm_reset;
            let button = chip(format!("preferences-maintain-{page}-{index}"), (*label).to_owned(), asking, c);
            if p.greyed(page, index) {
                return row().px(space::ROW_PAD).child(button.disabled(true).opacity(motion::DISABLED_OPACITY));
            }
            if kind == Maintenance::RemoveImport && !p.can_remove_import {
                return row().items_center().px(space::ROW_PAD).py(crate::theme::step::HALF).gap(8.0)
                    .child(button.disabled(true).opacity(crate::theme::motion::DISABLED_OPACITY))
                    .child(text("Nothing was brought over.").font(ty::LABEL).color(c.ink_muted).wrap());
            }
            let button = if kind == Maintenance::SaveReport {
                button.on_press_tx(|_: &mut State, tx| crate::first_run::report::save(tx))
            } else if kind == Maintenance::BrowsePython {
                button.on_press_tx(|_: &mut State, tx| super::plugin_status::browse_python(tx))
            } else {
                button.on_press(move |s: &mut State| s.preferences_maintain(kind))
            };
            let confirm = asking.then(|| {
                row().gap(8.0)
                    .items_center()
                    .flex_wrap()
                    .child(text("Every setting of every program returns to its default. The Open Recent history stays.").font(ty::LABEL).color(c.error).wrap().min_w(0.0))
                    .child(chip("preferences-reset-confirm".to_owned(), "Reset all settings".to_owned(), false, c).on_press(|s: &mut State| s.preferences_reset_all()))
                    .child(chip("preferences-reset-cancel".to_owned(), "Keep my settings".to_owned(), false, c).on_press(|s: &mut State| s.preferences_cancel_reset()))
            });
            col().gap(6.0).items_start().px(space::ROW_PAD).py(2.0).child(button).children(confirm)
        }
        Row::LayerColors | Row::SchematicColors | Row::GerberColors | Row::FootprintColors | Row::SheetColors => colors(p, c, file, layer),
        Row::GridList => grid_list(s, p, c),
        Row::LayerNames => layer_names(p, c),
        Row::TextItems => text_items(p, layer),
        Row::Toolbars(editor) => toolbars(p, c, *editor),
        Row::DataSources => super::data_sources::view(p, c),
        Row::FieldNames => super::field_names::view(p, c),
        Row::ActionPlugins => super::action_plugins::view(p, c),
        Row::Hotkeys => p.hotkeys.as_ref().map_or_else(el, |editor| hotkeys::page(s, editor, layer)),
        Row::WorkLike => {
            use crate::shell::habits::Habits;
            use crate::shell::keymap::{Action, Preset};

            let choices = [
                ("Work like KiCad", Action::WorkLikeKicad, Preset::KiCad, Habits::KICAD),
                ("Work like Kelvin", Action::WorkLikeKelvin, Preset::Kelvin, Habits::KELVIN),
            ];
            let buttons = choices.into_iter().map(|(label, action, preset, habits)| {
                let on = p.work_like.unwrap_or(p.preset_before) == preset && p.habits == habits;
                chip(format!("preferences-{action:?}"), label.to_owned(), on, c).disabled(on).on_press(move |s: &mut State| s.run(action))
            });
            labelled(c, "Keys, scroll and motion", row().gap(crate::theme::step::S2).flex_wrap().children(buttons))
        }
        Row::Habit(label, _) => {
            let check = Checkbox::new(p.flag(item, file)).disabled(p.greyed(page, index)).on_toggle(move |s: &mut State| s.preferences_toggle(page, index)).build(&p.kit).key(format!("preferences-check-{page}-{index}")).label(*label);
            row().gap(8.0).items_center().px(space::ROW_PAD).min_h(ROW_H).child(check).child(text(*label).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
        }
        Row::KelvinUpdates | Row::KelvinInstall | Row::KelvinUsage | Row::KelvinImprove | Row::PointerHints => {
            let label = item.label().unwrap_or_default();
            let on = match item {
                Row::PointerHints => p.hints_on,
                Row::KelvinInstall => p.installs,
                Row::KelvinUsage => p.usage.0,
                Row::KelvinImprove => p.usage.1,
                _ => p.updates,
            };
            let check = Checkbox::new(on).disabled(p.greyed(page, index)).on_toggle(move |s: &mut State| s.preferences_toggle(page, index)).build(&p.kit).key(format!("preferences-check-{page}-{index}")).label(label);
            row().gap(8.0).items_center().px(space::ROW_PAD).min_h(ROW_H).child(check).child(text(label).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
        }
        Row::KelvinModelCache => {
            let line = match p.stock_models {
                0 => "Downloaded 3D models: none. The 3D view offers to get missing stock models from KiCad's library.".to_owned(),
                bytes => format!("Downloaded 3D models: {} from KiCad's library, used by the 3D view and the studio exports.", kelvin_engine::pcb::model3d::stock::megabytes(bytes)),
            };
            let clear = (p.stock_models > 0).then(|| chip("preferences-stock-models-clear".to_owned(), "Delete downloaded 3D models".to_owned(), false, c).on_press(|s: &mut State| s.preferences_clear_stock_models()));
            let forget = (p.stock_absent > 0).then(|| {
                let label = if p.stock_absent == 1 { "Look again for 1 model the library lacked".to_owned() } else { format!("Look again for {} models the library lacked", p.stock_absent) };
                chip("preferences-stock-models-forget-absent".to_owned(), label, false, c).on_press(|s: &mut State| s.preferences_forget_absent_stock_models())
            });
            col().gap(6.0).items_start().px(space::ROW_PAD).py(2.0).child(text(line).font(ty::LABEL).color(c.ink).wrap().min_w(0.0)).child(row().gap(6.0).flex_wrap().children(clear).children(forget))
        }
        Row::MoveKeepsWires => {
            let check = Checkbox::new(p.move_keeps_wires).on_toggle(|s: &mut State| s.preferences_toggle_move_keeps_wires()).build(&p.kit).key("preferences-move-keeps-wires").label(super::wires::LABEL);
            row().gap(8.0).items_center().px(space::ROW_PAD).min_h(ROW_H).child(check).child(text(super::wires::LABEL).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
        }
        Row::Appearance => {
            let chips = super::appearance::Choice::ALL.into_iter().map(|choice| chip(format!("preferences-appearance-{}", choice.name()), choice.name().to_owned(), p.appearance == choice, c).on_press(move |s: &mut State| s.show_appearance_choice(choice)));
            labelled(c, "Appearance", row().role("radiogroup").label("Appearance").gap(6.0).grow(1.0).min_w(0.0).children(chips))
        }
        Row::Adapter => {
            let chips = p.adapter_choices().into_iter().enumerate().map(|(n, (name, choice))| {
                let on = choice == p.adapter;
                chip(format!("preferences-adapter-{n}"), name, on, c).on_press(move |s: &mut State| s.preferences_adapter(choice.clone()))
            });
            let note = text("Takes effect the next time Kelvin starts.").font(ty::LABEL).color(c.ink_muted).wrap().min_w(0.0);
            col().child(labelled(c, "Graphics adapter", row().role("radiogroup").label("Graphics adapter").flex_wrap().gap(6.0).grow(1.0).min_w(0.0).children(chips))).child(note.px(space::ROW_PAD)).pb(8.0)
        }
        Row::ApiStatus => text(p.api_status()).font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD),
        Row::PythonStatus => text(p.python_status()).font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD),
        Row::Swatch(label, path, default) => {
            let current = p.swatch_color(file, path, default);
            swatch(p, c, swatch_key(at), label, &current, true, move |s| s.press_preference_swatch(page, index))
        }
    }
}

fn toolbars(p: &Preferences, c: &Colors, editor: ToolbarEditor) -> El {
    let items = p.toolbar_items(editor);
    let selected = p.toolbar.selected;
    let list = items.into_iter().enumerate().map(|(index, name)| {
        let on = selected == Some(index);
        row()
            .key(format!("preferences-toolbar-item-{index}"))
            .h(ROW_H)
            .px(12.0)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.active } else { Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("option")
            .checked(on)
            .label(&name)
            .child(text(name).font(ty::LABEL).color(c.ink))
            .on_press(move |s: &mut State| s.preferences_toolbar_select(index))
    });
    let button = |key: &str, label: &str, on_press: fn(&mut State, ToolbarEditor)| chip(format!("preferences-toolbar-{key}"), label.to_owned(), false, c).on_press(move |s: &mut State| on_press(s, editor));
    let actions = row()
        .gap(6.0)
        .px(space::ROW_PAD)
        .flex_wrap()
        .child(button("up", "Move up", |s, e| s.preferences_toolbar_move(e, true)))
        .child(button("down", "Move down", |s, e| s.preferences_toolbar_move(e, false)))
        .child(button("delete", "Delete", State::preferences_toolbar_delete))
        .child(button("separator", "Insert separator", State::preferences_toolbar_separator))
        .child(button("spacer", "Insert spacer", State::preferences_toolbar_spacer))
        .child(button("reset", "Reset to defaults", State::preferences_toolbar_reset));
    let filter = TextInput::new(&p.toolbar.filter).width(Some(TEXT_W)).label("Filter actions").placeholder(" Filter actions").text_style(ty::LABEL).height(28.0).on_edit(toolbar_filter_of).build(&p.kit).key("preferences-toolbar-filter");
    let hits = p.toolbar.hits(editor).into_iter().map(|(id, name)| chip(format!("preferences-toolbar-add-{id}"), name.to_owned(), false, c).on_press(move |s: &mut State| s.preferences_toolbar_add(editor, id)));
    col()
        .gap(6.0)
        .child(crate::shell::chrome::scrolled(col().key("preferences-toolbar-list").gap(1.0).px(space::ROW_PAD).max_h(220.0)).children(list))
        .child(actions)
        .child(row().px(space::ROW_PAD).child(filter))
        .child(row().key("preferences-toolbar-hits").flex_wrap().gap(6.0).px(space::ROW_PAD).children(hits))
}

fn text_items(p: &Preferences, layer: &mut Vec<El>) -> El {
    let items = p.text_items.iter().enumerate().map(|(item, edit)| {
        let input = TextInput::new(edit)
            .width(Some(TEXT_W))
            .label("Text item")
            .text_style(ty::LABEL)
            .height(28.0)
            .on_edit(move |s: &mut State| text_item_of(s, item))
            .on_change(move |s: &mut State, _| s.preferences_text_item_edited(item))
            .build(&p.kit)
            .key(format!("preferences-text-item-{item}"));
        let picker = layer_select(p, format!("preferences-item-layer-{item}"), p.text_item_layer(item), layer,
            move |s, id| s.preferences_text_item_layer(item, id));
        let delete = chrome::button(&p.kit, format!("preferences-text-item-{item}-delete"), "Delete", Weight::Secondary)
            .on_press(move |s: &mut State| s.preferences_text_item_delete(item));
        row().gap(space::ROW_PAD).items_center().flex_wrap().px(space::ROW_PAD).child(input).child(picker).child(delete)
    });
    let add = chrome::button(&p.kit, "preferences-text-item-add", "Add text item", Weight::Secondary)
        .on_press(|s: &mut State| s.preferences_text_item_add());
    col().gap(4.0).children(items).child(row().px(space::ROW_PAD).child(add))
}

fn grid_list(s: &State, p: &Preferences, c: &Colors) -> El {
    let names = p.grid_names(PAGES[p.page].file);
    let selected = p.current_grid();
    let count = names.len();
    let items = names.into_iter().enumerate().map(|(index, name)| {
        let on = index == selected;
        row()
            .key(format!("preferences-grid-{index}"))
            .h(ROW_H).px(space::ROW_PAD).items_center().gap(space::ROW_PAD)
            .radius(radius::ROW).fill(if on { c.active } else { Color::TRANSPARENT })
            .press(c.pressed).cursor(Cursor::Pointer)
            .focusable(true).role("option").checked(on).label(&name)
            .child(text(&name).font(if on { ty::LABEL_STRONG } else { ty::FIGURE }).color(c.ink)
                .grow(1.0).min_w(0.0).truncate().help_when_truncated(name))
            .children(on.then(|| text("Current").font(ty::LABEL_STRONG).color(c.ink)))
            .on_press(move |s: &mut State| s.grid_list_select(index))
    });
    let button = |key: &str, label: &str, enabled, press: fn(&mut State)| {
        let button = chrome::button_if(&p.kit, format!("preferences-grid-{key}"), label, Weight::Secondary, enabled);
        if enabled { button.on_press(press) } else { button }
    };
    let adding = p.grid_form.as_ref().is_some_and(|form| form.editing.is_none());
    let actions = row().gap(6.0).px(space::ROW_PAD).flex_wrap()
        .child(button("add", "Add", !adding, State::grid_list_add))
        .child(button("edit", "Edit", count > 0 && p.grid_form.is_none(), State::grid_list_edit))
        .child(button("remove", "Remove", !adding && count > 1, State::grid_list_remove))
        .child(button("up", "Move up", !adding && selected > 0, |s| s.grid_list_move(true)))
        .child(button("down", "Move down", !adding && selected + 1 < count, |s| s.grid_list_move(false)));
    let form = p.grid_form.as_ref().map(|form| grid_form(p, form, c));
    let list = chrome::scrolled(col().key("preferences-grid-list").role("listbox").label("Current grid")
        .px(space::ROW_PAD).max_h(ROW_H * 6.0))
        .child(chrome::glide(List::PreferenceGrids, chrome::hovered(s, List::PreferenceGrids), ROW_H, count, items, c));
    col().gap(4.0).child(if form.is_some() { list.inert() } else { list }).children(form.is_none().then_some(actions)).children(form)
}

fn layer_names(p: &Preferences, c: &Colors) -> El {
    let items = p.layer_name_edits.iter().enumerate().map(|(index, (layer, edit))| {
        let name = layer.name();
        let input = TextInput::new(edit)
            .width(None)
            .label(&name)
            .placeholder(&name)
            .text_style(ty::LABEL)
            .height(28.0)
            .on_edit(move |s: &mut State| &mut s.preferences.as_mut().expect("open").layer_name_edits[index].1)
            .on_change(move |s: &mut State, _| s.layer_name_edited())
            .build(&p.kit)
            .key(format!("preferences-layer-name-{index}"));
        row().h(ROW_H).gap(10.0).px(12.0).items_center()
            .child(text(name).font(ty::LABEL).color(c.ink_muted).w(72.0).shrink())
            .child(input.grow(1.0).min_w(0.0))
    });
    let error = p.layer_name_error.as_ref().map(|message| text(message).font(ty::LABEL).color(c.error).wrap().px(12.0));
    col().gap(4.0).px(space::ROW_PAD)
        .child(text("Names for the user layers. Clear a field to remove its name.").font(ty::LABEL).color(c.ink_muted).wrap())
        .child(chrome::scrolled(col().key("preferences-layer-names").gap(1.0).max_h(320.0)).children(items))
        .children(error)
}

fn grid_form(p: &Preferences, form: &super::grid_list::GridForm, c: &Colors) -> El {
    let input = |edit: &rune::TextEdit, label: &'static str, key: &'static str, on_edit: fn(&mut State) -> &mut rune::TextEdit| {
        let input = TextInput::new(edit).width(Some(FIELD_W)).label(label).height(28.0).on_edit(on_edit);
        let input = if label == "Name" {
            input.text_style(ty::LABEL)
        } else {
            let unit = p.units_of(PAGES[p.page].file).short_name();
            input.text_style(ty::MONO).trailing(text(unit).font(ty::LABEL).color(c.ink_muted))
        };
        input.build(&p.kit).key(key)
    };
    let linked = Checkbox::new(form.linked).on_toggle(|s: &mut State| s.grid_form_linked()).build(&p.kit).key("preferences-grid-linked").label("Linked");
    col()
        .gap(6.0)
        .px(space::ROW_PAD)
        .py(8.0)
        .child(group_label(c, if form.editing.is_some() { "Edit grid" } else { "Add grid" }))
        .child(labelled(c, "Name (optional)", input(&form.name, "Name", "preferences-grid-name", super::grid_list::name_of)))
        .child(labelled(c, "X", input(&form.x, "X", "preferences-grid-x", super::grid_list::x_of)))
        .child(labelled(c, "Y", input(&form.y, "Y", "preferences-grid-y", super::grid_list::y_of).disabled(form.linked)))
        .child(row().gap(8.0).items_center().px(space::ROW_PAD).child(linked).child(text("Linked").font(ty::LABEL).color(c.ink)))
        .children(form.error.as_ref().map(|error| text(error).font(ty::LABEL).color(c.error).wrap().px(space::ROW_PAD)))
}

fn swatch(p: &Preferences, c: &Colors, key: String, label: &str, color: &Color4d, editable: bool, press: impl Fn(&mut State) + Copy + 'static) -> El {
    let hex = if *color == Color4d::UNSPECIFIED { "Default".to_owned() } else { color.to_hex_string() };
    let mut face = color::swatch(color, space::FIELD_H, c).border(1.0, c.ink_muted)
        .key(&key).label(label).help(&hex);
    if editable {
        face = face.role("button").focusable(true).cursor(Cursor::Pointer).on_press(press);
    }
    let choose = chrome::button_if(&p.kit, format!("{key}-choose"), "Choose…", Weight::Secondary, editable)
        .label(format!("Choose {label} color"));
    let choose = if editable { choose.on_press(press) } else { choose };
    row().min_h(ROW_H).px(space::ROW_PAD).gap(space::ROW_PAD).items_center()
        .child(face).child(text(label).font(ty::LABEL).color(c.ink).w(LABEL_W).shrink().wrap())
        .child(text(hex).font(ty::FIGURE).color(c.ink_muted).w(FIELD_W)).child(choose)
        .children((color.a == 0.0 && *color != Color4d::UNSPECIFIED).then(|| text("Transparent").font(ty::LABEL).color(c.ink_muted)))
}

fn colors(p: &Preferences, c: &Colors, file: File, layer: &mut Vec<El>) -> El {
    let footprint = file == File::FootprintEditor;
    let local = matches!(file, File::FootprintEditor | File::Gerbview);
    let classic = local && p.json(file, "appearance.color_theme").and_then(serde_json::Value::as_str) == Some("_builtin_classic");
    let choices = &p.colors.choices;
    let names = choices.iter().map(|choice| choice.name.as_str()).collect::<Vec<_>>();
    let current = choices.iter().find(|choice| {
        if classic {
            choice.palette == crate::theme::LayerPalette::KiCadClassic
        } else if footprint && p.colors.footprint_editable {
            choice.file.as_deref() == Some(crate::shell::layers_panel::colors::USER_FOOTPRINTS)
        } else {
            choice.palette == p.colors.current && choice.file.as_ref().is_none_or(|name| *name == p.colors.current_file)
        }
    });
    let themes = select(p, "preferences-theme".to_owned(), "Color theme", &names, current.map(|choice| choice.name.as_str()))
        .on_choose(|s: &mut State, name, _| {
            let preferences = super::panel(s);
            preferences.select_open = None;
            if let Some(choice) = preferences.colors.choices.iter().find(|choice| choice.name == name).cloned() {
                s.preferences_theme_choice(&choice);
            }
        }).build(&p.kit, layer);
    let preview = row().key("preferences-color-preview").w_full().h(COLOR_PREVIEW_SIZE.1 as f32)
        .justify_center().child(rune::effect(CANVAS_MARK + PREVIEW as u32).w(COLOR_PREVIEW_SIZE.0 as f32).h_full());
    let actions = row().items_center().gap(space::ROW_PAD).flex_wrap().px(space::ROW_PAD)
        .child(themes)
        .child(chrome::button(&p.kit, "preferences-new-theme", "New Theme", Weight::Secondary)
            .on_press(move |s: &mut State| {
                if footprint {
                    s.new_footprint_theme();
                } else {
                    s.new_color_theme();
                    if classic && s.ui.layer_colors == crate::theme::LayerPalette::User && s.ui.user_theme_file == crate::shell::layers_panel::colors::USER {
                        super::panel(s).put(file, "appearance.color_theme", "_builtin_default".into());
                        s.refresh_preference_colors();
                    }
                }
            }))
        .child(chrome::button(&p.kit, "preferences-open-theme-folder", "Open Theme Folder", Weight::Secondary)
            .on_press(State::open_theme_folder));
    let editable = if footprint { p.colors.footprint_editable } else { p.colors.editable && !classic };
    let note = if classic || (footprint && editable) {
        "This editor uses its own theme."
    } else if file == File::Pcbnew {
        "Editors that follow the PCB Editor use this theme."
    } else {
        "This editor follows the PCB Editor. Changing the shared theme updates both editors."
    };
    let mut body = col().gap(4.0).child(actions)
        .child(text(note).font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD))
        .child(preview);
    if file == File::Eeschema {
        let label = "Override individual item colors";
        let check = Checkbox::new(p.colors.override_item_colors).on_toggle(State::toggle_override_item_colors)
            .build(&p.kit).key("preferences-override-item-colors").label(label);
        body = body.child(row().gap(space::ROW_PAD).items_center().px(space::ROW_PAD).min_h(ROW_H)
            .child(check).child(text(label).font(ty::LABEL).color(c.ink)));
    }
    if !editable {
        body = body.child(text("Choose New Theme to edit a copy of these colors.").font(ty::LABEL).color(c.ink_muted).px(space::ROW_PAD));
    }
    let paint = |id: i32, name: &str, color: &Color4d| {
        let key = if footprint { format!("footprint-swatch{id}") } else { crate::shell::layers_panel::colors::swatch_key(id) };
        swatch(p, c, key, name, color, editable, move |s| {
            if footprint { s.press_footprint_swatch(id) } else { s.press_swatch(id) }
        })
    };
    let body = body.child(group_label(c, "Layers and objects"));
    match file {
        File::Eeschema => body.children(p.colors.schematic.iter().map(|(id, name, color)| paint(*id, name, color))),
        File::Gerbview => body.children(p.colors.gerber.iter().map(|(id, name, color)| paint(*id, name, color))),
        File::FootprintEditor => body.children(p.colors.footprint_layers().into_iter().map(|(id, name, color)| paint(id, name, color))),
        _ => body.children(p.colors.layers.iter().map(|(id, name, color)| paint(*id, name, color))),
    }
}

fn preview_block(c: &Colors) -> El {
    let preview = row().key("preferences-color-preview").w_full().h(COLOR_PREVIEW_SIZE.1 as f32).radius(radius::ROW).justify_center().child(rune::effect(CANVAS_MARK + PREVIEW as u32).w(COLOR_PREVIEW_SIZE.0 as f32).h_full());
    col().child(group_label(c, "Preview").mt(10.0)).child(preview)
}

fn swatch_key((page, index): (usize, usize)) -> String {
    format!("preferences-swatch-{page}-{index}")
}

pub fn picker_overlay(s: &State, [width, height]: [f32; 2]) -> Option<El> {
    let picker = s.ui.layer_picker.as_ref()?;
    if !matches!(picker.host, Host::Preference(..) | Host::Layer(_) | Host::FootprintLayer(_)) {
        return None;
    }
    s.preferences.as_ref()?;
    let inset = (width - WIDTH.min(width - 2.0 * space::EDGE)) / 2.0 + 16.0;
    let card = crate::shell::chrome::scrolled(col().key("preferences-picker").max_h(height - space::EDGE * 2.0))
        .child(color::view(picker, &s.theme));
    Some(row().key("preferences-picker-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center().justify_end().pr(inset).modal(true, |s: &mut State| s.ui.layer_picker = None).child(card))
}

fn simulator_gestures(p: &Preferences, c: &Colors) -> El {
    let file = super::pages::File::Eeschema;
    let rows = super::pages::SIM_GESTURES.iter().enumerate().map(|(index, item)| match item {
        Row::Group(title) => group_label(c, title),
        Row::Pick(label, path, options) => {
            let path = *path;
            let current = p.number_of(file, path);
            let choices = |title: &str, range: std::ops::RangeInclusive<i64>| {
                row().items_center().flex_wrap().gap(4.0)
                    .child(text(title).font(ty::LABEL).color(c.ink_muted).w(space::CONTROL * 2.0))
                    .children(options.iter().filter(|(value, _)| range.contains(value)).map(|&(value, name)| {
                        chip(format!("sim-scroll-{index}-{value}"), name.to_owned(), current == value, c)
                            .on_press(move |s: &mut State| super::panel(s).put(file, path, value.into()))
                    }))
            };
            let controls = col().role("radiogroup").label(*label).grow(1.0).min_w(0.0)
                .child(choices("Pan", 0..=3)).child(choices("Zoom", 4..=6));
            labelled(c, label, controls)
        }
        Row::Preset(label, values) => chrome::button(&p.kit, format!("sim-preset-{index}"), label, Weight::Secondary)
            .on_press(move |s: &mut State| s.apply_preset(file, values)),
        _ => unreachable!(),
    });
    col().gap(space::ROW_PAD).children(rows)
}

fn found(s: &State, p: &Preferences, hits: &[(usize, usize)], layer: &mut Vec<El>) -> Vec<El> {
    let c = &s.theme.c;
    if hits.is_empty() {
        let clear = chrome::button(&p.kit, "preferences-search-clear", "Clear search", Weight::Secondary).on_press_tx(|s: &mut State, tx| {
            super::panel(s).filter = rune::TextEdit::new("");
            tx.focus_when_shown("preferences-search", true);
        });
        return vec![col().gap(space::ROW_PAD).items_start().px(space::ROW_PAD).py(8.0)
            .child(text("No setting matches the search.").font(ty::LABEL).color(c.ink_muted))
            .child(clear)];
    }
    let mut rows = Vec::new();
    let mut page = usize::MAX;
    for &at in hits {
        if at.0 != page {
            page = at.0;
            rows.push(group_label(c, &format!("{}: {}", PAGES[page].group, PAGES[page].title)).mt(10.0));
        }
        rows.push(body_row(s, p, at, layer));
    }
    rows
}

fn body(s: &State, p: &Preferences, layer: &mut Vec<El>) -> El {
    let t = &s.theme;
    let mut rows: Vec<El> = match p.matches() {
        Some(hits) => found(s, p, &hits, layer),
        None if PAGES[p.page].title == crate::connect_agents::TITLE => vec![crate::connect_agents::view(s)],
        None => (0..PAGES[p.page].rows.len()).filter(|&index| !super::pages::hidden(&PAGES[p.page].rows[index])).map(|index| body_row(s, p, (p.page, index), layer)).collect(),
    };
    let entry = &PAGES[p.page];
    let searching = !p.filter.text.trim().is_empty();
    if !searching && entry.title == "Mouse and Touchpad" {
        rows.push(simulator_gestures(p, &t.c));
    }
    if !searching && entry.group == "Colors" && entry.file == File::SymbolEditor {
        rows.insert(0, preview_block(&t.c));
    }
    let heading = match p.matches() {
        Some(hits) if searching => format!("Search results · {}", hits.len()),
        _ => page_title(entry),
    };
    let header = parts::header_bar(&t.c, text(heading).font(ty::BODY_STRONG).color(t.c.ink), el());
    col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(header).child(chrome::scrolled(col().key(if searching { "preferences-results".to_owned() } else { format!("preferences-rows-{}", p.page) }).grow(1.0).min_h(0.0).py(8.0).gap(4.0)).children(rows))
}

pub fn view(s: &State, p: &Preferences, window: [f32; 2]) -> El {
    if s.pcm.is_some() && PAGES[p.page].title == "Data Sources" {
        return el();
    }
    let mut layer = Vec::new();
    let nav = tree(s, p, &s.theme.c).h_full();
    let content = row().w_full().h_full().min_h(0.0).child(if p.grid_form.is_some() { nav.inert() } else { nav }).child(body(s, p, &mut layer));
    let spec = dialog_shell::Spec {
        key: "preferences",
        scrim: "preferences-scrim",
        content: "preferences-content",
        width: dialog_shell::Width::Fixed(WIDTH),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, if p.grid_form.is_some() { State::grid_form_cancel } else { State::close_preferences })
    };
    if let Some(form) = &p.grid_form {
        let label = if form.editing.is_some() { "Update grid" } else { "Add grid" };
        let footer = dialog_shell::Footer::Actions {
            summary: None,
            error: false,
            extra: Vec::new(),
            cancel: Some(("Back", State::grid_form_cancel)),
            primary: dialog_shell::Primary::Ready { key: "preferences-grid-form-ok".to_owned(), label: label.to_owned(), press: State::grid_form_ok },
        };
        return dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer);
    }
    let (summary, error) = if !p.invalid.is_empty() {
        (Some(p.invalid_message()), true)
    } else if let Some(failed) = &p.failed {
        (Some(failed.clone()), true)
    } else {
        (p.notice.map(str::to_owned), false)
    };
    let primary = if p.invalid.is_empty() && p.layer_name_error.is_none() {
        dialog_shell::Primary::Ready { key: "preferences-ok".to_owned(), label: "Save preferences".to_owned(), press: State::preferences_ok }
    } else {
        dialog_shell::Primary::Blocked { key: "preferences-ok".to_owned(), label: "Save preferences".to_owned(), reason: p.invalid_message() }
    };
    let editor = p.hotkeys.as_ref().filter(|_| PAGES[p.page].title == "Hotkeys" && p.filter.text.trim().is_empty());
    let footer = dialog_shell::Footer::Actions {
        summary: summary.or_else(|| editor.map(hotkeys::legend)),
        error,
        extra: if !p.invalid.is_empty() {
            vec![dialog_shell::Action::new("preferences-invalid", "Show Field", |s: &mut State, tx| s.preferences_show_invalid(tx))]
        } else if editor.is_some() {
            hotkeys::actions()
        } else {
            Vec::new()
        },
        cancel: Some(("Cancel", State::close_preferences)),
        primary,
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(content), footer).children(layer).on_key(|s: &mut State, ev, tx| {
        if ev.key == Key::Escape && s.preferences.as_ref().is_some_and(|p| p.grid_form.is_some()) {
            s.grid_form_cancel();
            return true;
        }
        let broken = s.preferences.as_ref().is_some_and(|p| !p.invalid.is_empty());
        if ev.key == Key::Enter && broken {
            tx.instant();
            s.preferences_show_invalid(tx);
        }
        ev.key == Key::Enter && broken
    })
}
