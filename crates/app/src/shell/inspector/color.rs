// Port of KiCad 10.0.8 common/dialogs/dialog_color_picker.cpp.

use kelvin_engine::properties::value::Rgba;
use kelvin_engine::settings::color4d::{COLOR_REFS, Color4d, NBCOLORS};
use rune::{Color, Cursor, Drag, El, Key, Phase, TextEdit, Tx, col, color, el, row, spacer, text, text_input};

use super::super::State;
use super::edit::Popup;
use crate::theme::{Colors, radius, space, step, text as ty};

const ALPHA_MAX: f64 = 100.0;
const TABLE_ROW_COUNT: usize = 7;
pub const WIDTH: f32 = 320.0;
const SWATCH: f32 = 20.0;
const FIELD_W: f32 = 52.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Red,
    Green,
    Blue,
    Hue,
    Saturation,
    Value,
    Opacity,
    Hex,
}

impl Channel {
    fn label(self) -> &'static str {
        match self {
            Channel::Red => "Red",
            Channel::Green => "Green",
            Channel::Blue => "Blue",
            Channel::Hue => "Hue",
            Channel::Saturation => "Saturation",
            Channel::Value => "Value",
            Channel::Opacity => "Opacity",
            Channel::Hex => "Hex",
        }
    }

    fn max(self) -> i32 {
        match self {
            Channel::Hue => 359,
            Channel::Opacity => ALPHA_MAX as i32,
            _ => 255,
        }
    }

    fn key(self) -> String {
        format!("picker-{}", self.label().to_lowercase())
    }
}

fn normalize_to_int(value: f64, scale: f64) -> i32 {
    (value * scale + 0.5) as i32
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Inspector,
    Layer(i32),
    FootprintLayer(i32),
    Viewer3d(i32),
    Preference(usize, usize),
    Stackup(usize, usize),
    NetClass(usize, bool),
    Net(i32),
    Class(usize),
}

pub struct Picker {
    pub host: Host,
    previous: Color4d,
    new: Color4d,
    default: Color4d,
    hue: f64,
    sat: f64,
    val: f64,
    fields: [TextEdit; 8],
}

impl Picker {
    pub fn new(previous: Color4d, default: Color4d, host: Host) -> Picker {
        let (hue, sat, mut val) = previous.to_hsv(true);
        if previous == Color4d::UNSPECIFIED {
            val = 1.0;
        }
        let mut picker = Picker { host, new: previous.clone(), previous, default, hue, sat, val, fields: Default::default() };
        picker.set_edit_vals(None, false);
        picker
    }

    pub fn rgba(&self) -> Rgba {
        Rgba { r: self.new.r, g: self.new.g, b: self.new.b, a: self.new.a }
    }

    pub fn color(&self) -> Color4d {
        self.new.clone()
    }

    pub fn field(&mut self, channel: Channel) -> &mut TextEdit {
        &mut self.fields[channel as usize]
    }

    fn show(&mut self, channel: Channel, value: String) {
        let field = &mut self.fields[channel as usize];
        let focused = field.focused;
        *field = TextEdit::new(value);
        field.focused = focused;
    }

    fn set_edit_vals(&mut self, changed: Option<Channel>, check_transparency: bool) {
        if check_transparency && self.new.a == 0.0 {
            self.new.a = 1.0;
        }
        if matches!(changed, Some(Channel::Red | Channel::Green | Channel::Blue)) {
            (self.hue, self.sat, self.val) = self.new.to_hsv(true);
        }
        let shown = [
            (Channel::Red, normalize_to_int(self.new.r, 255.0)),
            (Channel::Green, normalize_to_int(self.new.g, 255.0)),
            (Channel::Blue, normalize_to_int(self.new.b, 255.0)),
            (Channel::Hue, self.hue as i32),
            (Channel::Saturation, (self.sat * 255.0) as i32),
            (Channel::Value, normalize_to_int(self.val, 255.0)),
            (Channel::Opacity, normalize_to_int(self.new.a, ALPHA_MAX)),
        ];
        for (channel, value) in shown {
            if changed != Some(channel) {
                self.show(channel, value.to_string());
            }
        }
        if changed != Some(Channel::Hex) {
            self.show(Channel::Hex, self.new.to_hex_string());
        }
    }

