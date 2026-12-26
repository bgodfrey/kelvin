use std::collections::{HashMap, HashSet};

use kelvin_engine::core::Stamp;
use kelvin_engine::core::variant_compare::{Change, Part, What, compare, version_names};
use kelvin_engine::fab::versions::{self, MAIN};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint_hull;
use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Select, SelectAppearance};

use super::chrome::{Weight, button_caps, icon_button, scrolled};
use super::{BOARD, SHEET, State, View, dock};
use crate::theme::{radius, space, step, text as ty};

const MOST_MARKS: usize = 200;
const TAG_W: f32 = 220.0;
const TAG_H: f32 = 18.0;
const TAG_CHARS: usize = 30;

#[derive(Default)]
pub struct VersionsState {
    open: bool,
    from: String,
    to: String,
    names: Vec<String>,
    parts: Vec<Part>,
    board_boxes: HashMap<String, (V2, V2)>,
    warnings: Vec<String>,
    stamp: Option<Stamp>,
    menu_from: bool,
    menu_to: bool,
    checks_were_open: bool,
}

fn tag_words(changes: &[Change]) -> String {
    let Some(first) = changes.first() else { return String::new() };
    let mut words = match &first.what {
        What::Fitted => if first.to == "true" { "fitted" } else { "not fitted" }.to_owned(),
        What::PartsList => if first.to == "true" { "in parts list" } else { "not in parts list" }.to_owned(),
        What::Positions => if first.to == "true" { "in position file" } else { "not in position file" }.to_owned(),
        What::Field(name) if name == "Value" => first.to.clone(),
        What::Field(name) => format!("{name} {}", first.to),
    };
    if words.chars().count() > TAG_CHARS {
        words = words.chars().take(TAG_CHARS - 1).chain(['\u{2026}']).collect();
    }
    if changes.len() > 1 {
        words = format!("{words} +{}", changes.len() - 1);
    }
    words
}

fn not_fitted(part: &Part) -> bool {
    part.changes.iter().any(|change| change.what == What::Fitted && change.to == "false")
}

fn shown_name(name: &str) -> &str {
    if name.is_empty() { MAIN } else { name }
}

fn board_boxes(board: &Board, parts: &[Part]) -> HashMap<String, (V2, V2)> {
    let owners: HashMap<Kiid, &str> = parts.iter().filter_map(|part| Some((*part.footprints.first()?, part.reference.as_str()))).collect();
    board.footprints.iter().filter_map(|footprint| {
        let owner = owners.get(&footprint.uuid)?;
        let hull = footprint_hull::bounding_hull(board, footprint)?;
        let points = hull.coutline(0).cpoints();
        let lo = V2::new(points.iter().map(|p| p.x).min()?, points.iter().map(|p| p.y).min()?);
        let hi = V2::new(points.iter().map(|p| p.x).max()?, points.iter().map(|p| p.y).max()?);
        Some(((*owner).to_owned(), (lo, hi)))
    }).collect()
}

impl State {
    pub(super) fn versions_open(&self) -> bool {
        self.versions.open
    }

    pub(super) fn toggle_versions(&mut self) {
        if self.versions.open {
            return self.close_versions();
        }
        let Some(engine) = self.engine.as_ref() else { return };
        let names = version_names(engine.design());
        let Some(first) = names.first() else {
            self.say(super::feedback::Kind::Refusal { near: None }, "Compare versions", "This design has one version. Add a version in the symbol fields table first.");
            return;
        };
        let current = engine.design().schematic.as_ref().map(|schematic| schematic.variants.get_current_variant().to_owned()).unwrap_or_default();
        let to = if current.is_empty() { first.clone() } else { current };
        self.show_versions(to);
    }

    pub fn show_versions(&mut self, to: String) {
        if !self.versions.open {
            if !matches!(self.ui.view, View::Board | View::Schematic) {
                self.set_view(if self.sheets.is_some() { View::Schematic } else { View::Board });
            }
            self.close_xray();
            self.versions.checks_were_open = dock::checks_open(self);
            if !self.versions.checks_were_open {
                dock::toggle_checks(self);
            }
            self.versions.open = true;
        }
        self.versions.to = to;
        self.versions.stamp = None;
        self.refresh_versions();
    }

    pub fn close_versions(&mut self) {
        if !self.versions.open {
            return;
        }
        let restore = !self.versions.checks_were_open;
        *self.versions = VersionsState::default();
        self.focus_on_items(Vec::new());
        if restore && dock::checks_open(self) {
            dock::toggle_checks(self);
        }
    }

