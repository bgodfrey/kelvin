use kelvin_ax::project_run::{Built, Citation, Material};
use rune::{El, col, el, row, spacer, text};

use super::State;
use crate::shell::chrome::{Weight, button};
use crate::shell::datasheet::Document;
use crate::theme::{step, text as ty};

pub(super) fn price(micros: u64) -> String {
    let fraction = format!("{:06}", micros % 1_000_000);
    let places = fraction.trim_end_matches('0').len().max(2);
    format!("{}.{} USD", micros / 1_000_000, &fraction[..places])
}

fn reference(pin: &Citation) -> String {
    match pin.line {
        Some(line) => format!("Page {}, line {line} · {}", pin.page, pin.text),
        None => format!("Page {}, drawing · {}", pin.page, pin.text),
    }
}

fn citation(s: &State, pin: &Citation) -> El {
    let c = &s.theme.c;
    let name = format!("{} · {}", pin.pin, pin.signal);
    let net = pin.net.as_deref().unwrap_or("Unused");
    row().gap(step::S3)
        .child(text(name).font(ty::BODY_MEDIUM).color(c.ink).w(116.0).wrap_anywhere().selectable(true))
        .child(text(crate::shell::net_name::display_net(net)).font(ty::BODY).color(c.ink).min_w(0.0).grow(1.0).wrap_anywhere().selectable(true))
}

fn detail(s: &State, index: usize, part: &Material) -> El {
    let c = &s.theme.c;
    let mut details = col().min_w(0.0).gap(step::S2)
        .child(text(&part.footprint).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true));
    let first = part.citations.first();
    for pin in part.citations.iter().take(24) {
        details = details.child(citation(s, pin));
        if part.drawing.is_none() {
            details = details.child(text(reference(pin)).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true));
        }
    }
    if part.citations.len() > 24 {
        details = details.child(text("See pin-evidence.json in .kelvin/build for the remaining pins.").font(ty::LABEL).color(c.ink).wrap());
    }
    if let (Some(basis), Some(pin)) = (&part.drawing, first) {
        details = details.child(text(reference(pin)).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true))
            .child(text(basis).font(ty::BODY).color(c.ink).wrap_anywhere().selectable(true));
    }
    let date = format!("{} in stock · {}", part.stock, part.observed);
    let mut footer = row().items_center().flex_wrap().gap(step::S2)
        .child(text(date).font(ty::LABEL).color(c.ink).wrap_anywhere().selectable(true))
        .child(spacer());
    if kelvin_engine::parts::plan::catalog::supplier_pdf(&part.datasheet).is_ok() {
        let page = first.map_or(1, |pin| pin.page);
        let url = format!("{}#page={page}", part.datasheet);
        footer = footer.child(button(&s.theme.kit, format!("part-pdf-{index}"), "Datasheet", Weight::Secondary)
            .help("Open the supplier PDF in your browser")
            .on_press(move |s: &mut State| {
                if !rune::is_headless() && !cfg!(test) { s.launch_document(Document::Url(url.clone())); }
            }));
    }
    details.child(footer)
}

fn item(s: &State, index: usize, part: &Material) -> El {
    let c = &s.theme.c;
    let selected = s.agent_bar.jobs.audit.as_ref().and_then(|audit| audit.selected) == Some(index);
    let label = if selected { "Hide pins" } else { "Pins" };
    let count = format!("{} needed · {} each · {}", part.needed, price(part.unit_usd_micros), part.code);
    let heading = format!("{}   {}", part.references.join(", "), part.mpn);
    col().key(format!("part-row-{index}")).gap(step::S2).min_w(0.0)
        .child(el().h(1.0).fill(c.rule))
        .child(row().items_center().gap(step::S2)
            .child(col().grow(1.0).min_w(0.0).gap(step::HALF)
                .child(text(heading).font(ty::BODY_MEDIUM).color(c.ink).wrap_anywhere().selectable(true))
                .child(text(count).font(ty::LABEL).color(c.ink_muted).wrap_anywhere().selectable(true)))
            .child(button(&s.theme.kit, format!("part-pins-{index}"), label, Weight::Secondary)
                .label(format!("{label} for {}", part.mpn))
                .on_press_tx(move |s: &mut State, tx| {
                    if let Some(audit) = &mut s.agent_bar.jobs.audit { audit.selected = (!selected).then_some(index); }
                    tx.scroll_into_view(format!("part-row-{index}"));
                })))
        .children(selected.then(|| detail(s, index, part)))
}

pub(super) fn list(s: &State, parts: Option<&[Material]>, board: &Built, quantity: u32) -> El {
    let c = &s.theme.c;
    let expanded = s.agent_bar.jobs.audit.as_ref().is_some_and(|audit| audit.parts);
    let caption = if expanded { "Hide parts" } else { "Parts and pins" };
    let status = if board.current_quotes() && parts.is_none() { "Previous quote" }
        else if board.current_quotes() { "Stock checked" }
        else if board.live_quotes { "Prices expired" } else { "Saved prices" };
    let heading = row().items_center().flex_wrap().gap(step::S2)
        .child(text(status).font(ty::BODY_MEDIUM).color(c.ink))
        .child(spacer())
        .children(parts.map(|_| button(&s.theme.kit, "project-parts", caption, Weight::Secondary)
            .on_press_tx(|s: &mut State, tx| {
                if let Some(audit) = &mut s.agent_bar.jobs.audit { audit.parts = !audit.parts; }
                tx.keep_on_screen("project-parts");
            })));
    let mut panel = col().gap(step::S2).min_w(0.0).child(heading);
    if !board.current_quotes() {
        panel = panel.child(text("Check current stock and prices before ordering.").font(ty::BODY).color(c.ink).wrap());
    }
    if expanded && let Some(parts) = parts {
        let cost = price(board.cost_micros.saturating_mul(u64::from(quantity)));
        let note = format!("{cost} for {quantity} boards. Parts only, before assembly and shipping.");
        panel = panel.child(text(note).font(ty::BODY).color(c.ink).wrap_anywhere())
            .children(parts.iter().enumerate().map(|(index, part)| item(s, index, part)));
    }
    panel
}
