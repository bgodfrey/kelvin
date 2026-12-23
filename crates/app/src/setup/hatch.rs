// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp.

use crate::shell::chrome::Cut;
use kelvin_engine::libeval::units::EdaUnits;
use rune::{El, col, row, text};
use rune_kit::Kit;
use serde_json::{Value, json};

use super::fields::{INPUT_W, Length, unit_input, required, units_label};
use super::{Body, Fault, body_mut};
use crate::shell::State;
use crate::theme::text as ty;

const LAYER_W: f32 = 160.0;

struct Offset {
    layer: String,
    name: String,
    set: bool,
    x: Length,
    y: Length,
}

pub struct Draft {
    layers: Vec<Offset>,
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Hatch(d) => d,
        _ => unreachable!("the current page is Zone Hatch Offsets"),
    }
}

impl Draft {
    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let layers = value["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| {
                let offset = &l["offset"];
                Offset {
                    layer: l["layer"].as_str().unwrap_or_default().to_owned(),
                    name: l["name"].as_str().unwrap_or_default().to_owned(),
                    set: !offset.is_null(),
                    x: Length::new(Some(offset[0].as_i64().unwrap_or(0)), units),
                    y: Length::new(Some(offset[1].as_i64().unwrap_or(0)), units),
                }
            })
            .collect();
        Draft { layers }
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut layers = Vec::new();
        for l in &self.layers {
            let x = required(&l.x, units, &format!("hatch-x-{}", l.layer))?;
            let y = required(&l.y, units, &format!("hatch-y-{}", l.layer))?;
            let touched = l.set || l.x.changed() || l.y.changed();
            layers.push(json!({ "layer": l.layer, "offset": touched.then_some([x, y]) }));
        }
        Ok(json!({ "layers": layers }))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits) -> El {
        let c = &s.theme.c;
        let unit = units_label(units);
        let head = |label: &'static str, w: f32| row().w(w).child(text(label).font(ty::LABEL).color(c.ink_muted));
        let header = row().gap(8.0).child(head("Layer", LAYER_W)).child(head("X Offset", INPUT_W + 32.0)).child(head("Y Offset", INPUT_W + 32.0));
        let rows = self.layers.iter().enumerate().map(|(i, l)| {
            let field = |key: String, length: &Length, pick: fn(&mut Offset) -> &mut Length| {
                let invalid = fault.is_some_and(|f| f.field == key);
                unit_input(k, &length.edit, key, invalid, INPUT_W + 32.0, unit, move |s: &mut State| &mut pick(&mut draft(s).layers[i]).edit)
            };
            row()
                .gap(8.0)
                .items_center()
                .child(Cut::Middle.text(l.name.clone()).font(ty::LABEL).color(c.ink).w(LAYER_W).max_lines(1))
                .child(field(format!("hatch-x-{}", l.layer), &l.x, |o| &mut o.x))
                .child(field(format!("hatch-y-{}", l.layer), &l.y, |o| &mut o.y))
        });
        col().gap(8.0).child(text("Zone Hatched Fill Offsets").font(ty::LABEL).color(c.ink)).child(header).children(rows)
    }
}
