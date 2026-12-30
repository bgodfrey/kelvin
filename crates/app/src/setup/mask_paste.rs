// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_mask_and_paste.cpp.

use kelvin_engine::libeval::units::EdaUnits;
use rune::{El, col, row, text};
use rune_kit::{Checkbox, Kit};
use serde_json::{Value, json};

use super::fields::{INPUT_W, Length, Margin, input, unit_input, labelled, required, units_label};
use super::{Body, Fault, body_mut};
use crate::shell::State;
use crate::theme::text as ty;

const LENGTHS: [(&str, &str); 3] = [
    ("solder_mask_expansion", "Solder mask expansion:"),
    ("solder_mask_min_width", "Solder mask minimum web width:"),
    ("solder_mask_to_copper_clearance", "Solder mask to copper clearance:"),
];

pub struct Draft {
    lengths: Vec<Length>,
    allow_bridges: bool,
    tent_front: bool,
    tent_back: bool,
    pub paste: Margin,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::MaskPaste(d) => d,
        _ => unreachable!("the current page is Solder Mask/Paste"),
    }
}

impl Draft {
    pub(super) fn preview(&self, units: EdaUnits) -> Option<String> {
        self.lengths.iter().zip(LENGTHS).find_map(|(v, (_, label))| v.preview(label, units))
            .or_else(|| self.paste.preview(units))
    }

    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = vec!["Solder mask settings", "Allow bridged solder mask apertures between pads within footprints", "Tent vias", "Front", "Back", "Solder paste settings", "Solder paste clearance"];
        labels.extend(LENGTHS.iter().map(|entry| entry.1));
        labels
    }

    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        Draft {
            lengths: LENGTHS.iter().map(|(key, _)| Length::new(value[*key].as_i64(), units)).collect(),
            allow_bridges: value["allow_soldermask_bridges_in_fps"].as_bool().unwrap_or(false),
            tent_front: value["tent_vias_front"].as_bool().unwrap_or(false),
            tent_back: value["tent_vias_back"].as_bool().unwrap_or(false),
            paste: Margin::new(value["solder_paste_margin"].as_i64(), value["solder_paste_margin_ratio"].as_f64(), units),
        }
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let (offset, ratio) = self.paste.get(units).map_err(|message| ("solder_paste_margin".to_owned(), message))?;
        let mut out = json!({
            "tent_vias_front": self.tent_front,
            "tent_vias_back": self.tent_back,
            "solder_paste_margin": offset.unwrap_or(0),
            "solder_paste_margin_ratio": ratio.unwrap_or(0.0),
            "allow_soldermask_bridges_in_fps": self.allow_bridges,
        });
        for ((key, _), length) in LENGTHS.iter().zip(&self.lengths) {
            out[*key] = json!(required(length, units, key)?);
        }
        Ok(out)
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits) -> El {
        let c = &s.theme.c;
        let unit = units_label(units);
        let check = |label: &'static str, on: bool, flip: fn(&mut Draft)| Checkbox::new(on).label(label).on_toggle(move |s: &mut State| flip(draft(s))).build(k);
        let lengths = LENGTHS.iter().zip(&self.lengths).enumerate().map(|(i, ((key, label), length))| {
            let invalid = fault.is_some_and(|f| f.field == *key);
            labelled(c, label, unit_input(k, &length.edit, (*key).to_owned(), invalid, INPUT_W, unit, move |s: &mut State| &mut draft(s).lengths[i].edit), None)
        });
        let note = |line: &'static str| text(line).font(ty::LABEL).color(c.ink_muted);
        col()
            .gap(24.0)
            .child(
                col()
                    .gap(4.0)
                    .child(note("Consult your PCB manufacturer's specifications for solder mask expansion, web width, and clearance settings."))
                    .child(note("If no specifications are provided, setting these values to zero is recommended.")),
            )
            .child(
                col()
                    .gap(8.0)
                    .child(text("Solder Mask Settings").font(ty::MICRO).color(c.ink_muted))
                    .children(lengths)
                    .child(check("Allow bridged solder mask apertures between pads within footprints", self.allow_bridges, |d| d.allow_bridges = !d.allow_bridges))
                    .child(labelled(
                        c,
                        "Tent vias:",
                        row().gap(16.0).child(check("Front", self.tent_front, |d| d.tent_front = !d.tent_front)).child(check("Back", self.tent_back, |d| d.tent_back = !d.tent_back)),
                        None,
                    )),
            )
            .child(
                col().gap(8.0).child(text("Solder Paste Settings").font(ty::MICRO).color(c.ink_muted)).child(labelled(
                    c,
                    "Solder paste clearance:",
                    input(k, &self.paste.edit, "solder_paste_margin".into(), fault.is_some_and(|f| f.field == "solder_paste_margin"), INPUT_W + 60.0, |s: &mut State| &mut draft(s).paste.edit),
                    None,
                )),
            )
    }
}
