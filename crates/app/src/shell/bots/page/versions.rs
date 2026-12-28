use kelvin_ax::bots::{Bot, Standing, Version};
use rune::{Color, El, col, row, text};

use super::super::{State, act};
use super::past::ago;
use super::pieces::quiet;
use crate::shell::chrome::{Cut, Weight, button, disclosure};
use crate::theme::{radius, space, step, text as ty};

fn who(s: &State, version: &Version) -> String {
    version.by.as_deref().map_or_else(|| "You".into(), |bot| s.bots.name(bot).to_owned())
}

fn when(version: &Version) -> String {
    if version.at == 0 { "The first one".into() } else { ago(version.at) }
}

fn changed(now: &str, old: &str) -> Vec<bool> {
    let (now, old): (Vec<&str>, Vec<&str>) = (now.split_whitespace().collect(), old.split_whitespace().collect());
    let mut most = vec![vec![0u16; now.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..now.len()).rev() {
            most[i][j] = if old[i] == now[j] { most[i + 1][j + 1] + 1 } else { most[i + 1][j].max(most[i][j + 1]) };
        }
    }
    let mut marks = vec![true; old.len()];
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < now.len() {
        if old[i] == now[j] {
            marks[i] = false;
            (i, j) = (i + 1, j + 1);
        } else if most[i + 1][j] >= most[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    marks
}

fn shown(s: &State, bot: &Bot, version: &Version) -> El {
    let c = &s.theme.c;
    let mut marks = changed(&bot.instructions, &version.text).into_iter();
    let lines: Vec<El> = version.text.lines().map(|line| {
        row().flex_wrap().gap(step::HALF).min_w(0.0).children(line.split_whitespace().map(|word| {
            let marked = marks.next().unwrap_or_default();
            let word = row().px(step::HAIR).radius(radius::INSET).child(text(word).font(ty::BODY).color(c.ink).wrap_anywhere());
            if marked { word.fill(c.accent_wash) } else { word }
        }))
    }).collect();
    let (id, key, instructions) = (bot.id.clone(), version.key.clone(), version.text.clone());
    col().key("page-version-text").gap(step::S3).padding(step::S3).radius(radius::CONTROL).fill(c.well).min_w(0.0)
        .child(col().gap(step::HALF).min_w(0.0).role("group").label(version.text.clone()).children(lines))
        .child(row().child(button(&s.theme.kit, "page-use-version", "Use this one", Weight::Secondary)
            .on_press(move |s: &mut State| {
                s.bots.page.version = None;
                act::use_version(s, &id, &key, instructions.clone());
            })))
}

pub(super) fn view(s: &State, bot: &Bot) -> Option<El> {
    let c = &s.theme.c;
    let versions = s.bots.store.versions.get(&bot.id)?;
    let earlier: Vec<(usize, &Version)> = versions.iter().enumerate().rev().filter(|(_, version)| version.text != bot.instructions).collect();
    if earlier.is_empty() {
        return None;
    }
    let open = s.bots.page.earlier;
    let toggle = quiet(s, "page-earlier", "Earlier versions").h(space::CONTROL).expanded(open)
        .child(text("Earlier versions").font(ty::LABEL_STRONG).color(c.ink_muted))
        .child(disclosure(c, open))
        .on_press(|s: &mut State| s.bots.page.earlier = !s.bots.page.earlier);
    let rows = open.then(|| col().gap(step::HALF).min_w(0.0).children(earlier.into_iter().map(|(index, version)| {
        let chosen = s.bots.page.version == Some(index);
        let mut about = vec![when(version)];
        if version.at > 0 { about.push(who(s, version)); }
        if !version.because.is_empty() { about.push(version.because.clone()); }
        if version.standing == Standing::Unused { about.push("not used".into()); }
        let about = about.join(" · ");
        let line = quiet(s, format!("page-version-{index}"), about.clone()).h(space::CONTROL).expanded(chosen)
            .fill(if chosen { c.selected_wash } else { Color::TRANSPARENT })
            .child(Cut::Tail.text(about).font(ty::LABEL).color(c.ink).max_lines(1).grow(1.0).min_w(0.0))
            .on_press(move |s: &mut State| s.bots.page.version = if chosen { None } else { Some(index) });
        col().gap(step::S1).min_w(0.0).child(line).children(chosen.then(|| shown(s, bot, version)))
    })));
    Some(col().gap(step::S1).min_w(0.0).child(row().ml(-step::S2).child(toggle)).children(rows))
}
