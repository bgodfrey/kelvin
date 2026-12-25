use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::is_prm_specified;

use super::checks::{millimetres, outline, smallest};
use super::house::{ounces, Copper, House};

fn smallest_clearance(settings: &NetSettings) -> Option<i32> {
    let mut values = vec![settings.default_net_class.clearance.get()];
    values.extend(settings.net_classes.values().map(|class| class.clearance.get()));
    values.into_iter().filter(|value| *value > 0).min()
}

pub fn order_sheet(house: House, board: &Board, settings: &NetSettings) -> Vec<(&'static str, String)> {
    let stackup = board_stackup(board);
    let copper = Copper::of(board);
    let size = outline(board);
    let size_text = if size.width <= 0 || size.height <= 0 { "not set".to_string() } else { format!("{} x {} mm", millimetres(size.width), millimetres(size.height)) };
    let thickness_text = if board.design.board_thickness <= 0 {
        "not set".to_string()
    } else {
        let thickness = f64::from(board.design.board_thickness) / 1e6;
        let nearest = house.thicknesses_mm().iter().copied().reduce(|best, offered| if (offered - thickness).abs() < (best - thickness).abs() { offered } else { best });
        let base = format!("{} mm", millimetres(board.design.board_thickness));
        match nearest {
            Some(offered) if (offered - thickness).abs() >= 0.02 => format!("{base} (not offered; nearest {} mm)", millimetres((offered * 1e6).round() as i32)),
            _ => base,
        }
    };
    let weight = |thickness: i32| (ounces(thickness) * 10.0).round() / 10.0;
    let copper_text = if copper.layers > 2 { format!("{} oz outer, {} oz inner", weight(copper.outer), weight(copper.inner)) } else { format!("{} oz", weight(copper.outer)) };
    let finish_text = if is_prm_specified(&stackup.finish_type) { stackup.finish_type.clone() } else { "not set".to_string() };
    let found = smallest(board);
    let track_min = found.outer_track.into_iter().chain(found.inner_track).min();
    let drill_min = [found.via_drill, found.pad_drill, found.npth_drill].into_iter().flatten().filter(|drill| *drill > 0).min();
    let clearance_min = smallest_clearance(settings);
    let track_space_text = match (track_min, clearance_min) {
        (Some(track), Some(space)) => format!("{} / {} mm", millimetres(track), millimetres(space)),
        (Some(track), None) => format!("{} mm / not set", millimetres(track)),
        (None, Some(space)) => format!("not set / {} mm", millimetres(space)),
        (None, None) => "not set".to_string(),
    };
    let drill_text = drill_min.map_or_else(|| "not set".to_string(), |drill| format!("{} mm", millimetres(drill)));
    let via_text = match (found.via_diameter, found.via_drill) {
        (Some(diameter), Some(drill)) if drill > 0 => format!("{} / {} mm", millimetres(diameter), millimetres(drill)),
        _ => "not set".to_string(),
    };
    let has_bom = board.footprints.iter().any(|footprint| {
        !footprint.excluded_from_bom_for_variant(&board.current_variant) && !footprint.dnp_for_variant(&board.current_variant) && !footprint.value().eq_ignore_ascii_case("dnp") && footprint.pads.iter().any(|pad| pad.attribute != PadAttrib::Npth)
    });
    vec![
        ("Layers", board.copper_layer_count.to_string()),
        ("Board size", size_text),
        ("Board thickness", thickness_text),
        ("Copper weight", copper_text),
        ("Surface finish", finish_text),
        ("Impedance control", if stackup.has_dielectric_constrains { "yes" } else { "no" }.to_string()),
        ("Minimum track / space", track_space_text),
        ("Smallest drill", drill_text),
        ("Minimum via", via_text),
        ("Panel", "single".to_string()),
        ("Assembly", if house.assembles() && has_bom { "yes" } else { "no" }.to_string()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(board: &Board, settings: &NetSettings, label: &str) -> String {
        order_sheet(House::Jlcpcb, board, settings).into_iter().find(|(found, _)| *found == label).map(|(_, text)| text).unwrap_or_else(|| panic!("no {label} line"))
    }

    #[test]
    fn a_project_net_class_clearance_is_the_space() {
        let track = "(segment (start 5 5) (end 15 5) (width 0.25) (layer \"F.Cu\") (net \"A\") (uuid \"eeeeeeee-0000-4000-8000-000000000201\"))";
        let (_, board) = super::super::house_rules::tests::board("order-clearance", None, &[track]);
        let project = crate::project::project_file::ProjectFile::load(r#"{"net_settings":{"meta":{"version":5},"classes":[{"name":"Default","clearance":0.13}]}}"#).unwrap();
        let settings = NetSettings::load(Some(&project), &board.legacy);
        assert_eq!(line(&board, &settings, "Minimum track / space"), "0.25 / 0.13 mm");
    }

}
