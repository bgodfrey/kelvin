use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ControlSize, Kit, Progress, TextInput};

use super::super::State;
use super::super::chrome::{Weight, icon_button, scrolled};
use super::super::names::layer_name;
use super::super::net_name::display_net;
use super::ask::supply_question;
use super::picture::rounded;
use super::results::results;
use super::solve::Failure;
use super::supply::has_supply;
use crate::theme::{Colors, kit, radius, space, step, text as ty};

const AMOUNT_W: f32 = 96.0;
const LARGE_BOARD: usize = 600;

pub(super) fn short_net(net: &str) -> String {
    display_net(net.rsplit('/').next().unwrap_or(net))
}

pub(super) fn layer_said(s: &State, canonical: &str) -> String {
    let id = s.xray.base.as_ref().and_then(|base| base.report.dc.layers.iter().find(|field| field.layer == canonical)).map(|field| field.layer_id);
    match (id, s.pcb.as_ref()) {
        (Some(PcbLayerId(id)), Some(pcb)) => layer_name(pcb.board(), PcbLayerId(id)),
        _ => canonical.to_string(),
    }
}

pub(super) fn current(amps: f64) -> String {
    if amps >= 1.0 { format!("{} A", rounded(amps, 2)) } else { format!("{} mA", rounded(amps * 1e3, if amps >= 0.01 { 0 } else { 2 })) }
}

pub(super) fn net_said(s: &State, net: &str) -> String {
    s.pcb.as_ref().map_or_else(|| short_net(net), |pcb| net_named(pcb.board(), net))
}

pub(super) fn net_named(board: &Board, net: &str) -> String {
    let joined = || {
        let code = board.nets.iter().position(|name| name == net)?;
        let parts: Vec<&str> = board.footprints.iter().filter(|footprint| footprint.pads.iter().any(|pad| usize::try_from(pad.net) == Ok(code))).map(|footprint| footprint.reference()).take(3).collect();
        let (last, rest) = parts.split_last()?;
        Some(if rest.is_empty() { format!("the net at {last}") } else { format!("the net joining {} and {last}", rest.join(", ")) })
    };
    net.contains("Net-(").then(joined).flatten().unwrap_or_else(|| short_net(net))
}

pub(super) fn line(said: String, c: &Colors) -> El {
    text(said).font(ty::LABEL).color(c.ink_muted).wrap()
}

pub(super) fn plain_button(k: &Kit, key: &str, label: &str, press: impl Fn(&mut State) + 'static) -> El {
    Button::new(label).variant(Weight::Secondary.variant()).control_size(ControlSize::Regular).on_press(press).build(k).key(key)
}

fn amounts(key: String) -> impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit {
    move |s| s.xray.fields.entry(key.clone()).or_default()
}

pub(super) fn input(s: &State, key: String, label: String, placeholder: &str, width: Option<f32>, enter: impl Fn(&mut State) + 'static, c: &Colors) -> El {
    let empty = TextEdit::default();
    let edit = s.xray.fields.get(&key).unwrap_or(&empty);
    TextInput::new(edit)
        .disabled(s.view_only())
        .width(width)
        .label(label)
        .placeholder(placeholder)
        .text_style(ty::LABEL)
        .height(space::BUTTON_H)
        .on_edit(amounts(key.clone()))
        .on_submit(move |s: &mut State, _: &mut Tx| enter(s))
        .build(&kit(c))
        .key(format!("xray-{key}"))
}

pub(super) fn question(s: &State, k: &Kit, c: &Colors, asked: String, key: String, source_key: String, now: &str, unit: &str, enter: impl Fn(&mut State) + Clone + 'static) -> El {
    let press = enter.clone();
    col()
        .gap(step::S1)
        .child(text(&asked).font(ty::LABEL_STRONG).color(c.ink).wrap())
        .child(
            row()
                .gap(step::S1H)
                .items_center()
                .child(input(s, key.clone(), asked, now, Some(AMOUNT_W), enter.clone(), c))
                .child(text(unit).font(ty::LABEL).color(c.ink))
                .child(el().grow(1.0))
                .child(plain_button(k, &format!("xray-use-{key}"), "Use", press).disabled(s.view_only()).help(if s.view_only() { "Choose Edit to change this value" } else { "Save this value in the project" })),
        )
        .child(input(s, source_key, "Where the number comes from".to_string(), "Where from? (optional)", None, enter, c))
}

pub(super) fn state_line(c: &Colors, mark: El, said: &str) -> El {
    row().key("xray-state").gap(step::S2).items_center().role("status").label(said).child(mark).child(text(said).font(ty::LABEL_STRONG).color(c.ink).wrap().shrink())
}

pub(super) fn hollow(c: &Colors) -> El {
    el().size(8.0, 8.0).border(1.25, c.ink_muted).rotate(std::f32::consts::FRAC_PI_4)
}

pub(super) fn warning(c: &Colors) -> El {
    el().size(7.0, 7.0).radius(radius::MARK).fill(c.warning).rotate(std::f32::consts::FRAC_PI_4)
}

pub(super) fn message(k: &Kit, c: &Colors, title: &str, detail: String, action: Option<(&str, fn(&mut State))>) -> El {
    let mut body = col().key("xray-message").gap(step::S2).px(step::S4).py(step::S4).role("status").child(text(title.to_string()).font(ty::BODY_STRONG).color(c.ink).wrap()).child(line(detail, c));
    if let Some((label, run)) = action {
        body = body.child(row().child(plain_button(k, "xray-message-action", label, run)));
    }
    body
}