    pub fn edited(&mut self, channel: Channel) {
        let typed = self.fields[channel as usize].text.trim().to_owned();
        if channel == Channel::Hex {
            if self.new.set_from_hex_string(&typed) {
                (self.hue, self.sat, self.val) = self.new.to_hsv(true);
            }
            self.set_edit_vals(Some(Channel::Hex), false);
            return;
        }
        let Ok(position) = typed.parse::<i32>() else { return };
        let position = f64::from(position.clamp(0, channel.max()));
        match channel {
            Channel::Red => self.new.r = position / 255.0,
            Channel::Green => self.new.g = position / 255.0,
            Channel::Blue => self.new.b = position / 255.0,
            Channel::Hue => self.hue = position,
            Channel::Saturation => self.sat = position / 255.0,
            Channel::Value => self.val = position / 255.0,
            Channel::Opacity => self.new.a = position / ALPHA_MAX,
            Channel::Hex => {}
        }
        if matches!(channel, Channel::Hue | Channel::Saturation | Channel::Value) {
            self.new.from_hsv(self.hue, self.sat, self.val);
        }
        self.set_edit_vals(Some(channel), channel != Channel::Opacity);
    }

    fn take(&mut self, color: Color4d) {
        self.new = color;
        (self.hue, self.sat, self.val) = self.new.to_hsv(true);
        self.set_edit_vals(None, false);
    }
}

fn defined_colors() -> impl Iterator<Item = (usize, Color4d)> {
    let columns = NBCOLORS as usize / TABLE_ROW_COUNT;
    (0..TABLE_ROW_COUNT).flat_map(move |grid_row| (0..columns).map(move |grid_col| grid_row + grid_col * TABLE_ROW_COUNT)).map(|ii| {
        let entry = &COLOR_REFS[ii];
        (ii, Color4d::new(f64::from(entry.red) / 255.0, f64::from(entry.green) / 255.0, f64::from(entry.blue) / 255.0, 1.0))
    })
}

fn picker_mut(s: &mut State, host: Host) -> Option<&mut Picker> {
    match host {
        Host::Inspector => match &mut s.ui.inspect.popup {
            Some(Popup::Color(picker)) => Some(picker),
            _ => None,
        },
        Host::Layer(_) | Host::FootprintLayer(_) | Host::Viewer3d(_) | Host::Preference(..) | Host::Stackup(..) | Host::NetClass(..) | Host::Net(_) | Host::Class(_) => s.ui.layer_picker.as_deref_mut(),
    }
}

fn ok(s: &mut State, host: Host, tx: &mut Tx) {
    match host {
        Host::Inspector => s.apply_color(tx),
        Host::Layer(_) => s.apply_layer_color(),
        Host::FootprintLayer(_) => s.apply_footprint_color(),
        Host::Viewer3d(_) => s.apply_viewer3d_color(),
        Host::Preference(..) => s.apply_preference_color(),
        Host::Stackup(..) => s.apply_stackup_color(),
        Host::NetClass(..) => s.apply_netclass_color(),
        Host::Net(_) => s.apply_net_color(),
        Host::Class(_) => s.apply_class_color(),
    }
}

fn cancel(s: &mut State, host: Host, tx: &mut Tx) {
    match host {
        Host::Inspector => s.cancel_edit(tx),
        Host::Layer(_) | Host::FootprintLayer(_) | Host::Viewer3d(_) | Host::Preference(..) | Host::Stackup(..) | Host::NetClass(..) | Host::Net(_) | Host::Class(_) => s.ui.layer_picker = None,
    }
}

fn shown(color: &Color4d) -> Color {
    Color { r: color::srgb_decode(color.r as f32), g: color::srgb_decode(color.g as f32), b: color::srgb_decode(color.b as f32), a: color.a as f32 }
}

pub fn swatch(color: &Color4d, size: f32, c: &Colors) -> El {
    el().size(size, size).radius(radius::KEYCAP).fill(shown(color)).border(0.5, c.edge)
}

