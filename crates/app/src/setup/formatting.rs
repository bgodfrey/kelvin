// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_formatting.cpp.

use kelvin_engine::core::setup::STYLE_FLAGS;
use rune::{El, col, text};
use rune_kit::{Checkbox, Kit};
use serde_json::{Value, json};

use super::fields::{Ratio, input, labelled, ratio};
use super::{Body, Fault, body_mut};
use crate::shell::State;
use crate::theme::text as ty;

const STYLE_LABELS: [&str; 5] = [
    "Apply board defaults to footprint fields",
    "Apply board defaults to footprint text",
    "Apply board defaults to non-copper footprint shapes",
    "Apply board defaults to footprint dimensions",
    "Apply board defaults to footprint barcodes",
];
const RATIO_W: f32 = 72.0;

pub struct Draft {
    dash: Ratio,
    gap: Ratio,
    styles: [bool; 5],
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Formatting(d) => d,
        _ => unreachable!("the current page is Formatting"),
    }
}

impl Draft {
    pub(super) fn preview(&self) -> Option<String> {
        self.dash.preview("Dash length").or_else(|| self.gap.preview("Gap length"))
    }

    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels = STYLE_LABELS.to_vec();
        labels.extend(["Dashed lines", "Dash length", "Gap length", "When adding footprints to board"]);
        labels
    }

    pub fn load(value: &Value) -> Draft {
        Draft {
            dash: Ratio::new(value["dash_ratio"].as_f64().unwrap_or(0.0)),
            gap: Ratio::new(value["gap_ratio"].as_f64().unwrap_or(0.0)),
            styles: STYLE_FLAGS.map(|(arg, _)| value[arg].as_bool().unwrap_or(false)),
        }
    }

    pub fn args(&self) -> Result<Value, (String, String)> {
        let mut out = json!({ "dash_ratio": ratio(&self.dash, "dash_ratio")?, "gap_ratio": ratio(&self.gap, "gap_ratio")? });
        for ((arg, _), on) in STYLE_FLAGS.iter().zip(self.styles) {
            out[*arg] = json!(on);
        }
        Ok(out)
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>) -> El {
        let c = &s.theme.c;
        let styles = STYLE_LABELS.iter().enumerate().map(|(i, label)| {
            Checkbox::new(self.styles[i]).label(*label).on_toggle(move |s: &mut State| {
                let styles = &mut draft(s).styles;
                styles[i] = !styles[i];
            }).build(k)
        });
        col()
            .gap(24.0)
            .child(
                col()
                    .gap(8.0)
                    .child(text("Dashed Lines").font(ty::MICRO).color(c.ink_muted))
                    .child(labelled(c, "Dash length:", input(k, &self.dash.edit, "dash_ratio".into(), fault.is_some_and(|f| f.field == "dash_ratio"), RATIO_W, |s: &mut State| &mut draft(s).dash.edit), None))
                    .child(labelled(c, "Gap length:", input(k, &self.gap.edit, "gap_ratio".into(), fault.is_some_and(|f| f.field == "gap_ratio"), RATIO_W, |s: &mut State| &mut draft(s).gap.edit), None))
                    .child(text("Dash and dot lengths are ratios of the line width.").font(ty::LABEL).color(c.ink_muted)),
            )
            .child(col().gap(8.0).child(text("When Adding Footprints to Board").font(ty::MICRO).color(c.ink_muted)).children(styles))
    }
}
