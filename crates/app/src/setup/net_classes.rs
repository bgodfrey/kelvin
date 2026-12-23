// Port of KiCad 10.0.8 common/dialogs/panel_setup_netclasses.cpp: the class grid as a list and the fields of the
// selected class, the columns that each editor shows by default, and the pattern assignments.

use kelvin_engine::core::setup::{LINE_STYLES, NetClassRow, check_net_classes};
use kelvin_engine::libeval::units::EdaUnits;
use crate::shell::inspector::color::{self, Host, Picker};
use kelvin_engine::pcb::length_delay::tuning_profiles::read_tuning_profiles;
use kelvin_engine::settings::color4d::Color4d;
use rune::{Color, Cursor, El, TextEdit, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Combobox, ComboboxOption, ComboboxState, IconButton, IconButtonVariant, Kit, Select, SelectAppearance, TextInput, glyphs};
use serde_json::{Value, json};

use super::fields::{INPUT_W, Length, input, unit_input, labelled_at, optional, units_label};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::{State, chrome, icons, parts};
use crate::theme::{Colors, radius, space, srgb, step, text as ty};

const DEFAULT: &str = "Default";
const LIST_W: f32 = 224.0;
const FORM_LABEL_W: f32 = 112.0;
const LENGTHS: [(&str, &str, bool); 10] = [
    ("clearance", "Clearance", true),
    ("track_width", "Track Width", true),
    ("via_diameter", "Via Size", true),
    ("via_drill", "Via Hole", true),
    ("microvia_diameter", "uVia Size", true),
    ("microvia_drill", "uVia Hole", true),
    ("diff_pair_width", "DP Width", true),
    ("diff_pair_gap", "DP Gap", true),
    ("wire_width", "Wire Thickness", false),
    ("bus_width", "Bus Thickness", false),
];

pub struct Class {
    id: usize,
    pub name: TextEdit,
    pub lengths: Vec<Length>,
    pub tuning_profile: TextEdit,
    pub pcb_color: String,
    pub schematic_color: String,
    pub line_style: Option<i64>,
}

pub struct Pattern {
    pub pattern: TextEdit,
    pub netclass: String,
    created: Option<usize>,
    picker: ComboboxState,
}

pub struct Draft {
    pub classes: Vec<Class>,
    pub patterns: Vec<Pattern>,
    pub selected: usize,
    pub schematic: bool,
    saved_colors: Vec<(String, String)>,
    filter: TextEdit,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::NetClasses(d) => d,
        _ => unreachable!("the current page is Net Classes"),
    }
}

const NO_PROFILE: &str = "(none)";

fn tuning_profile_choices(board_profiles: &[String], current: &str) -> Vec<String> {
    let mut choices = vec![NO_PROFILE.to_owned()];
    choices.extend(board_profiles.iter().cloned());
    if !current.is_empty() && !choices.iter().any(|choice| choice == current) {
        choices.push(current.to_owned());
    }
    choices
}

