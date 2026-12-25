// Port of KiCad 10.0.8 pcbnew/widgets/appearance_controls.cpp (rebuildNets, onNetContextMenu: the net list with its ratsnest toggles, Show All Nets, Hide All Other Nets).

use std::borrow::Cow;
use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::settings::color4d::Color4d;
use rune::{Color, Cursor, El, GrowthSpec, TextEdit, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput, glyphs};

use super::super::State;
use super::super::checks::panel_kit;
use super::super::chrome::{group_label, rows_height, swap, weighted};
use super::super::inspector::color::{Host, Picker};
use super::super::palette::menu::{Menu, Pick, Row};
use super::{WIDTH, choice, disclosure};
use crate::shell::ratsnest::{Mode, NetColorMode};
use crate::theme::{radius, space, text as ty};
use crate::shell::feedback::Kind;

const ROW_H: f32 = space::ROW_H;
const TOOLBAR_H: f32 = 40.0;
const UNCONNECTED: &str = "unconnected-(";
const GROUP_H: f32 = space::ROW_H;
const CHOICE_ROW_H: f32 = space::ROW_H + 4.0;

fn net_display_h(s: &State) -> f32 {
    if s.appearance.net_display_open { space::ROW_H + 2.0 * (space::ROW_H + CHOICE_ROW_H) } else { space::ROW_H }
}

pub fn shown(s: &State) -> Vec<usize> {
    let needle = s.net_filter.text.trim().to_lowercase();
    (0..s.doc.nets.len()).filter(|&at| !s.doc.nets[at].name.is_empty() && (needle.is_empty() || s.doc.nets[at].label().to_lowercase().contains(&needle))).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listed {
    Net(usize),
    Unconnected(usize),
}

fn of_one_pad(s: &State, at: usize) -> bool {
    s.doc.nets[at].name.starts_with(UNCONNECTED)
}

fn named(s: &State) -> impl Iterator<Item = usize> + '_ {
    (0..s.doc.nets.len()).filter(|&at| !s.doc.nets[at].name.is_empty())
}

pub fn listed_len(s: &State) -> usize {
    if !s.net_filter.text.trim().is_empty() {
        return shown(s).len();
    }
    let unconnected = named(s).filter(|&at| of_one_pad(s, at)).count();
    let connected = named(s).count() - unconnected;
    connected + usize::from(unconnected > 0) + if s.appearance.unconnected_open { unconnected } else { 0 }
}

pub fn listed_at(s: &State, position: usize) -> Option<Listed> {
    if !s.net_filter.text.trim().is_empty() {
        return shown(s).get(position).copied().map(Listed::Net);
    }
    if let Some(at) = named(s).filter(|&at| !of_one_pad(s, at)).nth(position) {
        return Some(Listed::Net(at));
    }
    let unconnected = named(s).filter(|&at| of_one_pad(s, at)).count();
    let after = position - (named(s).count() - unconnected);
    match after {
        0 if unconnected > 0 => Some(Listed::Unconnected(unconnected)),
        _ if s.appearance.unconnected_open => named(s).filter(|&at| of_one_pad(s, at)).nth(after - 1).map(Listed::Net),
        _ => None,
    }
}