    pub(super) fn versions_yield_to_checks(&mut self) -> bool {
        if !self.versions.open {
            return false;
        }
        self.close_versions();
        dock::checks_open(self)
    }

    pub(super) fn poll_versions(&mut self) -> bool {
        self.versions.open && self.refresh_versions()
    }

    fn refresh_versions(&mut self) -> bool {
        let Some(engine) = self.engine.as_ref() else {
            *self.versions = VersionsState::default();
            return true;
        };
        let stamp = engine.stamp();
        if self.versions.stamp.as_ref() == Some(&stamp) {
            return false;
        }
        let design = engine.design();
        let view = &mut self.versions;
        view.names = version_names(design);
        for name in [&mut view.from, &mut view.to] {
            if !name.is_empty() && !view.names.contains(name) {
                name.clear();
            }
        }
        view.parts = compare(design, &view.from, &view.to).unwrap_or_default();
        view.board_boxes = design.board.as_ref().map(|(_, board)| board_boxes(board, &view.parts)).unwrap_or_default();
        view.warnings = versions::warnings(design);
        view.stamp = Some(stamp);
        true
    }

    fn choose_version(&mut self, from: bool, label: &str) {
        let name = if label == MAIN { String::new() } else { label.to_owned() };
        let view = &mut self.versions;
        (view.menu_from, view.menu_to) = (false, false);
        if from {
            view.from = name;
        } else {
            view.to = name;
        }
        view.stamp = None;
        self.refresh_versions();
    }

    fn show_part(&mut self, reference: &str) {
        let Some(part) = self.versions.parts.iter().find(|part| part.reference == reference).cloned() else { return };
        let on_board = self.ui.view == View::Board && !part.footprints.is_empty() || part.symbols.is_empty();
        if on_board {
            self.set_view(View::Board);
        } else {
            self.set_view(View::Schematic);
            let path = part.symbols[0].2.clone();
            if let Some(sheet) = self.sheets.as_ref().and_then(|sheets| sheets.entries.iter().position(|entry| entry.path == path)) {
                self.go_to_sheet(sheet);
            }
        }
        let ids: Vec<Kiid> = if on_board { part.footprints.clone() } else { part.symbols.iter().map(|symbol| symbol.0).collect() };
        self.focus_on_items(ids);
        if let Some((lo, hi)) = self.part_box(&part) {
            self.focus_on_location([f64::from(lo.x + (hi.x - lo.x) / 2), f64::from(lo.y + (hi.y - lo.y) / 2)]);
        }
    }

    fn part_box(&self, part: &Part) -> Option<(V2, V2)> {
        match self.ui.view {
            View::Board => self.versions.board_boxes.get(&part.reference).copied(),
            View::Schematic => {
                let sheets = self.sheets.as_ref()?;
                let path = &sheets.entries.get(sheets.current)?.path;
                let ids: HashSet<Kiid> = part.symbols.iter().filter(|symbol| &symbol.2 == path).map(|symbol| symbol.0).collect();
                if ids.is_empty() {
                    return None;
                }
                sheets.bounds(&self.canvases[SHEET].scene, &ids)
            }
            _ => None,
        }
    }
}

pub(super) fn overlay(s: &State) -> Vec<El> {
    if !s.versions.open || !matches!(s.ui.view, View::Board | View::Schematic) {
        return Vec::new();
    }
    let c = &s.theme.c;
    let [width, height] = s.canvases[if s.ui.view == View::Board { BOARD } else { SHEET }].viewport().map(|side| side as f32);
    let mut out = Vec::new();
    for part in &s.versions.parts {
        let Some((lo, hi)) = s.part_box(part) else { continue };
        let [x, y, w, h] = super::tools::screen_bounds(s, lo, hi);
        if x + w < 0.0 || y + h < 0.0 || x > width || y > height {
            continue;
        }
        let color = if not_fitted(part) { c.error } else { c.accent };
        let mark = el().key(format!("version-mark-{}", part.reference)).pin(Some(x - step::HALF), Some(y - step::HALF), None, None).size(w + step::S1, h + step::S1).radius(radius::INSET).border(1.5, color).inert();
        out.push(if not_fitted(part) { mark.fill(color.alpha(0.16)) } else { mark });
        let words = tag_words(&part.changes);
        let body = row().h(TAG_H).px(step::S1).items_center().radius(radius::TIP).fill(color).child(text(&words).font(ty::FIGURE).color(c.ground));
        out.push(row().key(format!("version-tag-{}", part.reference)).pin(Some(x + w / 2.0 - TAG_W / 2.0), Some(y - TAG_H - step::HALF), None, None).w(TAG_W).justify_center().label(format!("{}: {words}", part.reference)).child(body).inert());
        if out.len() >= 2 * MOST_MARKS {
            break;
        }
    }
    out
}

