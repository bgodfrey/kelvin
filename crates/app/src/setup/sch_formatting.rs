// Port of KiCad 10.0.8 eeschema/dialogs/panel_setup_formatting.cpp.

use kelvin_engine::core::setup::{CURRENT_RANGES, HOP_OVER_SIZES, JUNCTION_SIZES, VOLTAGE_RANGES};
use kelvin_engine::libeval::units::EdaUnits;
use rune::{El, TextEdit, col, row, text};
use rune_kit::{Checkbox, Kit, RadioGroup, RadioItem, Select};
use serde_json::{Value, json};

use super::fields::{Length, Number, Ratio, input, unit_input, labelled_at, number, ratio, required};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::State;
use crate::theme::{Colors, text as ty};

const LABEL_W: f32 = 170.0;
const FIELD_W: f32 = 72.0;
const AFFIX_W: f32 = 120.0;
const LENGTHS: [(&str, &str); 4] = [
    ("default_text_size", "Default text size:"),
    ("default_line_thickness", "Default line width:"),
    ("pin_symbol_size", "Pin symbol size:"),
    ("connection_grid_size", "Connection grid:"),
];
const PERCENTS: [(&str, &str, &str); 3] = [
    ("overbar_offset_ratio", "Overbar offset ratio:", ""),
    ("text_offset_ratio", "Label offset ratio:", "Percentage of the text size to offset labels above (or below) a wire, bus, or pin"),
    ("label_size_ratio", "Global label margin ratio:", "Percentage of the text size to use as space around a global label"),
];

pub struct Draft {
    units: EdaUnits,
    lengths: [Length; 4],
    percents: [Ratio; 3],
    dash: Ratio,
    gap: Ratio,
    junction: usize,
    hop_over: usize,
    show: bool,
    own_page: bool,
    short: bool,
    prefix: TextEdit,
    suffix: TextEdit,
    v_precision: Number,
    v_range: usize,
    i_precision: Number,
    i_range: usize,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::SchFormatting(d) => d,
        _ => unreachable!("the current page is Formatting"),
    }
}

fn range_index(list: &[&str], value: &Value) -> usize {
    value.as_str().and_then(|v| list.iter().position(|r| *r == v)).unwrap_or(0)
}

