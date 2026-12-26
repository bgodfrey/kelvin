use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::import::check::{Difference, FactoryCheck, Kind};
use rune::{Color, Cursor, El, col, el, row, text};

use super::severity_mark;
use super::super::chrome::scrolled;
use super::super::model::Severity;
use super::super::{State, View};
use crate::theme::{Colors, step, text as ty};

const REACH_NM: i32 = 3_000_000;

#[derive(Default)]
pub struct OldFilesTab {
    pub open: bool,
    pub found: Option<FactoryCheck>,
    selected: Option<String>,
}

impl OldFilesTab {
    pub(in crate::shell) fn board_marks(&self) -> Option<Vec<(V2, Severity)>> {
        let found = self.found.as_ref().filter(|_| self.open)?;
        Some(spots(found).map(|difference| (difference.at, Severity::Warning)).collect())
    }
}

fn spots(check: &FactoryCheck) -> impl Iterator<Item = &Difference> {
    check.result.differences.iter().chain(check.result.copper.iter().flat_map(|layer| &layer.shapes))
}

pub(in crate::shell) fn show(s: &mut State, check: FactoryCheck) {
    s.checks.old_files.found = Some(check);
    s.checks.old_files.selected = None;
    open(s);
}

pub(in crate::shell) fn open(s: &mut State) {
    super::datasheets::close(s);
    super::signals::close(s);
    s.set_view(View::Board);
    s.ui.checks_open = true;
    s.checks.old_files.open = true;
    s.show_markers();
}

pub(in crate::shell) fn close(s: &mut State) {
    if std::mem::take(&mut s.checks.old_files.open) {
        s.show_markers();
    }
}

fn select(s: &mut State, key: String, at: V2) {
    s.checks.old_files.selected = Some(key);
    s.set_view(View::Board);
    let reach = V2::new(REACH_NM, REACH_NM);
    s.probe_to(at - reach, at + reach, false);
}

fn group(kind: Kind) -> &'static str {
    match kind {
        Kind::ConnectionLost | Kind::ConnectionAdded => "Connections",
        Kind::HoleMissing | Kind::HoleExtra | Kind::HoleSize | Kind::HolePlating => "Holes",
        Kind::OutlineMissing | Kind::OutlineExtra => "Board edge",
        Kind::CopperMissing => "Missing copper",
        Kind::CopperExtra => "Added copper",
    }
}

fn line(c: &Colors, key: impl Into<String>, words: impl Into<String>) -> El {
    text(words.into()).key(key.into()).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn heading(c: &Colors, words: &str) -> El {
    text(words.to_owned()).key(format!("old-heading-{words}")).font(ty::LABEL_STRONG).color(c.ink).px(step::S4).pt(step::S3).pb(step::S1)
}

fn spot_row(s: &State, c: &Colors, key: String, difference: &Difference) -> El {
    let selected = s.checks.old_files.selected.as_ref() == Some(&key);
    let (at, place) = (difference.at, difference.place());
    let chosen = key.clone();
    row().key(key)
        .px(step::S4)
        .py(step::S2)
        .gap(step::S2)
        .fill(if selected { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{}. At {place}", difference.text))
        .focusable(true)
        .on_press(move |s: &mut State| select(s, chosen.clone(), at))
        .child(el().size(step::S2H, step::S4).center().child(severity_mark(Severity::Warning, c)))
        .child(
            col().gap(step::HALF).min_w(0.0).grow(1.0).shrink()
                .child(text(&difference.text).font(ty::LABEL).color(c.ink).wrap())
                .child(text(place).font(ty::MICRO).color(c.ink_muted)),
        )
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(super) fn page(s: &State, c: &Colors, segments: Option<El>) -> El {
    let Some(check) = s.checks.old_files.found.as_ref() else { return col().children(segments) };
    let mut list: Vec<El> = Vec::new();
    let mut last = "";
    for (index, difference) in check.result.differences.iter().enumerate() {
        if group(difference.kind) != last {
            last = group(difference.kind);
            list.push(heading(c, last));
        }
        list.push(spot_row(s, c, format!("old-spot-{index}"), difference));
    }
    let hidden = check.result.total().saturating_sub(check.result.differences.len());
    if hidden > 0 {
        list.push(line(c, "old-hidden", format!("{hidden} more are not listed.")).px(step::S4).py(step::S1));
    }
    if !check.result.shaped_layers().is_empty() {
        list.push(heading(c, "Copper areas"));
    }
    for layer in check.result.copper.iter().filter(|layer| layer.shape_spots > 0) {
        let total = layer.shape_total();
        list.push(line(c, format!("old-layer-{}", layer.layer), total).px(step::S4).py(step::S1));
        for (index, difference) in layer.shapes.iter().enumerate() {
            list.push(spot_row(s, c, format!("old-shape-{}-{index}", layer.layer), difference));
        }
        if layer.shape_spots > layer.shapes.len() {
            let rest = layer.shape_spots - layer.shapes.len();
            list.push(line(c, format!("old-rest-{}", layer.layer), format!("{rest} smaller spots are not listed.")).px(step::S4).py(step::S1));
        }
    }
    let against = check.old_files.as_ref().map(|path| {
        line(c, "old-against", format!("Compared with {}.", folder_name(path))).help(path.display().to_string()).px(step::S4).py(step::S1)
    });
    col().key("old-files-page")
        .grow(1.0)
        .min_h(0.0)
        .child(col().px(step::S3).pt(step::S3).pb(step::S2).children(segments))
        .child(line(c, "old-summary", check.summary.clone()).color(c.ink).px(step::S4).py(step::S1).role("status"))
        .children(against)
        .child(scrolled(col().key("old-files-list").pb(step::S2).shrink().min_h(0.0).grow(1.0).children(list)))
}