fn field(picker: &Picker, channel: Channel, c: &Colors) -> El {
    let host = picker.host;
    let input = text_input(&picker.fields[channel as usize], ty::FIGURE).color(c.ink)
        .key(channel.key())
        .label(channel.label())
        .single_line()
        .px(space::ROW_PAD).h(space::FIELD_H)
        .radius(radius::ROW)
        .fill(c.hover)
        .caret(c.accent, c.accent_wash)
        .on_edit(move |s: &mut State| {
            let open = match host {
                Host::Inspector => match &mut s.ui.inspect.popup {
                    Some(Popup::Color(picker)) => Some(picker),
                    _ => None,
                },
                Host::Layer(_) | Host::FootprintLayer(_) | Host::Viewer3d(_) | Host::Preference(..) | Host::Stackup(..) | Host::NetClass(..) | Host::Net(_) | Host::Class(_) => s.ui.layer_picker.as_deref_mut(),
            };
            match open {
                Some(picker) => picker.field(channel),
                None => &mut s.ui.inspect.field,
            }
        })
        .on_input_change(move |s: &mut State, _| {
            if let Some(picker) = picker_mut(s, host) {
                picker.edited(channel);
            }
        })
        .on_input_key(move |s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                ok(s, host, tx);
                true
            }
            _ => false,
        });
    let input = if channel == Channel::Hex { input.grow(1.0).min_w(0.0) } else { input.w(FIELD_W) };
    let slider = (channel != Channel::Hex).then(|| {
        let max = channel.max();
        let value = picker.fields[channel as usize].text.parse::<i32>().unwrap_or(0).clamp(0, max);
        let width = WIDTH - 2.0 * space::DIALOG_PAD - super::NAME_WIDTH - FIELD_W - 2.0 * space::ROW_PAD;
        let x = width * value as f32 / max as f32;
        el().key(format!("{}-slider", channel.key())).size(width, space::FIELD_H)
            .role("slider").label(channel.label()).range_value(value.into(), 0.0, max.into())
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut State, drag: &mut Drag, _| {
                if drag.phase == Phase::Up && drag.cancelled() { return }
                if let Some(picker) = picker_mut(s, host) {
                    let number = ((drag.x / drag.w).clamp(0.0, 1.0) * max as f32).round() as i32;
                    picker.show(channel, number.to_string());
                    picker.edited(channel);
                }
            })
            .child(el().absolute(0.0, step::S2H).size(width, step::S1).radius(radius::FULL).fill(c.edge))
            .child(el().absolute(0.0, step::S2H).size(x, step::S1).radius(radius::FULL).fill(c.ink_muted))
            .child(el().absolute(x - step::S1H, step::S1H).size(step::S3, step::S3).radius(radius::FULL).fill(c.ink))
    });
    row().gap(space::ROW_PAD).items_center().child(text(channel.label()).font(ty::LABEL).color(c.ink_muted).w(super::NAME_WIDTH)).children(slider).child(input)
}

fn button(label: &str, key: &str, strong: bool, k: &rune_kit::Kit) -> El {
    crate::shell::chrome::button(k, key, label, crate::shell::chrome::Weight::of(strong))
}

pub fn view(picker: &Picker, t: &crate::theme::Theme) -> El {
    let c = &t.c;
    let host = picker.host;
    let preview = |name: &'static str, color: &Color4d| row().grow(1.0).gap(space::ROW_PAD).items_center()
        .child(swatch(color, space::FIELD_H, c)).child(text(name).font(ty::LABEL_STRONG).color(c.ink));
    let previews = row().gap(space::DIALOG_PAD).items_center().child(preview("Current", &picker.previous))
        .child(el().w(1.0).h(space::FIELD_H).fill(c.rule)).child(preview("New", &picker.new));
    let channels = [Channel::Red, Channel::Green, Channel::Blue, Channel::Hue, Channel::Saturation, Channel::Value, Channel::Opacity];
    let channels = col().gap(step::S1).children(channels.into_iter().map(|channel| field(picker, channel, c)));
    let mut grid = Vec::new();
    let columns = NBCOLORS as usize / TABLE_ROW_COUNT;
    let mut cells: Vec<El> = Vec::new();
    for (n, (ii, color)) in defined_colors().enumerate() {
        let picked = color.clone();
        let label = COLOR_REFS[ii].color_name;
        cells.push(
            el().h(SWATCH)
                .grow(1.0)
                .radius(radius::KEYCAP)
                .fill(shown(&color))
                .border(0.5, c.edge)
                .key(format!("defined-{ii}"))
                .cursor(Cursor::Pointer)
                .help(label)
                .focusable(true)
                .role("button")
                .label(label)
                .on_press(move |s: &mut State| {
                    if let Some(picker) = picker_mut(s, host) {
                        picker.take(picked.clone());
                    }
                }),
        );
        if (n + 1) % columns == 0 {
            grid.push(row().gap(crate::theme::step::S1H).children(std::mem::take(&mut cells)));
        }
    }
    let defined = col().gap(step::S1).children(grid);
    let reset = if picker.default == Color4d::UNSPECIFIED { "Clear" } else { "Reset" };
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(button(reset, "picker-reset", false, &t.kit).on_press(move |s: &mut State| {
            if let Some(picker) = picker_mut(s, host) {
                let default = picker.default.clone();
                picker.take(default);
            }
        }))
        .child(spacer())
        .child(button("Cancel", "picker-cancel", false, &t.kit).on_press_tx(move |s: &mut State, tx| cancel(s, host, tx)))
        .child(button("Use color", "picker-ok", true, &t.kit).on_press_tx(move |s: &mut State, tx| ok(s, host, tx)));
    col().key("picker")
        .w(WIDTH)
        .padding(space::DIALOG_PAD)
        .gap(step::S2)
        .fill(c.raised)
        .radius(radius::PANEL)
        .border(0.5, c.edge)
        .shadow(12.0, 32.0, c.shadow)
        .role("region")
        .label("Color Picker")
        .child(previews)
        .child(defined)
        .child(field(picker, Channel::Hex, c))
        .child(channels)
        .child(row().h(0.5).fill(c.rule))
        .child(buttons)
}
