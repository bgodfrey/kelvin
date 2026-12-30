use std::hash::{DefaultHasher, Hash, Hasher};

use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{B_FAB, F_FAB};
use kelvin_engine::pcb::text::{FieldId, Text};

use super::{Painter, LOD_HIDE, LOD_SHOW, view_scale};
use crate::pcb::kelvin::READABLE_TEXT_POINTS;

const THINNING_STEPS: [f64; 4] = [0.4, 0.6, 0.8, 1.0];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Label {
    Reference,
    Value,
}

impl Label {
    pub(super) fn of(text: &Text, field: Option<FieldId>) -> Option<Label> {
        match field {
            Some(FieldId::Reference) => Some(Label::Reference),
            Some(FieldId::Value) => Some(Label::Value),
            _ => match text.base.text.as_str() {
                "${REFERENCE}" => Some(Label::Reference),
                "${VALUE}" => Some(Label::Value),
                _ => None,
            },
        }
    }
}

fn on_fab(text: &Text) -> bool {
    matches!(text.layer, F_FAB | B_FAB)
}

fn readable_scale(text: &Text, share: f64) -> f64 {
    view_scale(READABLE_TEXT_POINTS * share / f64::from(text.base.size.y.abs()).max(1.0))
}

impl Painter<'_> {
    pub(super) fn text_lod(&self, text: &Text, fp: Option<&Footprint>, layer: i32, field: Option<FieldId>, selected: bool) -> f64 {
        if selected && field.is_some() && self.st.display.force_show_fields_when_fp_selected {
            return LOD_SHOW;
        }
        let lod = self.unforced_text_lod(text, fp, layer, field);
        match fp {
            Some(fp) if lod != LOD_HIDE => self.legible_lod(text, fp, field, lod, selected),
            _ => lod,
        }
    }

    fn legible_lod(&self, text: &Text, fp: &Footprint, field: Option<FieldId>, lod: f64, selected: bool) -> f64 {
        let display = self.st.display;
        if !display.legible_labels || display.plotting || display.printing || text.layer.0 == self.st.active_layer || self.st.selected_footprints.contains(&text.uuid) {
            return lod;
        }
        match Label::of(text, field) {
            Some(Label::Value) if on_fab(text) => {
                if selected { lod.max(readable_scale(text, 1.0)) } else { LOD_HIDE }
            }
            Some(Label::Reference) if field.is_some() || on_fab(text) => {
                if field.is_none() && (self.reference_field_drawn(fp) || !self.first_fab_reference(text, fp)) {
                    LOD_HIDE
                } else if selected {
                    lod
                } else {
                    let mut hasher = DefaultHasher::new();
                    fp.uuid.hash(&mut hasher);
                    lod.max(readable_scale(text, THINNING_STEPS[(hasher.finish() % 4) as usize]))
                }
            }
            _ => lod,
        }
    }

    fn reference_field_drawn(&self, fp: &Footprint) -> bool {
        fp.fields.iter().filter(|f| f.id == FieldId::Reference && f.text.base.visible).any(|f| {
            self.text_view_layers(&f.text, Some(fp)).into_iter().any(|layer| self.unforced_text_lod(&f.text, Some(fp), layer, Some(f.id)) != LOD_HIDE)
        })
    }

    fn first_fab_reference(&self, text: &Text, fp: &Footprint) -> bool {
        let first = fp.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Text(t) if on_fab(t) && t.base.text == "${REFERENCE}" && self.is_layer_visible(t.layer.0) => Some(t.as_ref()),
            _ => None,
        });
        first.is_none_or(|first| std::ptr::eq(first, text))
    }

    pub fn selection_changes_label(&self, text: &Text, fp: &Footprint, field: Option<FieldId>) -> bool {
        text.base.visible
            && self.text_view_layers(text, Some(fp)).into_iter().any(|layer| self.text_lod(text, Some(fp), layer, field, true) != self.text_lod(text, Some(fp), layer, field, false))
    }
}
