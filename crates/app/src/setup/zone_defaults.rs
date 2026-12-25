// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_zones.cpp and pcbnew/dialogs/panel_zone_properties.cpp (the controls that the board setup shows: no name, net or layer table).

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits};
use rune::{El, col, text};
use rune_kit::{Checkbox, Kit, Select};
use serde_json::{Map, Value, json};

use super::fields::{INPUT_W, Length, Number, Ratio, input, unit_input, labelled_at, number, ratio, required, units_label};
use super::{Fault, dialog, toggle_menu};
use crate::shell::State;
use crate::theme::text as ty;

const LABEL_W: f32 = 150.0;

const CORNERS: [&str; 3] = ["None", "Chamfer", "Fillet"];
const CONNECTIONS: [&str; 4] = ["Solid", "Thermal reliefs", "Reliefs for PTH", "None"];
const CONNECTION_VALUES: [i64; 4] = [2, 1, 3, 0];
const ISLANDS: [&str; 3] = ["Always", "Never", "Below area limit"];
const OUTLINES: [&str; 3] = ["Line", "Hatched", "Fully hatched"];
const OUTLINE_VALUES: [i64; 3] = [0, 2, 1];

pub struct Zones {
    hatched: bool,
    corner: i64,
    radius: Length,
    clearance: Length,
    min_width: Length,
    connection: i64,
    thermal_gap: Length,
    spoke_width: Length,
    orientation: Ratio,
    hatch_width: Length,
    hatch_gap: Length,
    smoothing_effort: Number,
    smoothing_amount: Ratio,
    islands: i64,
    island_area: Length,
    outline: i64,
    outline_pitch: Length,
}

fn position(values: &[i64], file: i64) -> i64 {
    values.iter().position(|value| *value == file).map_or(0, |at| at as i64)
}

impl Zones {
    pub fn load(value: &Value, units: EdaUnits) -> Zones {
        let length = |key: &str| Length::new(value[key].as_i64(), units);
        let real = |key: &str, default: f64| value[key].as_f64().unwrap_or(default);
        Zones {
            hatched: value["zone_fill_mode"].as_i64() == Some(1),
            corner: value["zone_corner_smoothing"].as_i64().unwrap_or(0),
            radius: length("zone_corner_radius"),
            clearance: length("zone_min_clearance"),
            min_width: length("zone_min_thickness"),
            connection: position(&CONNECTION_VALUES, value["zone_pad_connection"].as_i64().unwrap_or(1)),
            thermal_gap: length("zone_thermal_relief_gap"),
            spoke_width: length("zone_thermal_relief_spoke_width"),
            orientation: Ratio::angle(real("zone_hatch_orientation", 0.0)),
            hatch_width: length("zone_hatch_thickness"),
            hatch_gap: length("zone_hatch_gap"),
            smoothing_effort: Number::new(real("zone_hatch_smoothing_level", 0.0), (0.0, 2.0)),
            smoothing_amount: Ratio::new(real("zone_hatch_smoothing_value", 0.1)),
            islands: value["zone_remove_islands"].as_i64().unwrap_or(0),
            island_area: Length::of(Some((real("zone_min_island_area", 10.0) * 1e12).round() as i64), units, EdaDataType::Area),
            outline: position(&OUTLINE_VALUES, value["zone_border_display_style"].as_i64().unwrap_or(2)),
            outline_pitch: length("zone_border_hatch_pitch"),
        }
    }

