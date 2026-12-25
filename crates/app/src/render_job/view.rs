// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_render_job_base.cpp (the layout of the constructor) in Kelvin's look.

use std::ops::Range;

use rune::{El, col, row, text};
use rune_kit::{Checkbox, Select, SegmentedControl, SelectAppearance, TextInput};

use super::{BACKGROUNDS, ELEVATION, FIELDS, FORMATS, HEIGHT, JPEG_PATH, LIGHTS, PAN, PIVOT, PNG_PATH, QUALITY, ROTATION, RenderJob, RenderQuality, SIDES, TITLE, WIDTH, ZOOM};
use crate::shell::State;
use crate::shell::chrome::group_label;
use crate::shell::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{Colors, space, text as ty};

const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 132.0;
const NUMBER_W: f32 = 68.0;
const COLUMN_W: f32 = 480.0;

fn number(p: &RenderJob, at: usize) -> El {
    let suffix = match at {
        WIDTH | HEIGHT => Some("px"),
        ELEVATION => Some("°"),
        _ if (PIVOT..ROTATION).contains(&at) => Some(p.units.short_name()),
        _ if (ROTATION..LIGHTS).contains(&at) => Some("°"),
        _ => None,
    };
    let input = TextInput::new(&p.fields[at])
        .width(Some(if suffix.is_some() { 96.0 } else { NUMBER_W }))
        .label(FIELDS[at].label)
        .text_style(ty::FIGURE)
        .height(ROW_H + 4.0)
        .invalid(p.error.as_ref().is_some_and(|(failed, _)| *failed == at))
        .on_edit(move |s: &mut State| &mut s.render_job.as_mut().expect("open").fields[at]);
    let input = match suffix {
        Some(unit) => input.trailing(text(unit).font(ty::LABEL).color(p.kit.c.text_muted)),
        None => input,
    };
    input.build(&p.kit)
        .key(format!("render-field-{at}"))
}

fn line(c: &Colors, label: &str, control: El) -> El {
    row().min_h(ROW_H + 8.0).px(space::ROW_PAD).gap(8.0).items_center().child(text(label.to_owned()).font(ty::LABEL).color(c.ink).w(LABEL_W)).child(control)
}

fn field_error(p: &RenderJob, c: &Colors, fields: Range<usize>, line: El) -> El {
    let message = p.error.as_ref().filter(|(at, _)| fields.contains(at)).map(|(_, message)| row().pl(space::ROW_PAD + LABEL_W + 8.0).pb(4.0).child(text(message.clone()).font(ty::MICRO).color(c.error)));
    col().child(line).children(message)
}

fn unit(c: &Colors, label: &'static str) -> El {
    text(label).font(ty::LABEL).color(c.ink_muted)
}

fn triple(p: &RenderJob, c: &Colors, label: &str, first: usize) -> El {
    let axes = ["X", "Y", "Z"].into_iter().enumerate().map(|(i, axis)| {
        row().gap(crate::theme::step::S1).items_center().child(unit(c, axis)).child(number(p, first + i))
    });
    let fields = row().gap(space::ROW_PAD).items_center().children(axes);
    field_error(p, c, first..first + 3, line(c, label, fields))
}

fn check(p: &RenderJob, label: &'static str, key: &'static str, on: bool, toggle: fn(&mut RenderJob)) -> El {
    row().px(space::ROW_PAD).min_h(ROW_H + 2.0).items_center().child(Checkbox::new(on).label(label).on_toggle(move |s: &mut State| s.render_job_set(toggle)).build(&p.kit).key(key))
}

