// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_defaults.cpp, pcbnew/dialogs/panel_setup_text_and_graphics.cpp and
// pcbnew/dialogs/panel_setup_dimensions.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::core::setup::{LAYER_CLASSES, LINE_WIDTH_RANGE, TEXT_SIZE_RANGE, check_layer_class};
use kelvin_engine::libeval::units::EdaUnits;
use rune::{El, col, el, row, text};
use rune_kit::{Checkbox, Kit, Select};
use serde_json::{Map, Value, json};

use super::zone_defaults::Zones;
use super::fields::{INPUT_W, Length, unit_input, labelled_at, required, units_label};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::State;
use crate::theme::{space, text as ty};

const ROW_LABEL_W: f32 = 112.0;
const CELL_W: f32 = 88.0;
const CHECK_W: f32 = 80.0;
const DIM_LABEL_W: f32 = 150.0;
const COLUMNS: [&str; 6] = ["Line Thickness", "Text Width", "Text Height", "Text Thickness", "Italic", "Keep Upright"];
const TEXT_LENGTHS: [&str; 3] = ["text_size_h", "text_size_v", "text_thickness"];

const CHOICES: [(&str, &str, &str, &[&str]); 4] = [
    ("dimension_units", "Units:", "Default units for dimensions (\"automatic\" to follow the chosen UI units)", &["Inches", "Mils", "Millimeters", "Automatic"]),
    ("dimension_units_format", "Units format:", "", &["1234", "1234 mm", "1234 (mm)"]),
    ("dimension_precision", "Precision:", "How many digits of precision to show", &["0", "0.0", "0.00", "0.000", "0.0000", "0.00000"]),
    ("dimension_text_position", "Text position:", "Where to position the dimension text relative to the dimension line", &["Outside", "Inline"]),
];

struct Class {
    line: Length,
    text: [Length; 3],
    italic: bool,
    upright: bool,
}

pub struct Draft {
    classes: Vec<Class>,
    choices: [i64; 4],
    suppress_zeroes: bool,
    keep_aligned: bool,
    arrow: Length,
    offset: Length,
    pub(super) zones: Zones,
}

pub(super) fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Defaults(d) => d,
        _ => unreachable!("the current page is Defaults"),
    }
}