    pub fn put(&self, out: &mut Map<String, Value>, units: EdaUnits) -> Result<(), (String, String)> {
        let length = |field: &str, length: &Length| required(length, units, field).map(|value| json!(value));
        out.insert("zone_fill_mode".into(), json!(i64::from(self.hatched)));
        out.insert("zone_corner_smoothing".into(), json!(self.corner));
        out.insert("zone_corner_radius".into(), length("zone_corner_radius", &self.radius)?);
        out.insert("zone_min_clearance".into(), length("zone_min_clearance", &self.clearance)?);
        out.insert("zone_min_thickness".into(), length("zone_min_thickness", &self.min_width)?);
        out.insert("zone_pad_connection".into(), json!(CONNECTION_VALUES[self.connection as usize]));
        out.insert("zone_thermal_relief_gap".into(), length("zone_thermal_relief_gap", &self.thermal_gap)?);
        out.insert("zone_thermal_relief_spoke_width".into(), length("zone_thermal_relief_spoke_width", &self.spoke_width)?);
        out.insert("zone_hatch_orientation".into(), json!(ratio(&self.orientation, "zone_hatch_orientation")?));
        out.insert("zone_hatch_thickness".into(), length("zone_hatch_thickness", &self.hatch_width)?);
        out.insert("zone_hatch_gap".into(), length("zone_hatch_gap", &self.hatch_gap)?);
        out.insert("zone_hatch_smoothing_level".into(), json!(number(&self.smoothing_effort, "zone_hatch_smoothing_level")? as i64));
        out.insert("zone_hatch_smoothing_value".into(), json!(ratio(&self.smoothing_amount, "zone_hatch_smoothing_value")?));
        out.insert("zone_remove_islands".into(), json!(self.islands));
        out.insert("zone_min_island_area".into(), json!(required(&self.island_area, units, "zone_min_island_area")? as f64 / 1e12));
        out.insert("zone_border_display_style".into(), json!(OUTLINE_VALUES[self.outline as usize]));
        out.insert("zone_border_hatch_pitch".into(), length("zone_border_hatch_pitch", &self.outline_pitch)?);
        Ok(())
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        let unit = units_label(units);
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let mut choice = |arg: &'static str, label: &'static str, entries: &'static [&'static str], current: i64, set: fn(&mut Zones, i64)| {
            let select = Select::new(arg, entries)
                .width(160.0)
                .current(usize::try_from(current).ok().and_then(|at| entries.get(at)).copied())
                .label(label.trim_end_matches(':'))
                .open(menu.as_deref() == Some(arg))
                .on_toggle(move |s: &mut State| toggle_menu(s, arg))
                .on_close(|s: &mut State| dialog(s).menu = None)
                .on_choose(move |s: &mut State, picked, _| {
                    dialog(s).menu = None;
                    if let Some(at) = entries.iter().position(|entry| *entry == picked) {
                        set(zones(s), at as i64);
                    }
                })
                .build(k, layer);
            labelled_at(c, label, LABEL_W, select, None)
        };
        let corner = choice("zone_corner_smoothing", "Corner smoothing:", &CORNERS, self.corner, |z, at| z.corner = at);
        let connection = choice("zone_pad_connection", "Pad connections:", &CONNECTIONS, self.connection, |z, at| z.connection = at);
        let islands = choice("zone_remove_islands", "Remove islands:", &ISLANDS, self.islands, |z, at| z.islands = at);
        let outline = choice("zone_border_display_style", "Outline display:", &OUTLINES, self.outline, |z, at| z.outline = at);
        let hatched_on = self.hatched;
        let length = |label: &'static str, key: &'static str, value: &Length, edit: fn(&mut Zones) -> &mut rune::TextEdit| {
            let enabled = hatched_on || !key.starts_with("zone_hatch_");
            let invalid = fault.is_some_and(|f| f.field == key);
            labelled_at(c, label, LABEL_W, unit_input(k, &value.edit, key.to_owned(), invalid, INPUT_W, unit, move |s: &mut State| edit(zones(s))).disabled(!enabled), None)
        };
        let plain = |label: &'static str, key: &'static str, value: &rune::TextEdit, edit: fn(&mut Zones) -> &mut rune::TextEdit, suffix: Option<&'static str>| {
            let enabled = hatched_on || !key.starts_with("zone_hatch_");
            let invalid = fault.is_some_and(|f| f.field == key);
            let field = match suffix {
                Some(unit) => unit_input(k, value, key.to_owned(), invalid, INPUT_W, unit, move |s: &mut State| edit(zones(s))),
                None => input(k, value, key.to_owned(), invalid, INPUT_W, move |s: &mut State| edit(zones(s))),
            };
            labelled_at(c, label, LABEL_W, field.disabled(!enabled), None)
        };
        let hatched = Checkbox::new(self.hatched).label("Hatched fill").on_toggle(|s: &mut State| zones(s).hatched = !zones(s).hatched).build(k);
        col()
            .gap(8.0)
            .child(text("Default Properties for New Zones").font(ty::MICRO).color(c.ink_muted))
            .child(corner)
            .children((self.corner != 0).then(|| length("Radius:", "zone_corner_radius", &self.radius, |z| &mut z.radius.edit)))
            .child(length("Clearance:", "zone_min_clearance", &self.clearance, |z| &mut z.clearance.edit))
            .child(length("Minimum width:", "zone_min_thickness", &self.min_width, |z| &mut z.min_width.edit))
            .child(connection)
            .child(length("Thermal relief gap:", "zone_thermal_relief_gap", &self.thermal_gap, |z| &mut z.thermal_gap.edit))
            .child(length("Thermal spoke width:", "zone_thermal_relief_spoke_width", &self.spoke_width, |z| &mut z.spoke_width.edit))
            .child(hatched)
            .child(plain("Orientation:", "zone_hatch_orientation", &self.orientation.edit, |z| &mut z.orientation.edit, Some("°")))
            .child(length("Hatch width:", "zone_hatch_thickness", &self.hatch_width, |z| &mut z.hatch_width.edit))
            .child(length("Hatch gap:", "zone_hatch_gap", &self.hatch_gap, |z| &mut z.hatch_gap.edit))
            .child(plain("Smoothing effort:", "zone_hatch_smoothing_level", &self.smoothing_effort.edit, |z| &mut z.smoothing_effort.edit, None))
            .child(plain("Smoothing amount:", "zone_hatch_smoothing_value", &self.smoothing_amount.edit, |z| &mut z.smoothing_amount.edit, None))
            .child(islands)
            .children((self.islands == 2).then(|| plain("Area limit:", "zone_min_island_area", &self.island_area.edit, |z| &mut z.island_area.edit, Some(crate::shell::model::area_unit(units)))))
            .child(outline)
            .child(length("Outline hatch pitch:", "zone_border_hatch_pitch", &self.outline_pitch, |z| &mut z.outline_pitch.edit))
    }
}

fn zones(s: &mut State) -> &mut Zones {
    &mut super::defaults::draft(s).zones
}
