use kelvin_engine::xray::ThermalOptions;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::Kit;

use super::super::State;
use super::numbers::WARM_C;
use super::panel::{line, plain_button, question};
use super::picture::rounded;
use super::solve::Base;
use crate::theme::{Colors, radius, space, step, text as ty};

pub(super) fn verdict(k: &Kit, c: &Colors, base: &Base) -> El {
    let Some(spot) = base.report.hottest.as_ref() else { return col() };
    let warmest = base.hot.first().filter(|_| spot.celsius >= WARM_C);
    let degrees = rounded(spot.celsius, 0);
    let said = match warmest {
        _ if spot.celsius < WARM_C => format!("Nothing gets warm: by this estimate everything stays within {} \u{b0}C of the room.", (spot.celsius - ThermalOptions::default().ambient_c).ceil().max(1.0)),
        Some(hot) => format!("{} is the warmest: an estimated {degrees} \u{b0}C.", hot.part),
        None => format!("The warmest spot is an estimated {degrees} \u{b0}C."),
    };
    let unjudged = (spot.celsius >= WARM_C).then(|| {
        let whose = warmest.map_or_else(|| "these parts".to_string(), |hot| hot.part.clone());
        format!("Kelvin does not know how warm {whose} may get, so it cannot say whether this is a problem. A datasheet states the highest temperature.")
    });
    let mut body = col().key("xray-verdict").gap(step::S1).label(&said).child(text(said).font(ty::BODY_STRONG).color(c.ink).wrap()).children(unjudged.map(|unjudged| line(unjudged, c))).child(line(conditions(base), c)).child(line("The temperature of the board copper, not inside a chip. Peaks are not heated.".to_string(), c));
    if let Some(doubt) = doubt(base) {
        body = body.child(col().key("xray-heat-doubt").child(line(doubt, c)));
    }
    if let Some(hot) = warmest {
        let area = hot.bounds;
        body = body.child(row().child(plain_button(k, "xray-show-hot", &format!("Show {}", hot.part), move |s| s.xray_show_area(area))));
    }
    body
}

fn conditions(base: &Base) -> String {
    let speed = base.setup.cooling.airflow_m_per_s;
    let sinks = base.setup.parts.iter().filter(|thermal| thermal.heatsink_k_per_w.is_some()).count();
    let air = if speed > 0.0 { format!("air moving at {} m/s", rounded(speed, 2)) } else { "still air".to_string() };
    let sinks = match sinks {
        0 => String::new(),
        1 => ", with 1 heatsink you gave".to_string(),
        many => format!(", with {many} heatsinks you gave"),
    };
    let rough = if speed > 0.0 || !sinks.is_empty() { " Rough: it may be off by about a third." } else { "" };
    format!("Estimated for a 25 \u{b0}C room, {air}{sinks}.{rough}")
}

pub(super) fn cooling(s: &State, k: &Kit, c: &Colors, base: &Base) -> El {
    let speed = base.setup.cooling.airflow_m_per_s;
    let asked = format!("Air speed past the board (now {} m/s)", rounded(speed, 2));
    let mut body = col().key("xray-cooling").gap(step::S2).px(step::S4).py(step::S3).child(question(s, k, c, asked, "airflow".to_string(), "airflow-source".to_string(), "", "m/s", |s| s.answer_airflow()));
    body = body.child(line("Taken as even flow along the longer side of both faces. 0 is still air.".to_string(), c));
    if let Some(refused) = &s.xray.refused {
        body = body.child(text(refused).font(ty::LABEL).color(c.error).wrap().role("alert"));
    }
    body
}

fn part_form(s: &State, k: &Kit, c: &Colors, base: &Base, part: &str) -> El {
    let given = base.setup.parts.iter().find(|thermal| thermal.part == part);
    let watts = given.and_then(|thermal| thermal.watts).map_or_else(|| format!("Heat {part} gives off"), |watts| format!("Heat {part} gives off (now {} W)", rounded(watts, 3)));
    let sink = given.and_then(|thermal| thermal.heatsink_k_per_w).map_or_else(|| format!("Heatsink on {part}: thermal resistance"), |k_per_w| format!("Heatsink on {part} (now {} K/W)", rounded(k_per_w, 2)));
    let (watts_part, sink_part, clear) = (part.to_string(), part.to_string(), part.to_string());
    let mut body = col()
        .key("xray-part-heat")
        .gap(step::S2)
        .px(space::ROW_PAD)
        .pb(step::S3)
        .child(question(s, k, c, watts, format!("watts-{part}"), format!("watts-source-{part}"), "", "W", move |s| s.answer_part_watts(&watts_part)))
        .child(question(s, k, c, sink, format!("sink-{part}"), format!("sink-source-{part}"), "", "K/W", move |s| s.answer_heatsink(&sink_part)))
        .child(line("The K/W is from the board under the part to the air: add up the part, the interface and the sink from their datasheets.".to_string(), c));
    if given.is_some() {
        body = body.child(row().child(plain_button(k, "xray-part-clear", &format!("Forget what you gave for {part}"), move |s| s.clear_part(&clear))));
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
    if base.setup.parts.iter().any(|thermal| thermal.part == part && thermal.watts.is_some()) {
        None
    } else if listed(&base.report.heat_left_out) {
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

pub(super) fn rows(s: &State, k: &Kit, c: &Colors, base: &Base) -> El {
    let mut list = col().key("xray-hot-rows").px(step::S2).role("listbox").label("Parts, warmest first");
    for (at, hot) in base.hot.iter().enumerate() {
        let said = format!("about {} \u{b0}C", rounded(hot.celsius, 0));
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
                .on_press({
                    let part = hot.part.clone();
                    move |s: &mut State| s.xray_warm_part(part.clone(), area)
                })
                .child(text(&hot.part).font(ty::LABEL).color(c.ink))
                .children(by.map(|by| text(by).font(ty::LABEL).color(c.ink_muted)))
                .child(el().grow(1.0))
                .child(text(said).font(ty::FIGURE).color(c.ink)),
        );
        if s.xray.warm_part.as_deref() == Some(hot.part.as_str()) {
            list = list.child(part_form(s, k, c, base, &hot.part));
        }
    }
    let title = col().px(step::S4).py(step::S1).gap(step::S1).child(text("Parts, warmest first (estimates)").font(ty::LABEL).color(c.ink).wrap()).child(line("Pick one to give its heat or heatsink.".to_string(), c));
    col().child(title).child(list)
}