impl Draft {
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = COLUMNS.to_vec();
        labels.extend(LAYER_CLASSES.iter().map(|entry| entry.0));
        labels.extend(CHOICES.iter().map(|entry| entry.1));
        labels.extend([
            "Default properties for new graphics and text", "Default properties for new dimension objects", "Suppress trailing zeroes",
            "Keep text aligned", "Arrow length", "Extension line offset", "Default properties for new zones", "Corner smoothing", "Radius",
            "Clearance", "Minimum width", "Pad connections", "Thermal relief gap", "Thermal spoke width", "Hatched fill", "Orientation",
            "Hatch width", "Hatch gap", "Smoothing effort", "Smoothing amount", "Remove islands", "Area limit", "Outline display", "Outline hatch pitch",
        ]);
        labels
    }

    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let length = |arg: String| Length::new(value[arg.as_str()].as_i64(), units);
        let classes = LAYER_CLASSES
            .iter()
            .map(|(_, prefix, _)| Class {
                line: length(format!("{prefix}_line_width")),
                text: TEXT_LENGTHS.map(|suffix| length(format!("{prefix}_{suffix}"))),
                italic: value[format!("{prefix}_text_italic").as_str()].as_bool().unwrap_or(false),
                upright: value[format!("{prefix}_text_upright").as_str()].as_bool().unwrap_or(true),
            })
            .collect();
        Draft {
            classes,
            choices: CHOICES.map(|(arg, ..)| value[arg].as_i64().unwrap_or(0)),
            suppress_zeroes: value["dimension_suppress_zeroes"].as_bool().unwrap_or(true),
            keep_aligned: value["dimension_keep_text_aligned"].as_bool().unwrap_or(true),
            arrow: Length::new(value["dimension_arrow_length"].as_i64(), units),
            offset: Length::new(value["dimension_extension_offset"].as_i64(), units),
            zones: Zones::load(value, units),
        }
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut out = Map::new();
        let mut errors: Vec<String> = Vec::new();
        let mut first = None;
        for ((label, prefix, has_text), class) in LAYER_CLASSES.iter().zip(&self.classes) {
            let line = required(&class.line, units, &format!("{prefix}_line_width"))?;
            out.insert(format!("{prefix}_line_width"), json!(line));
            let sizes = if *has_text {
                Some([
                    required(&class.text[0], units, &format!("{prefix}_text_size_h"))?,
                    required(&class.text[1], units, &format!("{prefix}_text_size_v"))?,
                    required(&class.text[2], units, &format!("{prefix}_text_thickness"))?,
                ])
            } else {
                None
            };
            if let Some(sizes) = sizes {
                for (suffix, value) in TEXT_LENGTHS.iter().zip(sizes) {
                    out.insert(format!("{prefix}_{suffix}"), json!(value));
                }
                out.insert(format!("{prefix}_text_italic"), json!(class.italic));
                out.insert(format!("{prefix}_text_upright"), json!(class.upright));
            }
            if let Err(message) = check_layer_class(label, line, sizes.map(|[w, h, t]| (w, h, t)), units) {
                first.get_or_insert_with(|| format!("{prefix}_line_width"));
                errors.push(message);
            }
        }
        if let Some(field) = first {
            return Err((field, errors.join("\n\n")));
        }
        for ((arg, ..), choice) in CHOICES.iter().zip(self.choices) {
            out.insert((*arg).to_owned(), json!(choice));
        }
        out.insert("dimension_suppress_zeroes".into(), json!(self.suppress_zeroes));
        out.insert("dimension_keep_text_aligned".into(), json!(self.keep_aligned));
        out.insert("dimension_arrow_length".into(), json!(required(&self.arrow, units, "dimension_arrow_length")?));
        out.insert("dimension_extension_offset".into(), json!(required(&self.offset, units, "dimension_extension_offset")?));
        self.zones.put(&mut out, units)?;
        Ok(Value::Object(out))
    }

    pub fn truncate_thickness(&mut self, units: EdaUnits) {
        let (min_width, max_width) = LINE_WIDTH_RANGE;
        let sizes = TEXT_SIZE_RANGE.0..=TEXT_SIZE_RANGE.1;
        for ((_, _, has_text), class) in LAYER_CLASSES.iter().zip(&mut self.classes) {
            let [width, height, thickness] = class.text.each_ref().map(|length| length.get(units).ok().flatten().unwrap_or(0));
            if !has_text || !sizes.contains(&width) || !sizes.contains(&height) {
                continue;
            }
            let truncated = thickness.min(max_width.min(width.min(height) / 4)).max(min_width);
            if truncated != thickness {
                class.text[2] = Length::new(Some(truncated), units);
            }
        }
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let header = row().gap(8.0).child(el().w(ROW_LABEL_W)).children(COLUMNS.iter().enumerate().map(|(i, label)| {
            row().w(if i < 4 { CELL_W } else { CHECK_W }).justify_center().child(Cut::Tail.text(*label).font(ty::LABEL).color(c.ink_muted).max_lines(1))
        }));
        let rows = LAYER_CLASSES.iter().zip(&self.classes).enumerate().map(|(i, ((label, prefix, has_text), class))| {
            let key = format!("{prefix}_line_width");
            let invalid = fault.is_some_and(|f| f.field == key);
            let line = unit_input(k, &class.line.edit, key, invalid, CELL_W, units_label(units), move |s: &mut State| &mut draft(s).classes[i].line.edit);
            let mut cells = vec![line];
            if *has_text {
                cells.extend(TEXT_LENGTHS.iter().enumerate().map(|(j, suffix)| {
                    let key = format!("{prefix}_{suffix}");
                    let invalid = fault.is_some_and(|f| f.field == key);
                    unit_input(k, &class.text[j].edit, key, invalid, CELL_W, units_label(units), move |s: &mut State| &mut draft(s).classes[i].text[j].edit)
                }));
                let italic = Checkbox::new(class.italic).label(format!("{label} italic")).hide_label().on_toggle(move |s: &mut State| {
                    let class = &mut draft(s).classes[i];
                    class.italic = !class.italic;
                });
                let upright = Checkbox::new(class.upright).label(format!("{label} keep upright")).hide_label().on_toggle(move |s: &mut State| {
                    let class = &mut draft(s).classes[i];
                    class.upright = !class.upright;
                });
                cells.push(row().w(CHECK_W).justify_center().child(italic.build(k)));
                cells.push(row().w(CHECK_W).justify_center().child(upright.build(k)));
            }
            row().gap(8.0)
                .h(space::ROW_H + 4.0)
                .items_center()
                .child(Cut::Tail.text(*label).font(ty::LABEL).color(c.ink).w(ROW_LABEL_W).max_lines(1))
                .children(cells)
        });
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let mut choice = |index: usize| {
            let (arg, label, tip, entries) = CHOICES[index];
            let current = usize::try_from(self.choices[index]).ok().and_then(|i| entries.get(i)).copied();
            let select = Select::new(arg, entries)
                .width(160.0)
                .current(current)
                .label(label.trim_end_matches(':'))
                .open(menu.as_deref() == Some(arg))
                .on_toggle(move |s: &mut State| toggle_menu(s, arg))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    if let Some(i) = entries.iter().position(|e| *e == picked) {
                        draft(s).choices[index] = i as i64;
                    }
                })
                .build(k, layer);
            labelled_at(c, label, DIM_LABEL_W, if tip.is_empty() { select } else { select.help(tip) }, None)
        };
        let units_choice = choice(0);
        let format_choice = choice(1);
        let precision_choice = choice(2);
        let position_choice = choice(3);
        let unit = units_label(units);
        let check = |label: &'static str, tip: &'static str, on: bool, flip: fn(&mut Draft)| {
            Checkbox::new(on).label(label).on_toggle(move |s: &mut State| flip(draft(s))).build(k).help(tip)
        };
        let left = col()
            .gap(8.0)
            .child(units_choice)
            .child(format_choice)
            .child(precision_choice)
            .child(check("Suppress trailing zeroes", "When checked, \"1.2300\" will be rendered as \"1.23\" even if precision is set to show more digits", self.suppress_zeroes, |d| {
                d.suppress_zeroes = !d.suppress_zeroes
            }));
        let right = col()
            .gap(8.0)
            .child(position_choice)
            .child(check("Keep text aligned", "When checked, dimension text will be kept aligned with dimension lines", self.keep_aligned, |d| d.keep_aligned = !d.keep_aligned))
            .child(labelled_at(c, "Arrow length:", DIM_LABEL_W, unit_input(k, &self.arrow.edit, "dimension_arrow_length".into(), fault.is_some_and(|f| f.field == "dimension_arrow_length"), INPUT_W, unit, |s: &mut State| &mut draft(s).arrow.edit), None))
            .child(labelled_at(
                c,
                "Extension line offset:",
                DIM_LABEL_W,
                unit_input(k, &self.offset.edit, "dimension_extension_offset".into(), fault.is_some_and(|f| f.field == "dimension_extension_offset"), INPUT_W, unit, |s: &mut State| &mut draft(s).offset.edit),
                None,
            ));
        col()
            .gap(24.0)
            .child(
                col()
                    .gap(4.0)
                    .child(text("Default Properties for New Graphics and Text").font(ty::MICRO).color(c.ink_muted))
                    .child(header)
                    .children(rows),
            )
            .child(col().gap(8.0).child(text("Default Properties for New Dimension Objects").font(ty::MICRO).color(c.ink_muted)).child(row().gap(32.0).items_start().child(left).child(right)))
            .child(self.zones.view(s, k, fault, units, layer))
    }
}
