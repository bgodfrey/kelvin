use kelvin_engine::xray::ThermalOptions;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use super::super::State;
use super::numbers::WARM_C;
use super::panel::{line, plain_button};
use super::picture::rounded;
use super::solve::Base;
use crate::theme::{Colors, radius, space, step, text as ty};

pub(super) fn verdict(k: &Kit, c: &Colors, base: &Base) -> El {
    let Some(spot) = base.report.hottest.as_ref() else { return col() };
    let warmest = base.hot.first().filter(|_| spot.celsius >= WARM_C);
    let degrees = rounded(spot.celsius, 0);
    let said = match warmest {
        _ if spot.celsius < WARM_C => format!("Nothing gets warm: everything stays within {} \u{b0}C of the room.", (spot.celsius - ThermalOptions::default().ambient_c).ceil().max(1.0)),
        Some(hot) => format!("{} is the warmest: about {degrees} \u{b0}C.", hot.part),
        None => format!("The warmest spot is about {degrees} \u{b0}C."),
    };
    let unjudged = (spot.celsius >= WARM_C).then(|| {
        let whose = warmest.map_or_else(|| "these parts".to_string(), |hot| hot.part.clone());
        format!("Kelvin does not know how warm {whose} may get, so it cannot say whether this is a problem. A datasheet states the highest temperature.")
    });
    let mut body = col().key("xray-verdict").gap(step::S1).label(said.clone()).child(text(said).font(ty::BODY_STRONG).color(c.ink).wrap()).children(unjudged.map(|unjudged| line(unjudged, c))).child(line("In a 25 \u{b0}C room, in still air.".to_string(), c));
    if let Some(doubt) = doubt(base) {
        body = body.child(col().key("xray-heat-doubt").child(line(doubt, c)));
    }
    if let Some(hot) = warmest {
        let area = hot.bounds;
        body = body.child(row().child(plain_button(k, "xray-show-hot", &format!("Show {}", hot.part), move |s| s.xray_show_area(area))));
    }
    body
}

fn warmest_first(base: &Base, parts: &[String]) -> Vec<String> {
    let mut parts = parts.to_vec();
    parts.sort_by_key(|part| base.hot.iter().position(|hot| hot.part == *part).unwrap_or(usize::MAX));
    parts
}

fn some_of(parts: &[String]) -> String {
    match parts.len() {
        1..=3 => parts.join(", "),
        more => format!("{} and {} more", parts[..3].join(", "), more - 3),
    }
}

fn doubt(base: &Base) -> Option<String> {
    let (over, out) = (&warmest_first(base, &base.report.heat_overstated), &warmest_first(base, &base.report.heat_left_out));
    let cooler = (!over.is_empty()).then(|| format!("{} may be cooler than shown, because {} power on", some_of(over), if over.len() == 1 { "it passes" } else { "they pass" }));
    let warmer = (!out.is_empty()).then(|| format!("{} may be warmer than shown, because {} not counted", some_of(out), if out.len() == 1 { "its current is" } else { "their currents are" }));
    let said: Vec<String> = [cooler, warmer].into_iter().flatten().collect();
    (!said.is_empty()).then(|| format!("{}.", said.join("; ")))
}

fn note_of(base: &Base, part: &str) -> Option<&'static str> {
    let listed = |parts: &[String]| parts.iter().any(|listed| listed == part);
    if listed(&base.report.heat_left_out) {
        Some("own heat not counted")
    } else if listed(&base.report.heat_overstated) {
        Some("may be cooler")
    } else {
        (!heats_itself(base, part)).then_some("warmed by what is near it")
    }
}

fn heats_itself(base: &Base, part: &str) -> bool {
    base.setup.loads.iter().any(|load| load.pin.reference == part && load.amps > 0.0 && load.guessed.is_none()) || base.setup.links.iter().any(|link| link.part == part)
}

pub(super) fn rows(c: &Colors, base: &Base) -> El {
    let mut list = col().key("xray-hot-rows").px(step::S2).role("listbox").label("Parts, warmest first");
    for (at, hot) in base.hot.iter().enumerate() {
        let said = format!("{} \u{b0}C", rounded(hot.celsius, 0));
        let by = note_of(base, &hot.part);
        let area = hot.bounds;
        list = list.child(
            row()
                .key(format!("xray-hot-{at}"))
                .h(space::ROW_H)
                .px(space::ROW_PAD)
                .gap(step::S2)
                .items_center()
                .radius(radius::ROW)
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("option")
                .label(format!("{}, {said} {}", hot.part, by.unwrap_or_default()))
                .focusable(true)
                .on_press(move |s: &mut State| s.xray_show_area(area))
                .child(text(hot.part.clone()).font(ty::LABEL).color(c.ink))
                .children(by.map(|by| text(by).font(ty::LABEL).color(c.ink_muted)))
                .child(el().grow(1.0))
                .child(text(said).font(ty::FIGURE).color(c.ink)),
        );
    }
    let title = row().h(space::FIELD_H).px(step::S4).items_center().child(text("Parts, warmest first").font(ty::LABEL).color(c.ink));
    col().child(title).child(list)
}