pub(super) fn unsure_supplies(s: &State, k: &Kit, c: &Colors) -> Vec<El> {
    let mut out = Vec::new();
    for unsure in s.xray.base.iter().flat_map(|base| &base.setup.questions).filter(|question| !question.net.is_empty()).take(2) {
        let stated = s.pcb.as_ref().zip(s.xray.base.as_ref()).is_some_and(|(pcb, base)| has_supply(pcb.board(), &base.setup, &unsure.net));
        let mut unchecked: Vec<&str> = s.xray.base.iter().flat_map(|base| &base.report.paths).filter(|path| path.net == unsure.net).map(|path| path.part.as_str()).collect();
        unchecked.sort_unstable();
        unchecked.dedup();
        let missed = match unchecked.as_slice() {
            [] => "what it feeds is not checked".to_string(),
            [one] => format!("whether {one} gets enough is not checked"),
            [first, rest @ ..] => format!("whether {first} and {} more get enough is not checked", rest.len()),
        };
        let what = if stated { "the voltage on" } else { "where the power comes from on" };
        let said = format!("X-ray does not know {what} {}, so {missed}.", net_said(s, &unsure.net));
        let answer = if stated { "Give the voltage" } else { "Pick the source" };
        let key = format!("xray-unsure-{}", unsure.net);
        out.push(col().key(&key).gap(step::S2).child(state_line(c, hollow(c), &said)).child(row().child(plain_button(k, &format!("{key}-answer"), answer, |s| s.ask_supply()))));
    }
    out
}

pub(super) fn notices(s: &State, k: &Kit, c: &Colors) -> Vec<El> {
    let mut out = Vec::new();
    if s.xray.stale && s.xray.job.is_none() {
        out.push(
            col()
                .key("xray-stale")
                .gap(step::S2)
                .child(state_line(c, warning(c), "Out of date: the copper changed since this was worked out"))
                .child(row().child(plain_button(k, "xray-again", "Run again", |s| s.run_xray()))),
        );
    }
    if let Some(widening) = &s.xray.widening {
        out.push(col().key("xray-widening").gap(step::S1).child(state_line(c, hollow(c), &format!("Making the tracks to {} wider\u{2026}", widening.part))).child(line("It checks the design rules first, so it can take a while.".to_string(), c)).child(row().child(plain_button(k, "xray-widen-stop", "Stop", |s| s.stop_widening()))));
    }
    if let Some(said) = &s.xray.widened {
        out.push(col().key("xray-widened").child(line(said.clone(), c)));
    }
    if s.xray.unfilled > 0 && !s.xray.stale {
        let said = match s.xray.unfilled {
            1 => "1 copper zone is not filled, so its copper is missing from this picture.".to_string(),
            many => format!("{many} copper zones are not filled, so their copper is missing from this picture."),
        };
        out.push(col().key("xray-unfilled").gap(step::S2).child(state_line(c, warning(c), &said)).child(row().child(plain_button(k, "xray-fill", "Fill zones", |s| {
            s.fill_all_zones();
        }))));
    }
    if let Some(incomplete) = s.xray.base.as_ref().and_then(|base| base.report.incomplete.as_deref()) {
        out.push(state_line(c, warning(c), incomplete));
    }
    if let Some(reason) = s.xray.base.as_ref().and_then(|base| base.rejected.as_ref()) {
        out.push(state_line(c, warning(c), &format!("Your saved numbers no longer fit this board and are not used: {reason}")));
    }
    out
}

fn body(s: &State, k: &Kit, c: &Colors) -> El {
    let large = s.pcb.as_ref().is_some_and(|pcb| pcb.board().footprints.len() > LARGE_BOARD);
    if s.xray.job.is_some() && s.xray.base.is_none() {
        let detail = if large { "This is a large board, so it can take a minute. You can keep working." } else { "You can keep working while it runs." };
        let seconds = (s.ui.now - s.xray.started).max(0.0);
        return col()
            .child(message(k, c, "Following the power through the copper\u{2026}", detail.to_string(), None))
            .child(col().px(step::S4).gap(step::S2).child(Progress::new(None).build(&kit(c))).child(line(format!("{} s so far", rounded(seconds, 0)), c)).child(row().child(plain_button(k, "xray-stop", "Stop", |s| s.stop_xray()))));
    }
    if s.xray.asking.is_some() {
        return supply_question(s, k, c);
    }
    if let Some(Failure::Other(reason)) = &s.xray.failure {
        return message(k, c, "X-ray could not work this out", reason.clone(), Some(("Try again", |s| s.run_xray())));
    }
    if s.xray.base.is_none() && s.xray.stopped {
        return message(k, c, "Stopped", "Nothing was changed.".to_string(), Some(("Run again", |s| s.run_xray())));
    }
    let mut out = col();
    if s.xray.job.is_some() {
        out = out.child(row().px(step::S4).pt(step::S3).gap(step::S2).items_center().child(state_line(c, hollow(c), "Updating\u{2026}")).child(el().grow(1.0)).child(plain_button(k, "xray-stop", "Stop", |s| s.stop_xray())));
    }
    out.child(results(s, k, c))
}

pub(in crate::shell) fn panel(s: &State, width: f32, height: f32) -> El {
    let c = &s.theme.c;
    let k = super::super::checks::panel_kit(c);
    let header = row()
        .key("xray-header")
        .h(space::HEADER_H)
        .pl(step::S4)
        .pr(step::S2)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("X-ray").font(ty::BODY_STRONG).color(c.ink))
        .child(el().grow(1.0))
        .child(icon_button(c, "xray-close".into(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false).label("Close X-ray").help("Close X-ray").on_press(|s: &mut State| s.close_xray()));
    col()
        .key("xray-panel")
        .w(width)
        .h(height)
        .min_w(0.0)
        .child(header)
        .child(scrolled(col().key("xray-body").grow(1.0).min_h(0.0).child(body(s, &k, c))))
}
