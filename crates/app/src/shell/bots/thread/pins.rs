use kelvin_ax::crew::Note;
use rune::{Cursor, El, Sequence, Tx, el, text};

use super::super::preview::Shot;
use super::super::State;
use super::finished;
use crate::theme::{marks, motion, radius, step, stroke, text as ty};

pub(super) const SIZE: f32 = 20.0;
const TAG: f32 = 18.0;
const RIM: f32 = 2.5;
const HELD_BACK: f32 = 0.35;
const FIRST: f64 = 0.12;
const EACH: f64 = 0.05;

pub(super) fn boxes(shot: &Shot, note: &Note) -> Vec<[f32; 4]> {
    let words = note.text.split(|c: char| !c.is_ascii_alphanumeric()).chain(note.means.split(|c: char| !c.is_ascii_alphanumeric()));
    let mut names: Vec<&str> = words.filter(|word| word.bytes().any(|byte| byte.is_ascii_digit())).collect();
    names.sort_unstable();
    names.dedup();
    names.into_iter().filter_map(|name| shot.spots.get(name).copied()).collect()
}

pub(super) fn badge(s: &State, number: usize, placed: bool) -> El {
    let c = &s.theme.c;
    el().size(SIZE, SIZE).center().radius(radius::FULL).fill(c.raised).border(RIM, if placed { marks::copper() } else { c.edge })
        .child(text(number.to_string()).font(ty::MICRO).color(c.ink)).a11y_hidden()
}

fn frame(s: &State, spot: [f32; 4], [x, y, w, h]: [f32; 4]) -> El {
    let c = &s.theme.c;
    el().absolute(x + spot[0] * w - step::HALF, y + spot[1] * h - step::HALF).size(spot[2] * w + step::S1, spot[3] * h + step::S1)
        .radius(radius::MARK).border(stroke::RING, c.accent).fill(c.accent_wash).a11y_hidden().inert()
}

pub(super) fn named(s: &State, shot: &Shot, parts: &str, area: [f32; 4]) -> Vec<El> {
    let c = &s.theme.c;
    let spots: Vec<(&str, [f32; 4])> = parts.split(' ').filter_map(|part| Some((part, *shot.spots.get(part)?))).collect();
    let labels = spots.iter().map(|&(part, [left, top, ..])| {
        let (x, y) = (area[0] + left * area[2] - step::HALF, area[1] + top * area[3] - step::HALF - TAG);
        el().absolute(x.max(area[0]).round(), y.max(area[1]).round()).h(TAG).px(step::S1).center().radius(radius::MARK).fill(c.raised).border(stroke::HAIRLINE, c.accent)
            .child(text(part).font(ty::MICRO).color(c.ink).max_lines(1)).a11y_hidden().inert()
    });
    spots.iter().map(|&(_, spot)| frame(s, spot, area)).chain(labels).collect()
}

pub(super) struct Mark {
    pub spots: Vec<[f32; 4]>,
    pub words: String,
    pub label: String,
    pub press: Box<dyn Fn(&mut State, &mut Tx)>,
}

pub(super) fn over(s: &State, shot: &Shot, area: [f32; 4]) -> Vec<El> {
    let Some(chat) = s.bots.chat().filter(|_| s.bots.member().is_some_and(|member| finished::applies(s, member))) else { return Vec::new() };
    laid(s, area, chat.crew.decided().enumerate().map(|(index, note)| {
        let words = note.text.clone();
        Mark { spots: boxes(shot, note), words: words.clone(), label: format!("Decision {}, {words}. Change it", index + 1), press: Box::new(move |s, tx| finished::change_this(s, &words, tx)) }
    }))
}

pub(super) fn laid(s: &State, area: [f32; 4], marks: impl Iterator<Item = Mark>) -> Vec<El> {
    let lit = finished::lit(s);
    let [x, y, w, h] = area;
    let mut frames = Vec::new();
    let mut placed: Vec<[f32; 2]> = Vec::new();
    let mut pins = Vec::new();
    for (index, Mark { spots, words, label, press }) in marks.enumerate() {
        let Some(spot) = spots.first() else { continue };
        if lit == Some(index) { frames.extend(spots.iter().map(|&spot| frame(s, spot, area))); }
        let mut at = [x + (spot[0] + spot[2] / 2.0) * w, y + (spot[1] + spot[3] / 2.0) * h];
        while placed.iter().any(|other| (other[0] - at[0]).hypot(other[1] - at[1]) < SIZE) { at[0] += SIZE; }
        placed.push(at);
        pins.push(badge(s, index + 1, true).key(format!("bots-pin-{index}")).absolute((at[0] - SIZE / 2.0).round(), (at[1] - SIZE / 2.0).round())
            .cursor(Cursor::Pointer).role("button").label(label).help(words)
            .opacity(if lit.is_none_or(|lit| lit == index) { 1.0 } else { HELD_BACK })
            .sequence(Sequence::new(motion::LAND).delay(FIRST + EACH * pins.len() as f64))
            .on_hover_change(move |s: &mut State, inside, _| finished::light(s, index, inside))
            .on_press_tx(move |s: &mut State, tx| press(s, tx)));
    }
    frames.extend(pins);
    frames
}