pub(super) fn panel(s: &State, width: f32, height: f32) -> El {
    let c = &s.theme.c;
    let k = super::checks::panel_kit(c);
    let view = &s.versions;
    let header = row()
        .key("versions-header")
        .h(space::HEADER_H)
        .pl(step::S4)
        .pr(step::S2)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Compare versions").font(ty::BODY_STRONG).color(c.ink))
        .child(el().grow(1.0))
        .child(icon_button(c, "versions-close".into(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false).label("Close version comparison").help("Close version comparison").on_press(|s: &mut State| s.close_versions()));
    let labels: Vec<&str> = std::iter::once(MAIN).chain(view.names.iter().map(String::as_str)).collect();
    let mut layer = Vec::new();
    let mut choice = |id: &'static str, title: &'static str, chosen: &str, open: bool, from: bool| {
        let select = Select::new(id, &labels)
            .appearance(SelectAppearance::Field)
            .width(width - 2.0 * step::S4 - 48.0)
            .current(Some(shown_name(chosen)))
            .label(title)
            .open(open)
            .on_toggle(move |s: &mut State| {
                let view = &mut s.versions;
                let menu = if from { &mut view.menu_from } else { &mut view.menu_to };
                *menu = !*menu;
            })
            .on_close(|s: &mut State| (s.versions.menu_from, s.versions.menu_to) = (false, false))
            .on_choose(move |s: &mut State, label, _| s.choose_version(from, label))
            .build(&k, &mut layer);
        row().gap(step::S2).items_center().child(text(title).font(ty::LABEL).color(c.ink_muted).w(40.0)).child(select)
    };
    let choices = col()
        .key("versions-choices")
        .px(step::S4)
        .py(step::S2)
        .gap(step::S1H)
        .child(choice("versions-from", "From", &view.from, view.menu_from, true))
        .child(choice("versions-to", "To", &view.to, view.menu_to, false));
    let count = match view.parts.len() {
        0 if view.from == view.to => "Choose two versions that differ.".to_owned(),
        0 => "No part differs.".to_owned(),
        1 => "1 part differs.".to_owned(),
        n => format!("{n} parts differ."),
    };
    let mut list = col().key("versions-list").grow(1.0).min_h(0.0).child(row().px(step::S4).py(step::S1).child(text(&count).font(ty::LABEL_STRONG).color(c.ink)));
    for warning in &view.warnings {
        list = list.child(row().px(step::S4).py(step::S1).child(text(warning).font(ty::LABEL).color(c.error).wrap().grow(1.0).min_w(0.0)));
    }
    for part in &view.parts {
        let reference = part.reference.clone();
        let said: Vec<String> = part.changes.iter().map(Change::said).collect();
        list = list.child(
            col()
                .key(format!("versions-part-{reference}"))
                .px(step::S4)
                .py(step::S1)
                .cursor(Cursor::Pointer)
                .label(format!("{reference}: {}", said.join(", ")))
                .child(text(&reference).font(ty::LABEL_STRONG).color(c.ink))
                .children(said.iter().map(|line| text(line).font(ty::LABEL).color(c.ink_muted).wrap_anywhere()))
                .on_press(move |s: &mut State| s.show_part(&reference)),
        );
    }
    let export = button_caps(&s.theme.kit, c, "versions-export", "Factory files for all versions", Vec::new(), Weight::Secondary).on_press(|s: &mut State| s.export_all_versions());
    col()
        .key("versions-panel")
        .w(width)
        .h(height)
        .min_w(0.0)
        .child(header)
        .child(choices)
        .child(scrolled(list))
        .child(row().px(step::S4).py(step::S2).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(export))
        .children(layer)
}

pub(super) mod scenes {
    use super::super::{State, View};
    use crate::theme::Appearance;

    fn open(s: &mut State, view: View) {
        s.set_view(view);
        s.finish_board_rebuild();
        s.toggle_versions();
    }

    pub fn board(s: &mut State) {
        open(s, View::Board);
    }

    pub fn board_dark(s: &mut State) {
        s.show_appearance_of_app(Appearance::Cold);
        open(s, View::Board);
    }

    pub fn zoom(s: &mut State) {
        open(s, View::Board);
        s.show_part("R1");
    }

    pub fn schematic(s: &mut State) {
        open(s, View::Schematic);
    }

    pub fn schematic_dark(s: &mut State) {
        s.show_appearance_of_app(Appearance::Cold);
        open(s, View::Schematic);
    }
}