fn range_labels(list: &[&'static str]) -> Vec<&'static str> {
    list.iter().enumerate().map(|(i, r)| if i == 0 { "Auto" } else { *r }).collect()
}

impl Draft {
    pub(super) fn preview(&self) -> Option<String> {
        self.lengths.iter().zip(LENGTHS).find_map(|(v, (_, label))| v.preview(label, self.units))
            .or_else(|| self.percents.iter().zip(PERCENTS).find_map(|(v, (_, label, _))| v.preview(label)))
            .or_else(|| self.dash.preview("Dash length"))
            .or_else(|| self.gap.preview("Gap length"))
    }

    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let length = |arg: &str| Length::schematic(value[arg].as_i64(), units);
        Draft {
            units,
            lengths: LENGTHS.map(|(arg, _)| length(arg)),
            percents: PERCENTS.map(|(arg, ..)| Ratio::percent(value[arg].as_f64().unwrap_or(0.0))),
            dash: Ratio::new(value["dashed_lines_dash_length_ratio"].as_f64().unwrap_or(0.0)),
            gap: Ratio::new(value["dashed_lines_gap_length_ratio"].as_f64().unwrap_or(0.0)),
            junction: value["junction_size_choice"].as_u64().unwrap_or(3) as usize,
            hop_over: value["hop_over_size_choice"].as_u64().unwrap_or(0) as usize,
            show: value["intersheets_ref_show"].as_bool().unwrap_or(false),
            own_page: value["intersheets_ref_own_page"].as_bool().unwrap_or(true),
            short: value["intersheets_ref_short"].as_bool().unwrap_or(false),
            prefix: TextEdit::new(value["intersheets_ref_prefix"].as_str().unwrap_or_default()),
            suffix: TextEdit::new(value["intersheets_ref_suffix"].as_str().unwrap_or_default()),
            v_precision: Number::new(value["operating_point_overlay_v_precision"].as_f64().unwrap_or(3.0), (1.0, 10.0)),
            v_range: range_index(&VOLTAGE_RANGES, &value["operating_point_overlay_v_range"]),
            i_precision: Number::new(value["operating_point_overlay_i_precision"].as_f64().unwrap_or(3.0), (1.0, 10.0)),
            i_range: range_index(&CURRENT_RANGES, &value["operating_point_overlay_i_range"]),
        }
    }

    pub fn import(&mut self, value: &Value) {
        let other = Draft::load(value, self.units);
        let [_, text_offset, label_size] = other.percents;
        self.lengths = other.lengths;
        self.percents[1] = text_offset;
        self.percents[2] = label_size;
        self.dash = other.dash;
        self.gap = other.gap;
        self.show = other.show;
        self.own_page = other.own_page;
        self.short = !other.short;
        self.prefix = other.prefix;
        self.suffix = other.suffix;
    }

    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec![
            "Text", "Symbols", "Connections", "Junction dot size", "Hop-over size", "Inter-sheet references", "Show inter-sheet references",
            "Show own page reference", "Format", "Prefix", "Suffix", "Dashed lines", "Dash length", "Gap length", "Operating-point overlay",
            "Significant digits (voltages)", "Range (voltages)", "Significant digits (currents)", "Range (currents)",
        ];
        labels.extend(LENGTHS.iter().map(|entry| entry.1));
        labels.extend(PERCENTS.iter().map(|entry| entry.1));
        labels
    }

    pub fn args(&self) -> Result<Value, (String, String)> {
        let mut out = json!({
            "dashed_lines_dash_length_ratio": ratio(&self.dash, "dash_ratio")?,
            "dashed_lines_gap_length_ratio": ratio(&self.gap, "gap_ratio")?,
            "junction_size_choice": self.junction,
            "hop_over_size_choice": self.hop_over,
            "intersheets_ref_show": self.show,
            "intersheets_ref_own_page": self.own_page,
            "intersheets_ref_short": self.short,
            "intersheets_ref_prefix": self.prefix.text,
            "intersheets_ref_suffix": self.suffix.text,
            "operating_point_overlay_v_precision": number(&self.v_precision, "v_precision")? as i64,
            "operating_point_overlay_v_range": VOLTAGE_RANGES[self.v_range],
            "operating_point_overlay_i_precision": number(&self.i_precision, "i_precision")? as i64,
            "operating_point_overlay_i_range": CURRENT_RANGES[self.i_range],
        });
        for ((arg, _), length) in LENGTHS.iter().zip(&self.lengths) {
            out[*arg] = json!(required(length, self.units, arg)?);
        }
        for ((arg, ..), percent) in PERCENTS.iter().zip(&self.percents) {
            out[*arg] = json!(ratio(percent, arg)?);
        }
        Ok(out)
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let section = |title: &'static str| text(title).font(ty::MICRO).color(c.ink_muted);
        let length = |i: usize| {
            let invalid = fault.is_some_and(|f| f.field == LENGTHS[i].0);
            let field = unit_input(k, &self.lengths[i].edit, LENGTHS[i].0.into(), invalid, FIELD_W + 32.0, super::fields::units_label(self.units), move |s: &mut State| &mut draft(s).lengths[i].edit);
            labelled_at(c, LENGTHS[i].1, LABEL_W, field, None)
        };
        let percent = |i: usize| {
            let invalid = fault.is_some_and(|f| f.field == PERCENTS[i].0);
            let field = input(k, &self.percents[i].edit, PERCENTS[i].0.into(), invalid, FIELD_W, move |s: &mut State| &mut draft(s).percents[i].edit);
            let line = labelled_at(c, PERCENTS[i].1, LABEL_W, field, Some("%"));
            if PERCENTS[i].2.is_empty() { line } else { line.help(PERCENTS[i].2) }
        };
        let choice = |key: &'static str, list: &[&'static str], current: usize, pick: fn(&mut Draft, usize), layer: &mut Vec<El>| {
            let options = list.to_vec();
            Select::new(key, &options)
                .width(120.0)
                .current(Some(options[current.min(options.len() - 1)]))
                .label(key)
                .open(menu.as_deref() == Some(key))
                .on_toggle(move |s: &mut State| toggle_menu(s, key))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    if let Some(index) = options.iter().position(|o| *o == picked) {
                        pick(draft(s), index);
                    }
                })
                .build(k, layer)
        };
        let junction = choice("junction_size_choice", &JUNCTION_SIZES, self.junction, |d, i| d.junction = i, layer);
        let hop_over = choice("hop_over_size_choice", &HOP_OVER_SIZES, self.hop_over, |d, i| d.hop_over = i, layer);
        let v_range = choice("operating_point_overlay_v_range", &range_labels(&VOLTAGE_RANGES), self.v_range, |d, i| d.v_range = i, layer);
        let i_range = choice("operating_point_overlay_i_range", &range_labels(&CURRENT_RANGES), self.i_range, |d, i| d.i_range = i, layer);
        let left = col()
            .gap(8.0)
            .child(section("Text"))
            .child(length(0))
            .child(percent(0))
            .child(percent(1))
            .child(percent(2))
            .child(section("Symbols"))
            .child(length(1))
            .child(length(2))
            .child(section("Connections"))
            .child(labelled_at(c, "Junction dot size:", LABEL_W, junction, None))
            .child(labelled_at(c, "Hop-over size:", LABEL_W, hop_over, None))
            .child(length(3));
        let enabled = self.show;
        let references = col()
            .gap(8.0)
            .child(section("Inter-sheet References"))
            .child(Checkbox::new(self.show).label("Show inter-sheet references").on_toggle(|s: &mut State| toggle(s, |d| &mut d.show)).build(k))
            .child(
                col()
                    .pl(24.0)
                    .gap(8.0)
                    .child(
                        row()
                            .opacity(if enabled { 1.0 } else { 0.5 })
                            .child(Checkbox::new(self.own_page).label("Show own page reference").disabled(!enabled).on_toggle(|s: &mut State| toggle(s, |d| &mut d.own_page)).build(k)),
                    )
                    .child(
                        RadioGroup::new()
                            .label("Format")
                            .disabled(!enabled)
                            .item(RadioItem::new("Standard (1,2,3)", !self.short).on_select(|s: &mut State| draft(s).short = false))
                            .item(RadioItem::new("Abbreviated (1..3)", self.short).on_select(|s: &mut State| draft(s).short = true))
                            .build(k),
                    )
                    .child(affix(c, k, "Prefix:", &self.prefix, "intersheets_ref_prefix", enabled, |d| &mut d.prefix))
                    .child(affix(c, k, "Suffix:", &self.suffix, "intersheets_ref_suffix", enabled, |d| &mut d.suffix)),
            );
        let dashed = col()
            .gap(8.0)
            .child(section("Dashed Lines"))
            .child(labelled_at(c, "Dash length:", LABEL_W, input(k, &self.dash.edit, "dash_ratio".into(), fault.is_some_and(|f| f.field == "dash_ratio"), FIELD_W, |s: &mut State| &mut draft(s).dash.edit), None))
            .child(labelled_at(c, "Gap length:", LABEL_W, input(k, &self.gap.edit, "gap_ratio".into(), fault.is_some_and(|f| f.field == "gap_ratio"), FIELD_W, |s: &mut State| &mut draft(s).gap.edit), None))
            .child(text("Dash and dot lengths are ratios of the line width.").font(ty::LABEL).color(c.ink_muted));
        let overlay = col()
            .gap(8.0)
            .child(section("Operating-point Overlay"))
            .child(labelled_at(c, "Significant digits (voltages):", LABEL_W, input(k, &self.v_precision.edit, "v_precision".into(), fault.is_some_and(|f| f.field == "v_precision"), FIELD_W, |s: &mut State| &mut draft(s).v_precision.edit), None))
            .child(labelled_at(c, "Range (voltages):", LABEL_W, v_range, None))
            .child(labelled_at(c, "Significant digits (currents):", LABEL_W, input(k, &self.i_precision.edit, "i_precision".into(), fault.is_some_and(|f| f.field == "i_precision"), FIELD_W, |s: &mut State| &mut draft(s).i_precision.edit), None))
            .child(labelled_at(c, "Range (currents):", LABEL_W, i_range, None));
        row()
            .gap(40.0)
            .items_start()
            .child(left)
            .child(col().gap(24.0).child(references).child(dashed).child(overlay))
    }
}

fn toggle(s: &mut State, flag: fn(&mut Draft) -> &mut bool) {
    let value = flag(draft(s));
    *value = !*value;
}

fn affix(c: &Colors, k: &Kit, label: &str, edit: &TextEdit, key: &'static str, enabled: bool, pick: fn(&mut Draft) -> &mut TextEdit) -> El {
    let field = input(k, edit, key.into(), false, AFFIX_W, move |s: &mut State| pick(draft(s)));
    row().opacity(if enabled { 1.0 } else { 0.5 }).child(labelled_at(c, label, 60.0, field, None))
}
