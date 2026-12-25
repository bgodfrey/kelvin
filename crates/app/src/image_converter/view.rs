// Port of KiCad 10.0.8 bitmap2component/bitmap2cmp_panel_base.cpp: the image information, the output size, the options, the output format and the three pictures of the panel in Kelvin's look.

use rune::{Cursor, Drag, El, Key, Phase, SurfaceFit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, RadioGroup, RadioItem, SegmentedControl, Select, SelectAppearance, TextInput};

use super::{Axis, Format, ImageConverter, Tab, TITLE, UNITS};
use crate::shell::State;
use crate::shell::chrome::{Cut, self, Weight, group_label};
use crate::shell::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog, fit};
use crate::theme::{Colors, motion, radius, space, step, text as ty};
use kelvin_engine::bitmap2component::image::{FOOTPRINT_LAYERS, SizeUnit};

const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 780.0;
const SIDE_W: f32 = 340.0;
const NARROW_SIDE_W: f32 = 292.0;
const NARROW_BELOW: f32 = 780.0;
const ROW_H: f32 = space::ROW_H;
const FIELD_W: f32 = 76.0;

fn fact(c: &Colors, name: &'static str, value: String) -> El {
    row().min_h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().child(text(name).font(ty::LABEL).color(c.ink_muted).w(88.0)).child(Cut::Tail.text(value).font(ty::FIGURE).color(c.ink).grow(1.0).min_w(0.0))
}

fn recent(s: &State, p: &ImageConverter, c: &Colors) -> Option<El> {
    if s.image_converter_history.is_empty() {
        return None;
    }
    let rows = s.image_converter_history.iter().enumerate().map(|(at, path)| {
        let name = std::path::Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
        row().key(format!("image-recent-{at}"))
            .h(ROW_H)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(format!("Open {name}"))
            .help(path.clone())
            .motion(motion::FAST)
            .on_press(move |s: &mut State| s.image_converter_recent(at))
            .child(Cut::Middle.text(name).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0))
    });
    let clear = Button::new("Clear list").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut State| s.image_converter_clear_history()).build(&p.kit).key("image-recent-clear");
    Some(col().child(group_label(c, "Recent Images")).children(rows).child(row().px(space::ROW_PAD).py(4.0).child(clear)))
}

fn information(p: &ImageConverter, c: &Colors) -> El {
    let file = p.image.as_ref().and_then(|loaded| loaded.file.file_name()).map_or_else(|| "\u{2014}".to_owned(), |name| name.to_string_lossy().into_owned());
    let (size, ppi, depth) = match &p.image {
        Some(loaded) => (
            format!("{} \u{d7} {} pixels", loaded.image.width, loaded.image.height),
            format!("{} \u{d7} {} PPI", loaded.image.dpi_x, loaded.image.dpi_y),
            format!("{} bits", if loaded.image.has_alpha() { 32 } else { 24 }),
        ),
        None => ("\u{2014}".to_owned(), "\u{2014}".to_owned(), "\u{2014}".to_owned()),
    };
    let load = Button::new("Load Source Image").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(|s: &mut State, tx| s.image_converter_choose_image(tx)).build(&p.kit).key("image-load");
    col().child(group_label(c, "Image Information"))
        .child(match &p.image {
            Some(loaded) => fact(c, "File", file).help(loaded.file.display().to_string()),
            None => fact(c, "File", file),
        })
        .child(fact(c, "Image size", size))
        .child(fact(c, "Image PPI", ppi))
        .child(fact(c, "BPP", depth))
        .child(row().px(space::ROW_PAD).py(6.0).child(load))
}