fn row_key(s: &State, position: usize) -> Cow<'_, str> {
    Cow::Owned(match listed_at(s, position) {
        Some(Listed::Net(at)) => format!("net-row-{}", s.doc.nets[at].code),
        Some(Listed::Unconnected(_)) => "nets-unconnected".to_owned(),
        None => String::new(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetPick {
    SetColor(i32),
    ClearColor(i32),
    Highlight(i32),
    Select(i32),
    ShowAll,
    HideOthers(i32),
}

fn assigned_color(s: &State, name: &str) -> Option<Color4d> {
    let file = &s.engine.as_ref()?.project.as_ref()?.file;
    let css = file.net_settings().net_colors.get(name)?.clone();
    let color = Color4d::from_string(&css);
    (color.a > 0.0).then_some(color)
}

fn swatch(s: &State, key: String, color: Option<Color4d>, help: &'static str) -> El {
    let c = &s.theme.c;
    let face = match color {
        Some(_) => el().size(14.0, 14.0).radius(radius::INSET).border(0.5, c.edge).fill(color.map_or(Color::TRANSPARENT, |color| crate::shell::look::shown_color(&color))),
        None => el().size(4.0, 4.0).radius(radius::FULL).fill(c.ink_muted.alpha(0.45)),
    };
    el().key(key).size(14.0, 14.0).center().cursor(Cursor::Pointer).help(help).child(face)
}

fn net_swatch(s: &State, name: &str, code: i32) -> El {
    swatch(s, format!("net-swatch-{code}"), assigned_color(s, name), "Set the net color").on_press(move |s: &mut State| s.press_net_color(code))
}

fn net_menu(s: &mut State, code: i32, at: [f32; 2]) {
    let Some(name) = s.doc.nets.iter().find(|net| net.code == code).map(|net| net.name.clone()) else { return };
    let item = |label: &str, pick: NetPick, disabled: Option<&'static str>| Row::Item { label: label.to_owned(), keys: Vec::new(), pick: Pick::Net(pick), disabled, checked: None };
    let has_color = assigned_color(s, &name).is_some();
    let rows = vec![
        item("Set Net Color…", NetPick::SetColor(code), None),
        item("Clear Net Color", NetPick::ClearColor(code), (!has_color).then_some("The net has no color.")),
        Row::Separator,
        item("Highlight Net", NetPick::Highlight(code), None),
        item("Select Net Items", NetPick::Select(code), None),
        Row::Separator,
        item("Show All Nets", NetPick::ShowAll, None),
        item("Hide All Other Nets", NetPick::HideOthers(code), None),
    ];
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
}

pub fn pick(s: &mut State, pick: NetPick) {
    match pick {
        NetPick::SetColor(code) => s.press_net_color(code),
        NetPick::ClearColor(code) => s.set_net_color(code, ""),
        NetPick::Highlight(code) => s.set_net(Some(code)),
        NetPick::Select(code) => {
            let ids = super::super::tools::board::items_on_nets(s, &HashSet::from([code]));
            s.set_selection(ids.into_iter().collect());
        }
        NetPick::ShowAll => s.show_all_nets(),
        NetPick::HideOthers(code) => s.hide_nets_except(code),
    }
}

fn net_row(s: &State, position: usize) -> El {
    let c = &s.theme.c;
    let at = match listed_at(s, position) {
        Some(Listed::Net(at)) => at,
        Some(Listed::Unconnected(count)) => {
            return disclosure(s, "nets-unconnected", "Unconnected Pads", Some(count), s.appearance.unconnected_open, |s| s.appearance.unconnected_open = !s.appearance.unconnected_open)
                .help("Nets of one pad that connects to nothing");
        }
        None => return el(),
    };
    let net = &s.doc.nets[at];
    let (name, code) = (net.name.clone(), net.code);
    let visible = !s.appearance.hidden_nets.contains(&net.name);
    let lit = s.net == Some(code);
    let toggle = name.clone();
    row().key(format!("net-row-{code}"))
        .h(ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .help(format!("Jump to {} \u{b7} {} pads", net.label(), net.pads))
        .on_press(move |s: &mut State| s.travel_to_net(code))
        .on_secondary_press(move |s: &mut State, at, _| net_menu(s, code, [at.x, at.y]))
        .child(net_swatch(s, &name, code))
        .child(weighted(&net.label(), ty::LABEL, ty::LABEL_STRONG, lit, if visible { c.ink } else { c.ink_muted }).min_w(0.0).grow(1.0))
        .child(text(net.pads.to_string()).font(ty::MICRO).color(c.ink))
        .child(eye(format!("eye-net-{code}"), visible, &net.label(), c).on_press(move |s: &mut State| s.toggle_net_ratsnest(&toggle)))
}

fn eye(key: String, visible: bool, whose: &str, c: &crate::theme::Colors) -> El {
    el().key(key)
        .size(24.0, 24.0)
        .center()
        .radius(radius::TIP)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .help(format!("Click to {} ratsnest for {whose}", if visible { "hide" } else { "show" }))
        .child(swap(&glyphs::EYE, &glyphs::EYE_OFF, !visible, 16.0, if visible { c.ink_muted } else { c.ink_muted.alpha(0.7) }))
}

fn filter_of(s: &mut State) -> &mut TextEdit {
    &mut s.net_filter
}

pub fn class_names(s: &State) -> Vec<String> {
    classes(s).into_iter().map(|(name, _)| name).collect()
}

fn class_color(s: &State, name: &str) -> Option<Color4d> {
    let file = &s.engine.as_ref()?.project.as_ref()?.file;
    let classes = file.net_settings().classes;
    let css = classes.iter().find(|class| class.name == name)?.pcb_color.clone()?;
    let color = Color4d::from_string(&css);
    (color != Color4d::UNSPECIFIED && color.a > 0.0).then_some(color)
}

fn classes(s: &State) -> Vec<(String, usize)> {
    let mut counts = std::collections::BTreeMap::new();
    for net in s.doc.nets.iter().filter(|net| !net.name.is_empty()) {
        *counts.entry(net.class.clone()).or_insert(0usize) += 1;
    }
    counts.into_iter().collect()
}

fn class_row(s: &State, name: &str, count: usize) -> El {
    let c = &s.theme.c;
    let at = class_names(s).iter().position(|known| known == name).unwrap_or(0);
    let swatch = swatch(s, format!("netclass-swatch-{name}"), class_color(s, name), "Set the net class color").on_press(move |s: &mut State| s.press_class_color(at));
    let visible = !s.appearance.hidden_netclasses.contains(name);
    let toggle = name.to_owned();
    row().key(format!("netclass-row-{name}"))
        .h(ROW_H)
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .help(format!("{count} nets in {name}"))
        .child(swatch)
        .child(weighted(name, ty::LABEL, ty::LABEL_STRONG, false, if visible { c.ink } else { c.ink_muted }).min_w(0.0).grow(1.0))
        .child(text(count.to_string()).font(ty::MICRO).color(c.ink))
        .child(eye(format!("eye-netclass-{name}"), visible, &format!("nets in {name}"), c).on_press(move |s: &mut State| s.toggle_netclass_ratsnest(&toggle)))
}

pub fn pick_net_colors(s: &mut State, index: usize) {
    s.appearance.net_color_mode = NetColorMode::from_index(index as i64);
    s.refresh_net_colors();
}

pub fn pick_ratsnest(s: &mut State, index: usize) {
    if index < 2 {
        s.appearance.ratsnest_mode = if index == 0 { Mode::All } else { Mode::Visible };
    }
    s.set_global_ratsnest(index < 2);
}

fn net_display(s: &State) -> El {
    let c = &s.theme.c;
    let open = s.appearance.net_display_open;
    let header = disclosure(s, "net-display", "Net Display Options", None, open, |s| s.appearance.net_display_open = !s.appearance.net_display_open);
    let label = |key: &'static str, title: &'static str| row().key(key).h(space::ROW_H).px(8.0).items_center().child(text(title).font(ty::LABEL).color(c.ink_muted));
    let colors = match s.appearance.net_color_mode {
        NetColorMode::All => 0,
        NetColorMode::Ratsnest => 1,
        NetColorMode::Off => 2,
    };
    let ratsnest = match (s.ui.pcbnew.pcb_display_ratsnest_global, s.appearance.ratsnest_mode) {
        (false, _) => 2,
        (true, Mode::All) => 0,
        (true, Mode::Visible) => 1,
    };
    col().child(header).children(open.then(|| {
        col().key("net-display-body")
            .child(label("net-colors-label", "Net colors"))
            .child(row().h(CHOICE_ROW_H).px(8.0).child(choice(
                s,
                "net-colors",
                &[("All", "Net and netclass colors are shown on all copper items"), ("Ratsnest", "Net and netclass colors are shown on the ratsnest only"), ("None", "Net and netclass colors are not shown")],
                colors,
                pick_net_colors,
            )))
            .child(label("ratsnest-display-label", "Ratsnest display"))
            .child(row().h(CHOICE_ROW_H).px(8.0).child(choice(
                s,
                "ratsnest-display",
                &[("All", "Show ratsnest lines to items on all layers"), ("Visible", "Show ratsnest lines to items on visible layers"), ("None", "Hide all ratsnest lines")],
                ratsnest,
                pick_ratsnest,
            )))
    }))
}

fn class_height(s: &State) -> f32 {
    classes(s).len().min(3) as f32 * ROW_H
}

fn list_height(s: &State, room: f32) -> f32 {
    let listed = listed_len(s);
    if listed == 0 {
        return ROW_H * 2.0;
    }
    let list_room = room - TOOLBAR_H - class_height(s) - 2.0 * GROUP_H - net_display_h(s) - 8.0;
    rows_height(list_room, ROW_H, listed).max(ROW_H * 3.0)
}

pub fn body_height(s: &State, room: f32) -> f32 {
    TOOLBAR_H + 2.0 * GROUP_H + class_height(s) + list_height(s, room) + net_display_h(s)
}

pub fn body(s: &State, room: f32) -> El {
    let c = &s.theme.c;
    let k = panel_kit(c);
    let listed = listed_len(s);
    let filter = TextInput::new(&s.net_filter).width(None).label("Filter nets").placeholder(" Filter nets").text_style(ty::LABEL).height(28.0).on_edit(filter_of).build(&k).key("net-filter").w_full();
    let link = |key: &'static str, title: &'static str, help: &'static str, press: fn(&mut State)| Button::new(title).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).help(help).on_press(press).build(&k).key(key);
    let hidden = !s.appearance.hidden_nets.is_empty() || !s.appearance.hidden_netclasses.is_empty();
    let heading = group_label(c, s.tr("Nets"))
        .pr(2.0)
        .child(spacer())
        .children(s.net.is_some().then(|| link("nets-hide-others", "Hide Others", "Hide the ratsnest of every other net", State::hide_other_nets)))
        .children(hidden.then(|| link("nets-show-all", "Show All", "Show the ratsnest of every net", State::show_all_nets)));
    let toolbar = col().key("nets-toolbar").h(TOOLBAR_H).px(4.0).pt(4.0).child(filter);
    let classes = classes(s);
    let class_list = crate::shell::chrome::scrolled(col().key("netclasses-list").w(WIDTH - 8.0).h(class_height(s))).children(classes.iter().map(|(name, count)| class_row(s, name, *count)));
    let rows = col().key("nets-rows").growth(GrowthSpec::default()).virtual_rows(listed, ROW_H, row_key, net_row);
    let list = if listed == 0 {
        row().h(ROW_H * 2.0).px(8.0).items_center().child(text(if s.doc.nets.is_empty() { "The board has no nets." } else { "No net matches." }).font(ty::LABEL).color(c.ink_muted)).child(spacer())
    } else {
        crate::shell::chrome::scrolled(col().key("nets-list").w(WIDTH - 8.0).h(list_height(s, room))).child(rows)
    };
    col().child(toolbar).child(group_label(c, s.tr("Net Classes"))).child(class_list).child(heading).child(list).child(net_display(s))
}

impl State {
    pub fn toggle_net_ratsnest(&mut self, name: &str) {
        if !self.appearance.hidden_nets.remove(name) {
            self.appearance.hidden_nets.insert(name.to_owned());
        }
        self.show_appearance();
    }

    pub fn toggle_netclass_ratsnest(&mut self, name: &str) {
        if !self.appearance.hidden_netclasses.remove(name) {
            self.appearance.hidden_netclasses.insert(name.to_owned());
        }
        self.show_appearance();
    }

    pub fn show_all_nets(&mut self) {
        self.appearance.hidden_nets.clear();
        self.appearance.hidden_netclasses.clear();
        self.show_appearance();
    }

    pub fn hide_other_nets(&mut self) {
        let Some(code) = self.net else {
            self.say(Kind::Refusal { near: None }, "Nets", "Select a net first: press its name in the list.");
            return;
        };
        self.hide_nets_except(code);
    }

    pub fn hide_nets_except(&mut self, code: i32) {
        let Some(keep) = self.doc.nets.iter().find(|net| net.code == code).map(|net| net.name.clone()) else { return };
        self.appearance.hidden_nets = self.doc.nets.iter().map(|net| net.name.clone()).filter(|name| !name.is_empty() && *name != keep).collect();
        self.show_appearance();
    }

    pub fn press_net_color(&mut self, code: i32) {
        let Some(name) = self.doc.nets.iter().find(|net| net.code == code).map(|net| net.name.clone()) else { return };
        let current = assigned_color(self, &name).unwrap_or(Color4d::UNSPECIFIED);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, Color4d::UNSPECIFIED, Host::Net(code))));
    }

    pub fn press_class_color(&mut self, at: usize) {
        let Some(name) = class_names(self).get(at).cloned() else { return };
        let current = class_color(self, &name).unwrap_or(Color4d::UNSPECIFIED);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, Color4d::UNSPECIFIED, Host::Class(at))));
    }

    pub fn apply_class_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Class(at) = picker.host else { return };
        let Some(name) = class_names(self).get(at).cloned() else { return };
        let css = picker.color().to_css_string();
        let call = Call { command: "net_classes.merge".into(), args: serde_json::json!({ "classes": [{ "name": name, "pcb_color": css }] }) };
        match self.engine_apply(call) {
            Ok(_) => self.refresh_net_colors(),
            Err(message) => self.say(Kind::Refusal { near: None }, "Net class color", &message),
        }
    }

    pub fn apply_net_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Net(code) = picker.host else { return };
        let css = picker.color().to_css_string();
        self.set_net_color(code, &css);
    }

    pub fn set_net_color(&mut self, code: i32, css: &str) {
        let Some(name) = self.doc.nets.iter().find(|net| net.code == code).map(|net| net.name.clone()) else { return };
        let call = Call { command: "net_color.set".into(), args: serde_json::json!({ "net": name, "color": css }) };
        match self.engine_apply(call) {
            Ok(_) => self.refresh_net_colors(),
            Err(message) => self.say(Kind::Refusal { near: None }, "Net color", &message),
        }
    }
}