fn names<T>(list: &[(&'static str, T)]) -> Vec<&'static str> {
    list.iter().map(|(name, _)| *name).collect()
}

fn left(p: &RenderJob, c: &Colors, layer: &mut Vec<El>) -> El {
    let output = TextInput::new(&p.output)
        .width(None)
        .label("Output file")
        .invalid(p.output.text.trim().is_empty())
        .text_style(ty::LABEL)
        .height(ROW_H + 4.0)
        .on_edit(|s: &mut State| &mut s.render_job.as_mut().expect("open").output)
        .build(&p.kit)
        .key("render-output");
    let format = SegmentedControl::new(&names(&FORMATS), Some(p.format)).label("Format").width(Some(160.0)).on_pick(|s: &mut State, at, _| s.render_job_set(move |p| {
        if matches!(p.output.text.as_str(), PNG_PATH | JPEG_PATH) {
            p.output.replace_text(if at == 0 { PNG_PATH } else { JPEG_PATH });
        }
        p.format = at;
    })).build(&p.kit).key("render-format");
    let variant = TextInput::new(&p.variant).width(None).label("Design variant").text_style(ty::LABEL).height(space::PRIMARY_H)
        .on_edit(|s: &mut State| &mut s.render_job.as_mut().expect("open").variant).build(&p.kit).key("render-variant");
    let quality = SegmentedControl::new(&names(&QUALITY), QUALITY.iter().position(|(_, q)| *q == p.quality)).label("Quality").fit()
        .on_pick(|s: &mut State, at, _| s.render_job_set(move |p| p.quality = QUALITY[at].1)).build(&p.kit).key("render-quality");
    let dimensions = row().gap(8.0).items_center().child(number(p, WIDTH)).child(text("x").font(ty::LABEL).color(c.ink_muted)).child(number(p, HEIGHT));
    let current = p.presets.get(p.preset).map(String::as_str);
    let preset = Select::new("render-preset", &p.presets)
        .appearance(SelectAppearance::Field)
        .width(240.0)
        .current(current)
        .label("Appearance preset")
        .open(p.preset_menu)
        .on_toggle(|s: &mut State| s.render_job_set(|p| p.preset_menu = !p.preset_menu))
        .on_close(|s: &mut State| s.render_job_set(|p| p.preset_menu = false))
        .on_choose(|s: &mut State, chosen, _| {
            let chosen = chosen.to_owned();
            s.render_job_set(move |p| {
                p.preset = p.presets.iter().position(|name| *name == chosen).unwrap_or(0);
                p.preset_menu = false;
            });
        })
        .build(&p.kit, layer);
    let background = SegmentedControl::new(&names(&BACKGROUNDS), Some(p.background)).label("Background style").fit().on_pick(|s: &mut State, at, _| s.render_job_set(move |p| p.background = at)).build(&p.kit).key("render-background");
    col().w(COLUMN_W)
        .child(line(c, "Output file", output.grow(1.0).min_w(0.0)))
        .child(crate::job_settings::path_hint(c))
        .child(line(c, "Format", format))
        .child(line(c, "Design variant", variant.grow(1.0).min_w(0.0)))
        .child(line(c, "Quality", quality))
        .child(field_error(p, c, WIDTH..HEIGHT + 1, line(c, "Dimensions", dimensions)))
        .child(line(c, "Appearance preset", preset))
        .child(line(c, "Background style", background))
        .child(check(p, "Use board stackup colors", "render-stackup", p.stackup, |p| p.stackup = !p.stackup))
        .child(check(p, "Procedural textures", "render-procedural", p.procedural, |p| {
            p.quality = RenderQuality::JobSettings;
            p.procedural = !p.procedural;
        }))
        .child(check(p, "Add floor", "render-floor", p.floor, |p| {
            if p.quality != RenderQuality::Basic { p.quality = RenderQuality::JobSettings; }
            p.floor = !p.floor;
        }))
        .child(check(p, "Anti-aliasing", "render-anti-alias", p.anti_alias, |p| {
            p.quality = RenderQuality::JobSettings;
            p.anti_alias = !p.anti_alias;
        }))
        .child(check(p, "Ambient occlusion and reflections", "render-post", p.post_process, |p| {
            p.quality = RenderQuality::JobSettings;
            p.post_process = !p.post_process;
        }))
}

fn right(p: &RenderJob, c: &Colors, layer: &mut Vec<El>) -> El {
    let side_names = names(&SIDES);
    let side = Select::new("render-side", &side_names)
        .appearance(SelectAppearance::Field)
        .width(160.0)
        .current(Some(side_names[p.side]))
        .label("Side")
        .open(p.side_menu)
        .on_toggle(|s: &mut State| s.render_job_set(|p| p.side_menu = !p.side_menu))
        .on_close(|s: &mut State| s.render_job_set(|p| p.side_menu = false))
        .on_choose(|s: &mut State, chosen, _| {
            let chosen = chosen.to_owned();
            s.render_job_set(move |p| {
                p.side = SIDES.iter().position(|(name, _)| *name == chosen).unwrap_or(0);
                p.side_menu = false;
            });
        })
        .build(&p.kit, layer);
    let projection = SegmentedControl::new(&["Perspective", "Orthogonal"], Some(usize::from(!p.perspective))).label("Projection").width(Some(220.0)).on_pick(|s: &mut State, at, _| s.render_job_set(move |p| p.perspective = at == 0)).build(&p.kit).key("render-projection");
    col().w(COLUMN_W)
        .child(group_label(c, "View"))
        .child(line(c, "Side", side))
        .child(field_error(p, c, ZOOM..ZOOM + 1, line(c, "Zoom", row().gap(space::ROW_PAD).items_center().child(number(p, ZOOM)).child(unit(c, "1 = fit board")))))
        .child(line(c, "Camera", projection))
        .child(group_label(c, "Positioning"))
        .child(triple(p, c, "Pivot", PIVOT))
        .child(triple(p, c, "Pan", PAN))
        .child(triple(p, c, "Rotation", ROTATION))
        .child(group_label(c, "Light intensity (0–1)"))
        .child(field_error(p, c, LIGHTS..LIGHTS + 1, line(c, "Top", number(p, LIGHTS))))
        .child(field_error(p, c, LIGHTS + 1..LIGHTS + 2, line(c, "Bottom", number(p, LIGHTS + 1))))
        .child(field_error(p, c, LIGHTS + 2..LIGHTS + 3, line(c, "Side", number(p, LIGHTS + 2))))
        .child(field_error(p, c, LIGHTS + 3..LIGHTS + 4, line(c, "Camera", number(p, LIGHTS + 3))))
        .child(group_label(c, "Light position"))
        .child(field_error(p, c, ELEVATION..ELEVATION + 1, line(c, "Side lights elevation", row().gap(8.0).items_center().child(number(p, ELEVATION)))))
}

pub fn view(s: &State, p: &RenderJob, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let width = 2.0 * COLUMN_W + 3.0 * space::ROW_PAD;
    let available = crate::shell::dialog_shell::fit(window, &Width::Fixed(width), space::HEADER_H, space::DIALOG_FOOTER_H).0;
    let body = if available < width { col() } else { row() };
    let body = body.px(space::ROW_PAD).gap(space::ROW_PAD).child(left(p, c, &mut layer)).child(right(p, c, &mut layer));
    let content = col().w_full().child(body);
    let spec = Spec {
        key: "render-job",
        scrim: "render-job-scrim",
        content: "render-job-content",
        width: Width::Fixed(width),
        ..crate::dialogs::sheet_spec(TITLE, State::render_job_close)
    };
    let primary = if p.output.text.trim().is_empty() {
        Primary::Blocked { key: "render-ok".to_owned(), label: "Save render settings".to_owned(), reason: "Enter the output file.".to_owned() }
    } else {
        Primary::Ready { key: "render-ok".to_owned(), label: "Save render settings".to_owned(), press: State::render_job_ok }
    };
    let footer = Footer::Actions {
        summary: None,
        error: p.output.text.trim().is_empty(),
        extra: Vec::new(),
        cancel: Some(("Cancel", State::render_job_close)),
        primary,
    };
    dialog(s, window, spec, Body::Scroll(content), footer).children(layer)
}