fn length_of(row: &NetClassRow, key: &str) -> Option<i64> {
    match key {
        "clearance" => row.clearance,
        "track_width" => row.track_width,
        "via_diameter" => row.via_diameter,
        "via_drill" => row.via_drill,
        "microvia_diameter" => row.microvia_diameter,
        "microvia_drill" => row.microvia_drill,
        "diff_pair_width" => row.diff_pair_width,
        "diff_pair_gap" => row.diff_pair_gap,
        "wire_width" => row.wire_width,
        _ => row.bus_width,
    }
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec!["Name", "Net class assignments", "Pattern", "Net class"];
        labels.extend(LENGTHS.iter().filter(|entry| entry.2 != self.schematic).map(|entry| entry.1));
        labels.extend(if self.schematic { ["Color", "Line style"] } else { ["PCB color", "Tuning profile"] });
        labels
    }

    pub fn load(value: &Value, units: EdaUnits, schematic: bool) -> Draft {
        let rows: Vec<NetClassRow> = serde_json::from_value(value["classes"].clone()).expect("the setup query writes net class rows");
        let classes = rows
            .iter()
            .enumerate()
            .map(|(id, row)| Class {
                id,
                name: TextEdit::new(&row.name),
                lengths: LENGTHS.iter().map(|(key, _, _)| Length::new(length_of(row, key), units)).collect(),
                tuning_profile: TextEdit::new(&row.tuning_profile),
                pcb_color: row.pcb_color.clone(),
                schematic_color: row.schematic_color.clone(),
                line_style: row.line_style,
            })
            .collect();
        let patterns = value["patterns"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| Pattern {
                pattern: TextEdit::new(p["pattern"].as_str().unwrap_or_default()),
                netclass: p["netclass"].as_str().unwrap_or_default().to_owned(),
                created: None,
                picker: ComboboxState::default(),
            })
            .collect();
        let saved_colors = rows.iter().map(|row| (row.name.clone(), row.schematic_color.clone())).collect();
        Draft { classes, patterns, selected: 0, schematic, saved_colors, filter: TextEdit::default() }
    }

    fn assignment<'a>(&'a self, pattern: &'a Pattern) -> &'a str {
        pattern.created.and_then(|id| self.classes.iter().find(|class| class.id == id))
            .map_or(pattern.netclass.as_str(), |class| class.name.text.trim())
    }

    fn rows(&self, units: EdaUnits) -> Result<Vec<NetClassRow>, (String, String)> {
        let mut rows = Vec::new();
        for (index, class) in self.classes.iter().enumerate() {
            let get = |key: &str| optional(&class.lengths[LENGTHS.iter().position(|(k, _, _)| *k == key).expect("a length column")], units, &format!("classes[{index}].{key}"));
            rows.push(NetClassRow {
                name: class.name.text.trim().to_owned(),
                clearance: get("clearance")?,
                track_width: get("track_width")?,
                via_diameter: get("via_diameter")?,
                via_drill: get("via_drill")?,
                microvia_diameter: get("microvia_diameter")?,
                microvia_drill: get("microvia_drill")?,
                diff_pair_width: get("diff_pair_width")?,
                diff_pair_gap: get("diff_pair_gap")?,
                tuning_profile: class.tuning_profile.text.clone(),
                pcb_color: class.pcb_color.clone(),
                wire_width: get("wire_width")?,
                bus_width: get("bus_width")?,
                schematic_color: class.schematic_color.clone(),
                line_style: class.line_style,
            });
        }
        Ok(rows)
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let rows = self.rows(units)?;
        check_net_classes(&rows, units).map_err(|(row, column, message)| (format!("classes[{row}].{column}"), message))?;
        let patterns: Vec<Value> = self.patterns.iter().map(|p| json!({ "pattern": p.pattern.text, "netclass": self.assignment(p) })).collect();
        Ok(json!({ "classes": rows, "patterns": patterns }))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>) -> El {
        if let Some(picker) = s.ui.layer_picker.as_ref().filter(|picker| matches!(picker.host, Host::NetClass(..))) {
            layer.push(row().key("netclass-picker-scrim").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).items_center().justify_center().modal(true, |s: &mut State| s.ui.layer_picker = None).child(color::view(picker, &s.theme)));
        }
        let selected = fault.and_then(|f| f.field.strip_prefix("classes[")?.split(']').next()?.parse().ok()).unwrap_or(self.selected).min(self.classes.len() - 1);
        col()
            .gap(24.0)
            .child(row().gap(20.0).items_start().child(self.list(s, k, selected)).child(self.form(s, k, fault, units, selected, layer)))
            .child(self.patterns_view(s, k, layer))
    }

    fn list(&self, s: &State, k: &Kit, selected: usize) -> El {
        let c = &s.theme.c;
        let filter = self.filter.text.trim().to_lowercase();
        let matches: Vec<_> = self.classes.iter().enumerate().filter(|(_, class)| class.name.text.to_lowercase().contains(&filter)).collect();
        let visible = matches.iter().any(|(i, _)| *i == selected);
        let first = matches.first().map(|&(i, _)| i);
        let search = TextInput::new(&self.filter)
            .width(None)
            .height(space::ROW_H)
            .leading_icon(&glyphs::SEARCH)
            .label("Search net classes")
            .placeholder("Search net classes")
            .on_edit(|s: &mut State| &mut draft(s).filter)
            .on_change(|_: &mut State, tx| tx.scroll_to_instant("netclass-choices", 0.0, 0.0))
            .on_key(|s: &mut State, event, tx| {
                let d = draft(s);
                if event.key != rune::Key::Escape || d.filter.text.is_empty() || d.filter.preedit().is_some() {
                    return false;
                }
                d.filter.clear();
                tx.scroll_into_view(format!("netclass-{}", d.selected));
                true
            })
            .on_submit(move |s: &mut State, tx| {
                if let Some(i) = first {
                    dialog(s).fault = None;
                    draft(s).selected = i;
                    tx.focus_when_shown(format!("netclass-{i}"), true);
                }
            });
        let search = if self.filter.text.is_empty() {
            search
        } else {
            search.clear_button().on_action(|s: &mut State, tx| {
                let d = draft(s);
                d.filter.clear();
                tx.scroll_into_view(format!("netclass-{}", d.selected));
            })
        };
        let rows = matches.into_iter().map(|(i, class)| {
            let on = i == selected;
            let name = class.name.text.trim();
            let css = if self.schematic { &class.schematic_color } else { &class.pcb_color };
            let label = if name.is_empty() { "Unnamed" } else { name };
            let face = row()
                .key(format!("netclass-{i}"))
                .h(space::ROW_H)
                .px(space::ROW_PAD)
                .gap(space::ROW_PAD)
                .items_center()
                .radius(radius::ROW)
                .hover(if on { c.selected_wash } else { c.hover }).press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("option")
                .focusable(true)
                .checked(on)
                .label(label.to_owned())
                .on_press(move |s: &mut State| {
                    dialog(s).fault = None;
                    draft(s).selected = i;
                })
                .child(swatch(c, color_value(css)))
                .child(text(label.to_owned()).font(if name.is_empty() { ty::LABEL.italic() } else if on { ty::LABEL_STRONG } else { ty::LABEL })
                    .color(if name.is_empty() { c.ink_muted } else { c.ink }).grow(1.0).min_w(0.0).truncate().help_when_truncated(label.to_owned()));
            chrome::row_state(face, c, if on { chrome::RowState::Selected } else { chrome::RowState::Rest })
        });
        let default = selected == self.classes.len() - 1;
        let last_other = self.classes.len().saturating_sub(2);
        let actions = row()
            .gap(2.0)
            .child(
                IconButton::new(&icons::REMOVE)
                    .variant(IconButtonVariant::Ghost)
                    .label("Delete Net Class")
                    .disabled(default)
                    .on_press(move |s: &mut State| {
                        let d = draft(s);
                        let removed = d.classes.remove(selected);
                        for pattern in &mut d.patterns {
                            if pattern.created == Some(removed.id) {
                                pattern.created = None;
                            }
                        }
                        d.selected = selected.min(d.classes.len() - 1);
                    })
                    .build(k),
            )
            .child(spacer())
            .child(
                IconButton::new(&glyphs::CHEVRON_UP)
                    .variant(IconButtonVariant::Ghost)
                    .label("Move Up")
                    .disabled(default || selected == 0)
                    .on_press(move |s: &mut State| {
                        let d = draft(s);
                        d.classes.swap(selected, selected - 1);
                        d.selected = selected - 1;
                    })
                    .build(k),
            )
            .child(
                IconButton::new(&glyphs::CHEVRON_DOWN)
                    .variant(IconButtonVariant::Ghost)
                    .label("Move Down")
                    .disabled(default || selected >= last_other)
                    .on_press(move |s: &mut State| {
                        let d = draft(s);
                        d.classes.swap(selected, selected + 1);
                        d.selected = selected + 1;
                    })
                    .build(k),
            );
        let help = if self.schematic { "Set color to transparent to use KiCad default color." } else { "Set color to transparent to use layer default color." };
        let import = (!self.schematic).then(|| {
            row().child(Button::new("Import colors from schematic").variant(ButtonVariant::Ghost).on_press(|s: &mut State| draft(s).import_colors()).build(k))
        });
        col()
            .key("netclass-list")
            .w(LIST_W)
            .gap(6.0)
            .child(search.build(if self.filter.text.is_empty() { super::hint_kit(s) } else { k }).key("netclass-search"))
            .child(col().key("netclass-choices").max_h(space::ROW_H * 7.0).scroll(rune::ScrollSpec { stick_bottom: false }).scroll_edge_fade(step::S6)
                .children(rows)
                .children(first.is_none().then(|| text("No matching net classes").font(ty::LABEL).color(c.ink_muted).px(space::ROW_PAD).py(step::S1H))))
            .child(Button::new("New net class…").icon(&icons::ADD).variant(ButtonVariant::Neutral)
                .on_press_tx(|s: &mut State, tx| add_class(s, None, tx)).build(k).key("netclass-new"))
            .children(visible.then_some(actions))
            .child(text(help).font(ty::LABEL).color(c.ink_muted).wrap())
            .children(import)
    }

    fn import_colors(&mut self) {
        let last = self.classes.len() - 1;
        for class in &mut self.classes[..last] {
            if let Some((_, color)) = self.saved_colors.iter().find(|(name, _)| *name == class.name.text) {
                class.pcb_color = color.clone();
            }
        }
    }

    fn form(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, selected: usize, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let class = &self.classes[selected];
        let hint = super::hint_kit(s);
        let default = selected == self.classes.len() - 1;
        let unit = units_label(units);
        let invalid = |column: &str| fault.is_some_and(|f| f.field == format!("classes[{selected}].{column}"));
        let name = if default {
            text(DEFAULT).font(ty::BODY).color(c.ink).h(space::ROW_H)
        } else {
            input(k, &class.name, format!("classes[{selected}].name"), invalid("name"), 220.0, move |s: &mut State| &mut draft(s).classes[selected].name)
        };
        let mut rows = vec![field_row(c, "Name", name, None)];
        for (index, (key, label, board)) in LENGTHS.iter().enumerate() {
            if *board == self.schematic {
                continue;
            }
            let field = unit_input(k, &class.lengths[index].edit, format!("classes[{selected}].{key}"), invalid(key), INPUT_W, unit, move |s: &mut State| &mut draft(s).classes[selected].lengths[index].edit);
            rows.push(field_row(c, label, field, None));
        }
        if self.schematic {
            let menu = dialog_menu(s);
            let open = menu == Some("netclass-line-style");
            let current = class.line_style.and_then(|i| LINE_STYLES.get(i as usize)).copied();
            let style = Select::new("netclass-line-style", &LINE_STYLES)
                .appearance(SelectAppearance::Field)
                .width(INPUT_W + 40.0)
                .current(current)
                .placeholder("Default")
                .label("Line Style")
                .open(open)
                .on_toggle(|s: &mut State| toggle_menu(s, "netclass-line-style"))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, choice, _| {
                    dialog(s).menu = None;
                    draft(s).classes[selected].line_style = LINE_STYLES.iter().position(|l| *l == choice).map(|i| i as i64);
                })
                .build(if current.is_none() && !open { hint } else { k }, layer);
            rows.push(field_row(c, "Color", color_field(c, k, &class.schematic_color, selected, true), None));
            rows.push(field_row(c, "Line Style", style, None));
        } else {
            let board_profiles = profile_names(s);
            let choices = tuning_profile_choices(&board_profiles, &class.tuning_profile.text);
            let current = (!class.tuning_profile.text.is_empty()).then_some(class.tuning_profile.text.as_str());
            let open = dialog_menu(s) == Some("netclass-tuning");
            let profile = Select::new("netclass-tuning", &choices)
                .appearance(SelectAppearance::Field)
                .width(220.0)
                .current(current)
                .placeholder(NO_PROFILE)
                .label("Tuning Profile")
                .open(open)
                .on_toggle(|s: &mut State| toggle_menu(s, "netclass-tuning"))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, choice, _| {
                    dialog(s).menu = None;
                    draft(s).classes[selected].tuning_profile = TextEdit::new(if choice == NO_PROFILE { "" } else { choice });
                })
                .build(if current.is_none() && !open { hint } else { k }, layer);
            rows.push(field_row(c, "Tuning Profile", profile, None));
            rows.push(field_row(c, "PCB Color", color_field(c, k, &class.pcb_color, selected, false), None));
        }
        col().key(format!("netclass-form-{selected}")).gap(8.0).grow(1.0).min_w(0.0).children(rows)
    }

    fn patterns_view(&self, s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let hint = super::hint_kit(s);
        let mut options: Vec<_> = self.classes.iter().filter_map(|class| {
            let name = class.name.text.trim();
            (!name.is_empty()).then(|| ComboboxOption::new(format!("class:{name}"), name))
        }).collect();
        let create = options.len();
        options.push(ComboboxOption::new("new", "New net class…"));
        let rows: Vec<El> = self.patterns.iter().enumerate()
            .map(|(i, p)| {
                let query = p.picker.search().text.trim();
                let term = query.to_lowercase();
                let offer = p.picker.is_open() && !term.is_empty() && !options[..create].iter().any(|o| o.label.to_lowercase().contains(&term));
                options[create].detail = if offer { query.to_owned() } else { String::new() };
                let assigned = self.assignment(p);
                let current = format!("class:{assigned}");
                let trigger = Select::new::<&str>(format!("pattern-class-{i}-value"), &[])
                    .appearance(SelectAppearance::Field)
                    .current((!assigned.is_empty()).then_some(assigned))
                    .placeholder("Choose a net class")
                    .open(p.picker.is_open())
                    .label("Net class")
                    .width(LIST_W)
                    .trigger(if assigned.is_empty() { hint } else { k })
                    .help_when_truncated(assigned.to_owned());
                let netclass = Combobox::new(format!("pattern-class-{i}"), &p.picker, &options, move |s: &mut State| &mut draft(s).patterns[i].picker)
                    .width(LIST_W)
                    .trigger(trigger)
                    .current(Some(&current))
                    .search_placeholder("Search net classes")
                    .label("Net class")
                    .on_choose(move |s, id, tx| {
                        if let Some(name) = id.strip_prefix("class:") {
                            let pattern = &mut draft(s).patterns[i];
                            pattern.created = None;
                            pattern.netclass = name.to_owned();
                        } else {
                            add_class(s, Some(i), tx);
                        }
                    })
                    .build(k, layer);
                row()
                    .key(format!("pattern-{i}"))
                    .gap(8.0)
                    .items_center()
                    .child(input(k, &p.pattern, format!("pattern-{i}-text"), false, 300.0, move |s: &mut State| &mut draft(s).patterns[i].pattern))
                    .child(netclass)
                    .child(
                        IconButton::new(&icons::REMOVE)
                            .variant(IconButtonVariant::Ghost)
                            .label("Delete Assignment")
                            .on_press(move |s: &mut State| {
                                draft(s).patterns.remove(i);
                            })
                            .build(k),
                    )
            })
            .collect();
        let empty = rows.is_empty().then(|| text("No pattern assigns a net class.").font(ty::BODY).color(c.ink_muted));
        col()
            .key("netclass-patterns")
            .gap(8.0)
            .child(parts::section_heading(c, "Net class assignments"))
            .children((!rows.is_empty()).then(|| row().gap(space::ROW_PAD)
                .child(text("Pattern").font(ty::LABEL).color(c.ink_muted).w(300.0))
                .child(text("Net class").font(ty::LABEL).color(c.ink_muted))))
            .children(rows)
            .children(empty)
            .child(
                row().child(
                    Button::new("Add Assignment")
                        .icon(&icons::ADD)
                        .variant(ButtonVariant::Ghost)
                        .on_press(|s: &mut State| draft(s).patterns.push(Pattern { pattern: TextEdit::new(""), netclass: DEFAULT.into(), created: None, picker: ComboboxState::default() }))
                        .build(k),
                ),
            )
    }
}

