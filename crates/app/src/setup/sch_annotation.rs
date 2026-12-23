// Port of KiCad 10.0.8 eeschema/dialogs/panel_eeschema_annotation_options.cpp.

use kelvin_engine::core::setup::UNIT_NOTATIONS;
use rune::{El, col, row, text};
use rune_kit::{Checkbox, Kit, RadioGroup, RadioItem, Select};
use serde_json::{Value, json};

use super::fields::{Ratio, input, labelled_at, ratio};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::State;
use crate::theme::text as ty;

const LABEL_W: f32 = 170.0;
const START_W: f32 = 72.0;
const METHODS: [&str; 3] = ["Use first free number after:", "First free after sheet number X 100", "First free after sheet number X 1000"];

pub struct Draft {
    notation: usize,
    sort_by_y: bool,
    method: usize,
    start: Ratio,
    reuse: bool,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::SchAnnotation(d) => d,
        _ => unreachable!("the current page is Annotation"),
    }
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = METHODS.to_vec();
        labels.extend(["Units", "Symbol unit notation", "Order", "Sort symbols by X position", "Sort symbols by Y position", "Numbering", "Allow reference reuse"]);
        labels
    }

    pub fn load(value: &Value) -> Draft {
        Draft {
            notation: value["unit_notation"].as_u64().unwrap_or(0) as usize,
            sort_by_y: value["sort_order"].as_i64() == Some(1),
            method: value["method"].as_u64().unwrap_or(0) as usize,
            start: Ratio::new(value["start_number"].as_f64().unwrap_or(0.0)),
            reuse: value["reuse_designators"].as_bool().unwrap_or(true),
        }
    }

    pub fn args(&self) -> Result<Value, (String, String)> {
        Ok(json!({
            "unit_notation": self.notation,
            "sort_order": i64::from(self.sort_by_y),
            "method": self.method,
            "start_number": ratio(&self.start, "start_number")?.round() as i64,
            "reuse_designators": self.reuse,
        }))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let section = |title: &'static str| text(title).font(ty::MICRO).color(c.ink_muted);
        let labels: Vec<&'static str> = UNIT_NOTATIONS.iter().map(|(label, ..)| *label).collect();
        let key = "unit_notation";
        let notation = Select::new(key, &labels)
            .width(120.0)
            .current(Some(labels[self.notation.min(labels.len() - 1)]))
            .label("Symbol unit notation")
            .open(menu.as_deref() == Some(key))
            .on_toggle(move |s: &mut State| toggle_menu(s, key))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(move |s: &mut State, picked, _| {
                dialog(s).menu = None;
                if let Some(index) = UNIT_NOTATIONS.iter().position(|(label, ..)| *label == picked) {
                    draft(s).notation = index;
                }
            })
            .build(k, layer);
        let order = RadioGroup::new()
            .item(RadioItem::new("Sort symbols by X position", !self.sort_by_y).on_select(|s: &mut State| draft(s).sort_by_y = false))
            .item(RadioItem::new("Sort symbols by Y position", self.sort_by_y).on_select(|s: &mut State| draft(s).sort_by_y = true))
            .build(k);
        let start = input(k, &self.start.edit, "start_number".into(), fault.is_some_and(|f| f.field == "start_number"), START_W, |s: &mut State| &mut draft(s).start.edit);
        let numbering = METHODS.into_iter().enumerate().fold(RadioGroup::new(), |group, (i, label)| {
            group.item(RadioItem::new(label, self.method == i).on_select(move |s: &mut State| draft(s).method = i))
        });
        col()
            .gap(8.0)
            .child(section("Units"))
            .child(labelled_at(c, "Symbol unit notation:", LABEL_W, notation, None))
            .child(section("Order"))
            .child(order)
            .child(section("Numbering"))
            .child(row().gap(16.0).items_start().child(numbering.build(k)).child(start))
            .child(Checkbox::new(self.reuse).label("Allow reference reuse").on_toggle(|s: &mut State| {
                let d = draft(s);
                d.reuse = !d.reuse;
            }).build(k))
    }
}