fn size_field(p: &ImageConverter, axis: Axis) -> El {
    let (edit, key, label) = match axis {
        Axis::X => (&p.size_x, "image-size-x", "Output width"),
        Axis::Y => (&p.size_y, "image-size-y", "Output height"),
    };
    TextInput::new(edit)
        .width(Some(FIELD_W))
        .label(label)
        .text_style(ty::FIGURE)
        .height(ROW_H + 4.0)
        .disabled(p.image.is_none())
        .on_edit(move |s: &mut State| match axis {
            Axis::X => &mut s.image_converter.as_mut().expect("open").size_x,
            Axis::Y => &mut s.image_converter.as_mut().expect("open").size_y,
        })
        .on_change(move |s: &mut State, _| s.image_converter_size_edited(axis))
        .build(&p.kit)
        .key(key)
}

fn output_size(p: &ImageConverter, c: &Colors) -> El {
    let selected = UNITS.iter().position(|(_, unit)| *unit == p.settings.unit);
    let labels: Vec<&str> = UNITS.iter().map(|(name, _)| *name).collect();
    let unit = SegmentedControl::new(&labels, selected).label("Size unit").width(Some(168.0)).on_pick(|s: &mut State, index, _| s.image_converter_unit(index)).build(&p.kit).key("image-unit");
    let lock = Checkbox::new(p.lock).label("Lock height / width ratio").on_toggle(|s: &mut State| s.image_converter_lock()).build(&p.kit).key("image-lock");
    let (x_name, y_name) = if p.settings.unit == SizeUnit::Unscaled { ("X", "Y") } else { ("Width", "Height") };
    col().child(group_label(c, "Output Size"))
        .child(row().px(space::ROW_PAD).py(4.0).child(unit))
        .child(row().min_h(space::CONTROL).px(space::ROW_PAD).gap(space::ROW_PAD).items_center()
            .child(text(x_name).font(ty::LABEL).color(c.ink_muted)).child(size_field(p, Axis::X))
            .child(text(y_name).font(ty::LABEL).color(c.ink_muted)).child(size_field(p, Axis::Y)))
        .child(row().min_h(ROW_H).px(space::ROW_PAD).items_center().child(lock))
        .children(p.size_problem().map(|problem| {
            row().key("image-size-problem").min_h(ROW_H).px(space::ROW_PAD).gap(8.0).items_center().role("status").label(problem.clone())
                .child(el().size(8.0, 8.0).radius(radius::FULL).fill(c.error))
                .child(text(problem).font(ty::LABEL).color(c.error).wrap().min_w(0.0).shrink())
        }))
}

fn slider(p: &ImageConverter, c: &Colors, width: f32) -> El {
    let threshold = p.settings.threshold;
    let fill = width * threshold as f32 / 100.0;
    let value_x = if fill + space::CONTROL + step::S3 > width { fill - space::CONTROL - step::S1 } else { fill + step::S2H };
    el().key("image-threshold")
        .size(width, space::ROW_H)
        .cursor(Cursor::Pointer)
        .role("slider")
        .range_value(f64::from(threshold), 0.0, 100.0)
        .focusable(true)
        .on_key(move |s: &mut State, event, _| {
            let value = match event.key {
                Key::Left | Key::Down => threshold - 1,
                Key::Right | Key::Up => threshold + 1,
                Key::Home => 0,
                Key::End => 100,
                _ => return false,
            };
            s.image_converter_threshold(value);
            true
        })
        .label("Black / white threshold")
        .help(format!("Adjust the level to convert the greyscale picture to a black and white picture \u{b7} {}", p.settings.threshold))
        .on_drag(move |s: &mut State, d: &mut Drag, _| {
            if d.phase == Phase::Up && d.cancelled() {
                return;
            }
            s.image_converter_threshold(((d.x / d.w).clamp(0.0, 1.0) * 100.0).round() as i32);
        })
        .child(el().pin(Some(0.0), Some(space::ROW_H / 2.0 - 2.0), Some(0.0), None).h(4.0).radius(radius::FULL).fill(c.ink.alpha(0.1)))
        .child(el().pin(Some(0.0), Some(space::ROW_H / 2.0 - 2.0), None, None).w(fill).h(4.0).radius(radius::FULL).fill(c.ink_muted).motion(motion::FAST))
        .child(text(threshold.to_string()).font(ty::FIGURE).color(c.ink).fill(c.raised).px(step::S1).pin(Some(value_x), Some(step::S1), None, None).inert())
        .child(el().pin(Some(fill - 5.0), Some(space::ROW_H / 2.0 - 5.0), None, None).size(10.0, 10.0).radius(radius::FULL).fill(c.ink).motion(motion::FAST))
}