fn add_class(s: &mut State, pattern: Option<usize>, tx: &mut rune::Tx) {
    let setup = dialog(s);
    let units = setup.units;
    setup.fault = None;
    let d = draft(s);
    let query = pattern.map_or(&d.filter, |i| d.patterns[i].picker.search()).text.trim();
    let term = query.to_lowercase();
    let taken = d.classes.iter().any(|class| class.name.text.trim().to_lowercase() == term);
    let mut name = TextEdit::new(if taken { "" } else { query });
    name.set_selection(0, name.text.len());
    let at = d.classes.len() - 1;
    let id = d.classes.iter().map(|class| class.id).max().unwrap_or_default() + 1;
    d.classes.insert(at, Class {
        id,
        name,
        lengths: LENGTHS.iter().map(|_| Length::new(None, units)).collect(),
        tuning_profile: TextEdit::default(),
        pcb_color: String::new(),
        schematic_color: String::new(),
        line_style: None,
    });
    if let Some(i) = pattern {
        d.patterns[i].created = Some(id);
    }
    d.filter.clear();
    d.selected = at;
    let field = format!("classes[{at}].name");
    tx.scroll_into_view(format!("netclass-{at}"));
    tx.scroll_into_view(field.clone());
    tx.focus_when_shown(field, true);
}

