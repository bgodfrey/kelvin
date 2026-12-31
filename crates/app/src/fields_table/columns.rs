// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (SetupAllColumnProperties, OnColMove, OnTableColSize): the width and the order of the columns.

use std::collections::BTreeMap;

use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;

use super::view::EXPANDER_W;
use super::{Column, FieldsTable, table};
use crate::dialogs::save_app_settings;
use crate::shell::State;

pub const LEAST_W: f32 = 48.0;
const MOST_W: f32 = 900.0;

pub type Widths = BTreeMap<String, i32>;

pub fn moved_to(widths: &[(usize, f32)], from: usize, travel: f32) -> usize {
    let Some(start) = widths.iter().position(|(at, _)| *at == from) else { return from };
    let mut left = travel.abs();
    let mut to = start;
    while let Some(next) = if travel > 0.0 { Some(to + 1).filter(|next| *next < widths.len()) } else { to.checked_sub(1) } {
        let width = widths[next].1;
        if left < width / 2.0 {
            break;
        }
        left -= width;
        to = next;
    }
    widths[to].0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lifted {
    pub from: usize,
    pub to: usize,
    travel: f32,
    width: f32,
}

impl Lifted {
    pub fn new(widths: &[(usize, f32)], from: usize, travel: f32) -> Option<Lifted> {
        let place = widths.iter().position(|(at, _)| *at == from)?;
        let sum = |part: &[(usize, f32)]| part.iter().map(|(_, width)| width).sum::<f32>();
        let travel = travel.clamp(-sum(&widths[..place]), sum(&widths[place + 1..]));
        Some(Lifted { from, to: moved_to(widths, from, travel), travel, width: widths[place].1 })
    }

    pub fn shift(&self, at: usize) -> f32 {
        if at == self.from {
            self.travel
        } else if (self.from + 1..=self.to).contains(&at) {
            -self.width
        } else if (self.to..self.from).contains(&at) {
            self.width
        } else {
            0.0
        }
    }
}

const CELL_CHAR_W: f32 = 6.7;
const HEAD_CHAR_W: f32 = 7.2;
const CELL_PAD: f32 = 20.0;
const SORT_W: f32 = 14.0;
const NATURAL_MOST_W: f32 = 460.0;
const TIGHT_W: f32 = 56.0;
const MARKED_REFERENCE_W: f32 = 88.0;
const MARK_CHAR_W: f32 = 6.2;

const HEAD_MOST_W: f32 = 164.0;
const HEADINGS: [(&str, &str); 11] = [
    ("Reference", "Reference"),
    ("Value", "Value"),
    ("Footprint", "Footprint"),
    ("Datasheet", "Datasheet"),
    ("Description", "Description"),
    ("Qty", "Qty"),
    ("Do Not Place", "Do not populate"),
    ("Exclude from BOM", "Exclude From BOM"),
    ("Exclude from Board", "Exclude from Board"),
    ("Exclude from Simulation", "Exclude from Simulation"),
    ("Exclude from Position Files", "Exclude from Position Files"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Natural {
    tight: f32,
    least: f32,
    full: f32,
}

impl FieldsTable {
    pub fn measure_columns(&mut self) {
        self.contents = self
            .columns
            .iter()
            .enumerate()
            .map(|(at, column)| {
                let rows = self.groups.iter().flat_map(|group| std::iter::once(&group.row).chain(&group.children));
                let widest = if column.attribute() { 0 } else { rows.filter_map(|row| row.resolved.get(at)).map(|cell| cell.chars().count()).max().unwrap_or(0) };
                widest as f32 * CELL_CHAR_W + CELL_PAD
            })
            .collect();
        self.marked = self.groups.iter().any(|group| group.row.excluded > 0);
    }

    fn natural(&self, at: usize, column: &Column, heading: &str, mark: &str) -> Natural {
        let reference = column.name == "Reference";
        let least = (heading.chars().count() as f32 * HEAD_CHAR_W + CELL_PAD + SORT_W).min(HEAD_MOST_W) + if reference { EXPANDER_W } else { 0.0 };
        if reference {
            let least = if self.marked { least.max(MARKED_REFERENCE_W + mark.chars().count() as f32 * MARK_CHAR_W) } else { least };
            return Natural { tight: least, least, full: self.reference_w.max(least) };
        }
        let content = self.contents.get(at).copied().unwrap_or_default();
        Natural { tight: least.min(TIGHT_W), least, full: content.clamp(least, NATURAL_MOST_W) }
    }

    pub fn fitted<'a>(&'a self, heading: impl Fn(&'a Column) -> &'a str, mark: &str, room: f32) -> Vec<(usize, f32)> {
        let shown: Vec<(usize, Natural, bool)> = self.shown().into_iter().map(|(at, column)| (at, self.natural(at, column, heading(column), mark), !(column.derived() || column.attribute()))).collect();
        let full: f32 = shown.iter().map(|(_, natural, _)| natural.full).sum();
        if full <= room {
            let elastic: f32 = shown.iter().filter(|(_, _, grows)| *grows).map(|(_, natural, _)| natural.full).sum();
            let spare = if elastic > 0.0 { (room - full) / elastic } else { 0.0 };
            return shown.into_iter().map(|(at, natural, grows)| (at, natural.full * if grows { 1.0 + spare } else { 1.0 })).collect();
        }
        let sum = |of: fn(&Natural) -> f32| shown.iter().map(|(_, natural, _)| of(natural)).sum::<f32>();
        let (tight, least) = (sum(|natural| natural.tight), sum(|natural| natural.least));
        if least > room {
            let part = ((room - tight) / (least - tight).max(1.0)).clamp(0.0, 1.0);
            return shown.into_iter().map(|(at, natural, _)| (at, natural.tight + (natural.least - natural.tight) * part)).collect();
        }
        let capped = |cap: f32| shown.iter().map(|(at, natural, _)| (*at, natural.full.min(cap).max(natural.least))).collect::<Vec<_>>();
        let (mut low, mut high) = (0.0, NATURAL_MOST_W);
        for _ in 0..12 {
            let middle = (low + high) / 2.0;
            if capped(middle).iter().map(|(_, width)| width).sum::<f32>() > room { high = middle } else { low = middle }
        }
        capped(low)
    }
}

impl State {
    pub fn heading<'a>(&'a self, column: &'a Column) -> &'a str {
        let own = &column.label;
        HEADINGS.iter().find(|(label, _)| label == own && !column.user_field()).map_or(own, |(_, message)| self.tr_as(own, message))
    }

    pub fn heading_in<'a>(&'a self, template: &str, column: &'a Column) -> &'a str {
        if self.tr(template) == template { &column.label } else { self.heading(column) }
    }

    pub fn fields_table_toggle_fit(&mut self) {
        self.supplies_keep(|kept| kept.fit = !kept.fit);
    }

    pub fn fields_table_hold_widths(&mut self, widths: &[(usize, f32)]) {
        if !self.workspace.supplies.fit {
            return;
        }
        for (at, width) in widths {
            self.fields_table_resize(*at, Some(width.floor()));
        }
        self.supplies_keep(|kept| kept.fit = false);
    }

    pub fn fields_table_resize(&mut self, column: usize, width: Option<f32>) {
        let t = table(self);
        let Some(name) = t.columns.get(column).map(|c| c.name.clone()) else { return };
        match width {
            Some(width) => t.widths.insert(name, width.clamp(LEAST_W, MOST_W).round() as i32),
            None => t.widths.remove(&name),
        };
    }

    pub fn fields_table_keep_widths(&mut self) {
        self.ui.eeschema.field_editor_field_widths = table(self).widths.clone();
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub fn fields_table_move_column(&mut self, from: usize, to: usize) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        if from == to || from.max(to) >= t.columns.len() {
            return;
        }
        t.move_column(from, to);
        t.active.1 = to;
        t.anchor = None;
        t.selected = None;
    }
}