fn options(p: &ImageConverter, c: &Colors, width: f32) -> El {
    let reset = Button::new("Reset").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).disabled(p.image.is_none()).on_press(|s: &mut State| s.image_converter_reset()).build(&p.kit).key("image-reset");
    let negative = Checkbox::new(p.settings.negative).label("Negative").on_toggle(|s: &mut State| s.image_converter_negative()).build(&p.kit).key("image-negative");
    col().child(group_label(c, "Options"))
        .child(
            row().min_h(ROW_H + 4.0)
                .px(space::ROW_PAD)
                .gap(8.0)
                .items_center()
                .child(Cut::Tail.text("Black / white threshold").font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0)),
        )
        .child(row().px(space::ROW_PAD).items_center().child(slider(p, c, width)))
        .child(row().min_h(ROW_H + 4.0).px(space::ROW_PAD).gap(8.0).items_center().child(negative).child(el().grow(1.0)).child(reset))
}

fn format_group(p: &ImageConverter, c: &Colors, layer: &mut Vec<El>) -> El {
    let mut group = RadioGroup::new().label("Output format").disabled(p.image.is_none());
    for format in Format::ALL {
        group = group.item(RadioItem::new(format.label(), p.settings.format == format).on_select(move |s: &mut State| s.image_converter_format(format)));
    }
    let names: Vec<&str> = FOOTPRINT_LAYERS.iter().map(|(name, _)| *name).collect();
    let footprint = p.image.is_some() && p.settings.format == Format::Footprint;
    let select = Select::new("image-layer", &names)
        .appearance(SelectAppearance::Field)
        .width(168.0)
        .current(Some(names[p.settings.layer]))
        .label("Layer")
        .disabled(!footprint)
        .open(p.layer_menu && footprint)
        .on_toggle(|s: &mut State| {
            let panel = s.image_converter.as_mut().expect("open");
            panel.layer_menu = !panel.layer_menu;
        })
        .on_close(|s: &mut State| s.image_converter.as_mut().expect("open").layer_menu = false)
        .on_choose(|s: &mut State, chosen, _| {
            if let Some(index) = FOOTPRINT_LAYERS.iter().position(|(name, _)| *name == chosen) {
                s.image_converter_layer(index);
            }
        })
        .build(&p.kit, layer);
    col().child(group_label(c, "Output Format"))
        .child(col().px(space::ROW_PAD).py(4.0).child(group.build(&p.kit)))
        .child(row().min_h(ROW_H + 8.0).px(space::ROW_PAD).gap(8.0).items_center().child(text("Layer").font(ty::LABEL).color(if footprint { c.ink } else { c.ink_muted }).w(48.0)).child(select))
}

fn side(s: &State, p: &ImageConverter, c: &Colors, room: f32, side_w: f32, layer: &mut Vec<El>) -> El {
    let controls = col().child(options(p, c, side_w - 2.0 * space::ROW_PAD)).child(output_size(p, c)).child(format_group(p, c, layer));
    let controls = if p.image.is_some() { controls } else { controls.inert().opacity(motion::DISABLED_OPACITY) };
    let rows = chrome::scrolled(col().key("image-side").h((room / ROW_H).floor() * ROW_H))
        .child(information(p, c))
        .child(controls)
        .children(recent(s, p, c));
    col().w(side_w).h_full().min_h(0.0).border_sides([0.0, 0.5, 0.0, 0.0], c.rule).child(rows)
}

