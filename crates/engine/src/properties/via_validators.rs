// Port of KiCad 10.0.8 pcbnew/pcb_track.cpp: PCB_VIA::ValidateViaParameters and the via property validators.

use crate::pcb::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::legacy_settings::LegacySettings;
use crate::pcb::track::Via;

use super::item::{Cx, ItemRef};
use super::value::{PropError, Value};

const GEOMETRY_MIN_SIZE: i32 = 1000;

struct Parameters {
    diameter: Option<i32>,
    primary_drill: Option<i32>,
    primary_start: Option<PcbLayerId>,
    primary_end: Option<PcbLayerId>,
    secondary_drill: Option<i32>,
    secondary_start: Option<PcbLayerId>,
    secondary_end: Option<PcbLayerId>,
    tertiary_drill: Option<i32>,
    tertiary_start: Option<PcbLayerId>,
    tertiary_end: Option<PcbLayerId>,
}

fn defined(layer: PcbLayerId) -> Option<PcbLayerId> {
    (layer != UNDEFINED_LAYER).then_some(layer)
}

fn positive(size: i32) -> Option<i32> {
    (size > 0).then_some(size)
}

pub(super) fn drill_value(cx: &Cx, via: &Via) -> i32 {
    let net_name = usize::try_from(via.net).ok().and_then(|code| cx.nets.get(code)).map_or("", String::as_str);
    match cx.legacy {
        Some(legacy) => via.drill_value(legacy, net_name),
        None => via.drill_value(&LegacySettings::default(), net_name),
    }
}

pub(super) fn copper_layer_count(cx: &Cx) -> i32 {
    if cx.has_board { cx.copper_layer_count } else { 32 }
}

impl Parameters {
    fn of(cx: &Cx, via: &Via, secondary: bool, tertiary: bool) -> Parameters {
        let ps = &via.padstack;
        Parameters {
            diameter: Some(ps.copper_layer(crate::pcb::layer::F_CU).shape.size.x),
            primary_drill: Some(drill_value(cx, via)),
            primary_start: defined(ps.drill.start),
            primary_end: defined(ps.drill.end),
            secondary_drill: if secondary { positive(ps.secondary_drill.size.x) } else { None },
            secondary_start: if secondary { defined(ps.secondary_drill.start) } else { None },
            secondary_end: if secondary { defined(ps.secondary_drill.end) } else { None },
            tertiary_drill: if tertiary { positive(ps.tertiary_drill.size.x) } else { None },
            tertiary_start: if tertiary { defined(ps.tertiary_drill.start) } else { None },
            tertiary_end: if tertiary { defined(ps.tertiary_drill.end) } else { None },
        }
    }

    fn validate(&self, copper_layer_count: i32) -> Result<(), PropError> {
        let invalid = |message: &str| Err(PropError::Invalid(message.to_string()));
        if self.diameter.is_some_and(|d| d < GEOMETRY_MIN_SIZE) {
            return invalid("Via diameter is too small.");
        }
        if self.primary_drill.is_some_and(|d| d < GEOMETRY_MIN_SIZE) {
            return invalid("Via drill is too small.");
        }
        if self.diameter.is_some() && self.primary_drill.is_none() {
            return invalid("No via hole size defined.");
        }
        if self.primary_drill.is_some() && self.diameter.is_none() {
            return invalid("No via diameter defined.");
        }
        if let (Some(diameter), Some(drill)) = (self.diameter, self.primary_drill) && diameter <= drill {
            return invalid("Via hole size must be smaller than via diameter.");
        }
        let layer_ok = |layer: Option<PcbLayerId>| -> Result<(), PropError> {
            let Some(layer) = layer else { return Ok(()) };
            if layer == UNDEFINED_LAYER {
                return Ok(());
            }
            if !layer.is_copper() {
                return invalid("Via layer must be a copper layer.");
            }
            if copper_layer_count > 0 && !Lset::all_cu_mask(copper_layer_count).contains(layer) {
                return invalid("Via layer is outside the board stack.");
            }
            Ok(())
        };
        layer_ok(self.primary_start)?;
        layer_ok(self.primary_end)?;
        if let (Some(start), Some(end)) = (self.primary_start, self.primary_end) && start == end {
            return invalid("Via start layer and end layer cannot be the same");
        }
        if let Some(drill) = self.secondary_drill {
            if drill < self.primary_drill.unwrap_or(GEOMETRY_MIN_SIZE) {
                return invalid("Backdrill diameter is too small.");
            }
            layer_ok(self.secondary_start)?;
            layer_ok(self.secondary_end)?;
        }
        if let Some(drill) = self.tertiary_drill {
            if drill < self.primary_drill.unwrap_or(GEOMETRY_MIN_SIZE) {
                return invalid("Tertiary backdrill diameter is too small.");
            }
            layer_ok(self.tertiary_start)?;
            layer_ok(self.tertiary_end)?;
        }
        Ok(())
    }
}

fn via<'a>(item: &'a ItemRef) -> Option<&'a Via> {
    match item {
        ItemRef::Via(via) => Some(via),
        _ => None,
    }
}

pub fn diameter(cx: &Cx, item: &ItemRef, value: &Value) -> Result<(), PropError> {
    let (Some(via), Value::Int(diameter)) = (via(item), value) else { return Ok(()) };
    let mut parameters = Parameters::of(cx, via, false, false);
    parameters.diameter = Some(*diameter);
    parameters.validate(copper_layer_count(cx))
}

pub fn drill(cx: &Cx, item: &ItemRef, value: &Value) -> Result<(), PropError> {
    let (Some(via), Value::Int(drill)) = (via(item), value) else { return Ok(()) };
    let mut parameters = Parameters::of(cx, via, true, true);
    parameters.primary_drill = Some(*drill);
    parameters.validate(copper_layer_count(cx))
}

pub fn start_layer(cx: &Cx, item: &ItemRef, value: &Value) -> Result<(), PropError> {
    let (Some(via), Value::Enum(layer)) = (via(item), value) else { return Ok(()) };
    let mut parameters = Parameters::of(cx, via, true, false);
    parameters.primary_start = Some(PcbLayerId(*layer));
    parameters.validate(copper_layer_count(cx))
}

pub fn end_layer(cx: &Cx, item: &ItemRef, value: &Value) -> Result<(), PropError> {
    let (Some(via), Value::Enum(layer)) = (via(item), value) else { return Ok(()) };
    let mut parameters = Parameters::of(cx, via, true, false);
    parameters.primary_end = Some(PcbLayerId(*layer));
    parameters.validate(copper_layer_count(cx))
}