fn field_row(c: &Colors, label: &str, field: El, units: Option<&str>) -> El {
    labelled_at(c, label, FORM_LABEL_W, field, units)
}

fn profile_names(s: &State) -> Vec<String> {
    let edited = s.setup.as_ref().and_then(|d| d.pages.iter().find_map(|page| if let Body::Profiles(draft) = &page.body { Some(draft.names()) } else { None }));
    edited.unwrap_or_else(|| s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| read_tuning_profiles(&project.file).into_iter().map(|profile| profile.profile_name).collect()).unwrap_or_default())
}

fn dialog_menu(s: &State) -> Option<&str> {
    s.setup.as_ref().and_then(|d| d.menu.as_deref())
}


fn color_field(c: &Colors, k: &Kit, css: &str, class: usize, schematic: bool) -> El {
    let color = color_value(css);
    let label = if color.is_some() { text(css.to_owned()).font(ty::LABEL).color(c.ink) } else { text("Unspecified").font(ty::LABEL.italic()).color(c.ink_muted) };
    row().gap(space::ROW_PAD).items_center()
        .child(swatch(c, color))
        .child(label)
        .child(Button::new("Choose…").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| s.press_netclass_color(class, schematic)).build(k))
}

impl State {
    pub fn press_netclass_color(&mut self, class: usize, schematic: bool) {
        let d = draft(self);
        let css = if schematic { d.classes[class].schematic_color.clone() } else { d.classes[class].pcb_color.clone() };
        let current = if css.is_empty() { Color4d::UNSPECIFIED } else { Color4d::from_string(&css) };
        self.ui.layer_picker = Some(Box::new(Picker::new(current, Color4d::UNSPECIFIED, Host::NetClass(class, schematic))));
    }

    pub fn apply_netclass_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::NetClass(class, schematic) = picker.host else { return };
        let css = picker.color().to_css_string();
        let class = &mut draft(self).classes[class];
        if schematic { class.schematic_color = css } else { class.pcb_color = css }
    }
}

fn color_value(css: &str) -> Option<Color> {
    let k = Color4d::from_string(css);
    (!css.is_empty() && k.a > 0.0).then(|| srgb([k.r as f32, k.g as f32, k.b as f32]).alpha(k.a as f32))
}

fn swatch(c: &Colors, color: Option<Color>) -> El {
    el().size(step::S3H, step::S3H).radius(radius::MARK).border(0.5, c.edge).fill(color.unwrap_or(Color::TRANSPARENT))
}