fn picture(p: &ImageConverter, c: &Colors) -> El {
    let frame = col().key("image-drop").grow(1.0).min_h(0.0).mx(16.0).mb(16.0).radius(radius::ROW).fill(c.well).border(0.5, c.edge).clip_rounded(radius::ROW).role("img").label(p.tab.label()).on_drop_files(|s: &mut State, files, _| s.image_converter_drop(files));
    if p.image.is_none() {
        return frame.center().child(text("No image loaded.").font(ty::BODY).color(c.ink)).child(text("Load or drop an image here to set its size and output format.").font(ty::LABEL).color(c.ink_muted));
    }
    frame.child(el().key("image-picture").grow(1.0).min_h(0.0).pixels_fit(&p.pictures[p.tab.index()], SurfaceFit::Fit))
}

fn main_pane(p: &ImageConverter, c: &Colors) -> El {
    let labels = ["Original", "Greyscale", "Black and white"];
    let tabs = SegmentedControl::new(&labels, Some(p.tab.index())).label("Picture").fit().on_pick(|s: &mut State, index, _| s.image_converter_tab(Tab::ALL[index])).build(&p.kit).key("image-tabs");
    let negative = (p.image.is_some() && p.settings.negative && p.tab != Tab::Original).then(|| {
        text("Negative").font(ty::MICRO).color(c.ink).fill(c.active).radius(radius::KEYCAP).px(step::S1H).py(step::HALF)
    });
    let bar = row().h(space::HEADER_H).px(space::DIALOG_PAD).gap(space::ROW_PAD).items_center().child(tabs).children(negative);
    col().grow(1.0).min_w(0.0).min_h(0.0).h_full().child(bar).child(picture(p, c))
}

pub fn view(s: &State, p: &ImageConverter, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let height = HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H;
    let (dialog_w, body_max) = fit(window, &Width::Fixed(WIDTH), space::HEADER_H, space::DIALOG_FOOTER_H);
    let room = body_max.min(height);
    let side_w = if dialog_w < NARROW_BELOW { NARROW_SIDE_W } else { SIDE_W };
    let content = row().w_full().h_full().min_h(0.0).child(side(s, p, c, room, side_w, &mut layer)).child(main_pane(p, c));
    let spec = Spec {
        key: "image-converter",
        scrim: "image-converter-scrim",
        content: "image-converter-content",
        width: Width::Fixed(WIDTH),
        height_hint: Some(height),
        ..crate::dialogs::sheet_spec(TITLE, State::close_image_converter)
    };
    let problem = p.size_problem();
    let (summary, error) = match (&problem, &p.status) {
        (Some(problem), _) => (Some(problem.clone()), true),
        (None, Some((words, error))) => (Some(words.clone()), *error),
        (None, None) => (p.default_file_name(p.settings.format).map(|name| format!("Exports as {name}")), false),
    };
    let footer = Footer::Actions {
        summary,
        error,
        extra: p.image.iter().map(|_| {
            let action = Action::new("image-export-clipboard", "Export to Clipboard", |s: &mut State, tx| s.image_converter_export_clipboard(tx));
            match &problem {
                Some(problem) => action.disabled(problem.clone()),
                None => action,
            }
        }).collect(),
        cancel: Some(("Close", State::close_image_converter)),
        primary: match (&p.image, &problem) {
            (None, _) => Primary::Blocked { key: "image-export-file".to_owned(), label: "Export to File\u{2026}".to_owned(), reason: if p.status.is_some() { String::new() } else { "Load an image first.".to_owned() } },
            (Some(_), Some(problem)) => Primary::Blocked { key: "image-export-file".to_owned(), label: "Export to File\u{2026}".to_owned(), reason: problem.clone() },
            (Some(_), None) => Primary::Built(chrome::button(&s.theme.kit, "image-export-file", "Export to File\u{2026}", Weight::Primary).default_button().on_press_tx(|s: &mut State, tx| s.image_converter_export_file(tx))),
        },
    };
    dialog(s, window, spec, Body::Fill(content), footer).children(layer)
}
