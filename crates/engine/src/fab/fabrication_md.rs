use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::{copper_stack, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::length_delay::tuning_profiles::{read_tuning_profiles, ProfileType};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::{is_prm_specified, StackupItemType};
use crate::pcb::track::BoardTrack;
use crate::project::project_file::ProjectFile;

use super::advice::via_pad_hits;
use super::assembly::Assembly;
use super::checks::{millimetres, smallest};
use super::cliffs::Cliff;
use super::house::{ounces, Copper, House};
use super::order_sheet::order_sheet;
use super::stackup::{Preset, PRESETS};

pub const SUFFIX: &str = "-FABRICATION.md";
const FINE_PITCH: i32 = 500_000;
const LISTED: usize = 8;
const NOMINAL: f64 = 0.05;
const FLAT_FINISH: &str = "ENIG";

pub struct Written {
    pub zip: String,
    pub zipped: usize,
    pub bom: String,
    pub cpl: String,
    pub order: String,
    pub preflight: String,
    pub sides: [String; 2],
    pub report: String,
    pub fabrication: String,
}

pub struct Input<'a> {
    pub house: House,
    pub board: &'a Board,
    pub board_name: &'a str,
    pub settings: &'a NetSettings,
    pub project: Option<&'a ProjectFile>,
    pub assembly: &'a Assembly,
    pub cliffs: &'a [Cliff],
    pub written: Written,
}

struct Run {
    layers: Vec<String>,
    width: i32,
    gap: Option<i32>,
}

struct Controlled {
    ohms: f64,
    differential: bool,
    classes: Vec<String>,
    runs: Vec<Run>,
}

impl Controlled {
    fn kind(&self) -> &'static str {
        if self.differential { "differential" } else { "single-ended" }
    }

    fn name(&self) -> String {
        format!("{} ohm {}", trimmed(self.ohms), self.kind())
    }

    fn run_text(&self, run: &Run) -> String {
        let width = format!("{} mm width", millimetres(run.width));
        match run.gap {
            Some(gap) => format!("{width}, {} mm gap", millimetres(gap)),
            None => width,
        }
    }
}

fn trimmed(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut text = format!("| {} |\n|{}|\n", header.join(" | "), header.iter().map(|_| " --- ").collect::<Vec<_>>().join("|"));
    for row in rows {
        text.push_str(&format!("| {} |\n", row.iter().map(|value| cell(value)).collect::<Vec<_>>().join(" | ")));
    }
    text
}

fn layer_label(stack: &[PcbLayerId], layer: PcbLayerId) -> Option<String> {
    stack.iter().position(|found| *found == layer).map(|index| format!("L{}", index + 1))
}

fn controlled(input: &Input) -> Vec<Controlled> {
    let Some(project) = input.project else { return Vec::new() };
    let stack = copper_stack(input.board.copper_layer_count);
    let classes: Vec<(String, &str)> = std::iter::once(&input.settings.default_net_class)
        .chain(input.settings.net_classes.values())
        .map(|class| (class.name(), class.tuning_profile.as_str()))
        .filter(|(_, profile)| !profile.is_empty())
        .collect();
    read_tuning_profiles(project)
        .into_iter()
        .filter(|profile| profile.target_impedance > 0.0)
        .filter_map(|profile| {
            let users: Vec<String> = classes.iter().filter(|(_, used)| *used == profile.profile_name).map(|(name, _)| name.clone()).collect();
            if users.is_empty() {
                return None;
            }
            let differential = profile.type_ == ProfileType::Differential;
            let mut runs: Vec<Run> = Vec::new();
            for entry in profile.track_propagation_entries.iter().filter(|entry| entry.width > 0 && entry.signal_layer != UNDEFINED_LAYER) {
                let Some(label) = layer_label(&stack, entry.signal_layer) else { continue };
                let gap = (differential && entry.diff_pair_gap > 0).then_some(entry.diff_pair_gap);
                match runs.iter_mut().find(|run| run.width == entry.width && run.gap == gap) {
                    Some(run) => run.layers.push(label),
                    None => runs.push(Run { layers: vec![label], width: entry.width, gap }),
                }
            }
            Some(Controlled { ohms: profile.target_impedance, differential, classes: users, runs })
        })
        .collect()
}

fn same_stackup(preset: &Preset, board: &Board) -> bool {
    let stackup = board_stackup(board);
    let copper: Vec<i32> = stackup.items.iter().filter(|item| item.item_type == StackupItemType::Copper).map(|item| item.sublayers.iter().map(|sublayer| sublayer.thickness).sum()).collect();
    if copper != preset.copper {
        return false;
    }
    let between: Vec<_> = stackup.items.iter().filter(|item| item.item_type == StackupItemType::Dielectric).collect();
    between.len() == preset.between.len()
        && between.iter().zip(preset.between).all(|(item, dielectric)| {
            let thickness: i32 = item.sublayers.iter().map(|sublayer| sublayer.thickness).sum();
            item.sublayers.len() == 1 && item.sublayers[0].material == dielectric.material && thickness == dielectric.thickness && (item.type_name == "core") == dielectric.core
        })
}

fn layer_table(board: &Board) -> String {
    let rows: Vec<Vec<String>> = board_stackup(board)
        .items
        .iter()
        .filter(|item| matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric))
        .map(|item| {
            let thickness: i32 = item.sublayers.iter().map(|sublayer| sublayer.thickness).sum();
            let name = if item.item_type == StackupItemType::Copper { item.layer.name() } else { format!("Dielectric {}", item.dielectric_layer_id) };
            let material = item.sublayers.iter().map(|sublayer| sublayer.material.as_str()).filter(|material| is_prm_specified(material)).collect::<Vec<_>>().join(" + ");
            vec![name, item.type_name.clone(), material, millimetres(thickness)]
        })
        .collect();
    table(&["Layer", "Type", "Material", "Thickness (mm)"], &rows)
}

struct FinePitch {
    pitch: i32,
    first: String,
    parts: usize,
}

fn fine_pitch(board: &Board) -> Option<FinePitch> {
    let mut found: Option<FinePitch> = None;
    for footprint in &board.footprints {
        let pads: Vec<_> = footprint.pads.iter().filter(|pad| matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn)).collect();
        let mut closest: Option<f64> = None;
        for (at, pad) in pads.iter().enumerate() {
            for other in &pads[at + 1..] {
                let distance = (f64::from(pad.pos.x) - f64::from(other.pos.x)).hypot(f64::from(pad.pos.y) - f64::from(other.pos.y));
                if pad.number != other.number && distance >= 200_000.0 && distance <= f64::from(FINE_PITCH) {
                    closest = Some(closest.map_or(distance, |old| old.min(distance)));
                }
            }
        }
        let Some(closest) = closest else { continue };
        let pitch = closest.round() as i32;
        match &mut found {
            Some(known) => {
                known.parts += 1;
                if pitch < known.pitch {
                    known.pitch = pitch;
                    known.first = footprint.reference().to_string();
                }
            }
            None => found = Some(FinePitch { pitch, first: footprint.reference().to_string(), parts: 1 }),
        }
    }
    found
}

struct Removed {
    vias: usize,
    pads: usize,
}

fn removed_pads(board: &Board) -> Removed {
    let vias = board.tracks.iter().filter(|item| matches!(item, BoardTrack::Via(via) if via.padstack.remove_unconnected())).count();
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.attribute == PadAttrib::Pth && pad.padstack.remove_unconnected()).count();
    Removed { vias, pads }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn sheet_value(sheet: &[(&'static str, String)], label: &str) -> Option<String> {
    sheet.iter().find(|(found, _)| *found == label).map(|(_, text)| text.clone()).filter(|text| text != "not set")
}

fn listed_with_rest(named: &[String], count: usize) -> String {
    if count > named.len() { format!("{}, and {} more", named.join(", "), count - named.len()) } else { named.join(", ") }
}

fn preset_copper(preset: &Preset) -> Copper {
    let outer = preset.copper[0];
    let inner = if preset.copper.len() > 2 { preset.copper[1..preset.copper.len() - 1].iter().copied().max().unwrap_or(outer) } else { outer };
    Copper { layers: preset.copper.len() as i32, outer, inner }
}

fn is_flat(finish: &str) -> bool {
    let name = finish.to_ascii_uppercase();
    ["ENIG", "OSP", "ENEPIG", "IMMERSION"].iter().any(|flat| name.contains(flat))
}

fn listed(items: &[String]) -> String {
    if items.len() > LISTED {
        format!("{} and {} more", items[..LISTED].join(", "), items.len() - LISTED)
    } else {
        items.join(", ")
    }
}

fn settings_rows(input: &Input, sheet: &[(&'static str, String)], via_pads: &(usize, Vec<String>), controls: &[Controlled]) -> Vec<Vec<String>> {
    let board = input.board;
    let house = input.house;
    let bold = |text: &str| format!("**{text}**");
    let mut rows: Vec<Vec<String>> = Vec::new();
    let layers = format!("{} layers", board.copper_layer_count);
    let found = if board.design.has_stackup { PRESETS.iter().find(|preset| same_stackup(preset, board)) } else { None };
    match sheet_value(sheet, "Board thickness") {
        Some(_) => {
            let thickness = f64::from(found.map_or(board.design.board_thickness, |preset| preset.thickness())) / 1e6;
            let nearest = house.thicknesses_mm().iter().copied().reduce(|best, offered| if (offered - thickness).abs() < (best - thickness).abs() { offered } else { best });
            let (base, why) = match nearest {
                Some(offered) if (offered - thickness).abs() < NOMINAL => (trimmed(offered), String::new()),
                Some(offered) => (trimmed((thickness * 100.0).round() / 100.0), format!("{} does not offer it; nearest is {} mm", house.name(), trimmed(offered))),
                None => (trimmed((thickness * 100.0).round() / 100.0), String::new()),
            };
            rows.push(vec!["Layers and thickness".into(), bold(&format!("{layers}, {base} mm")), why]);
        }
        None => rows.push(vec!["Layers".into(), bold(&layers), String::new()]),
    }
    if board.design.has_stackup {
        match found {
            Some(preset) => {
                let origin = if preset.house == house { String::new() } else { format!("a {} stackup, not {}'s; ", preset.house.name(), house.name()) };
                rows.push(vec!["Stackup".into(), bold(preset.id), format!("{origin}{}. Published at {}", preset.name, preset.source)]);
            }
            None => rows.push(vec!["Stackup".into(), bold("custom, as in the table below"), "no house preset has these copper and dielectric thicknesses".into()]),
        }
        let copper = found.map_or_else(|| Copper::of(board), preset_copper);
        let weight = |thickness: i32| trimmed(((ounces(thickness) * 2.0).round() / 2.0).max(0.5));
        let value = if copper.layers > 2 { format!("{} oz outer, {} oz inner", weight(copper.outer), weight(copper.inner)) } else { format!("{} oz", weight(copper.outer)) };
        let why = if house.offers_weight(copper) { String::new() } else { format!("{} does not list this weight", house.name()) };
        rows.push(vec!["Copper weight".into(), bold(&value), why]);
    }
    if !controls.is_empty() || sheet_value(sheet, "Impedance control").is_some_and(|text| text == "yes") {
        let on = sheet_value(sheet, "Impedance control").is_some_and(|text| text == "yes");
        let targets: Vec<String> = controls
            .iter()
            .map(|control| {
                let runs: Vec<String> = control.runs.iter().map(|run| format!("on {} ({})", run.layers.join("/"), control.run_text(run))).collect();
                format!("{} {}", control.name(), runs.join(", "))
            })
            .collect();
        let why = if controls.is_empty() {
            "the stackup asks for controlled impedance, and no net class sets a target".to_string()
        } else {
            let classes: Vec<String> = controls.iter().flat_map(|control| control.classes.iter().cloned()).collect();
            let named = format!("set by the tuning profile of net class {}", classes.join(", "));
            if on { named } else { format!("{named}, but the stackup does not ask for controlled impedance") }
        };
        let value = match (on, targets.is_empty()) {
            (true, true) => "Yes".to_string(),
            (true, false) => format!("Yes, {}", targets.join("; ")),
            (false, _) => format!("No (targets: {})", targets.join("; ")),
        };
        rows.push(vec!["Impedance control".into(), bold(&value), why]);
    }
    let found = smallest(board);
    if let (Some(diameter), Some(drill)) = (found.via_diameter, found.via_drill) {
        let (count, named) = via_pads;
        let size = format!("{} mm pad, {} mm drill", millimetres(diameter), millimetres(drill));
        if *count > 0 {
            let why = format!("{} inside pads ({}); an unfilled via lets solder run down the barrel", counted(*count, "via sits", "vias sit"), listed_with_rest(named, *count));
            rows.push(vec!["Via process".into(), bold(&format!("{size}, epoxy-filled and capped")), why]);
        } else {
            rows.push(vec!["Smallest via".into(), bold(&size), String::new()]);
        }
    }
    let finish = sheet_value(sheet, "Surface finish").filter(|name| !name.eq_ignore_ascii_case("none"));
    match (fine_pitch(board), finish) {
        (Some(fine), finish) => {
            let reason = format!("{} with pads at {} mm pitch or finer (finest {})", counted(fine.parts, "part", "parts"), millimetres(fine.pitch), fine.first);
            match finish {
                Some(current) if is_flat(&current) => rows.push(vec!["Surface finish".into(), bold(&current), format!("{reason}; a flat finish keeps those pads even")]),
                Some(current) => rows.push(vec!["Surface finish".into(), bold(FLAT_FINISH), format!("{reason}; a flat finish keeps those pads even. The board sets {current}, which leaves them uneven")]),
                None => rows.push(vec!["Surface finish".into(), bold(FLAT_FINISH), format!("{reason}; a flat finish keeps those pads even. The board sets no finish")]),
            }
        }
        (None, Some(finish)) => rows.push(vec!["Surface finish".into(), bold(&finish), String::new()]),
        (None, None) => {}
    }
    if let Some(size) = sheet_value(sheet, "Board size") {
        rows.push(vec!["Board size".into(), bold(&size), "from Edge.Cuts".into()]);
    }
    rows
}

fn order_note(removed: &Removed, via_pads: &(usize, Vec<String>), controls: &[Controlled]) -> Vec<String> {
    let mut lines = Vec::new();
    if removed.vias + removed.pads > 0 {
        let mut what = Vec::new();
        if removed.vias > 0 {
            what.push(counted(removed.vias, "via", "vias"));
        }
        if removed.pads > 0 {
            what.push(counted(removed.pads, "through-hole pad", "through-hole pads"));
        }
        lines.push(format!("Inner-layer non-functional pads are intentionally removed on {}. Do not add them back.", what.join(" and ")));
    }
    if via_pads.0 > 0 {
        lines.push(format!("{} inside pads. Fill them with epoxy and cap them.", counted(via_pads.0, "via sits", "vias sit")));
    }
    if !controls.is_empty() {
        lines.push("Trace widths on the controlled layers are solved for the stackup above. Keep them, or send the changed widths back for a check before production.".to_string());
    }
    lines
}

fn keepouts(board: &Board) -> Vec<String> {
    let stack = copper_stack(board.copper_layer_count);
    board
        .zones
        .iter()
        .filter(|zone| zone.is_rule_area && zone.do_not_allow_zone_fills)
        .filter_map(|zone| {
            let layers: Vec<String> = stack.iter().filter(|layer| zone.layers.contains(**layer)).filter_map(|layer| layer_label(&stack, *layer)).collect();
            let chain = zone.outline.first()?;
            if layers.is_empty() || chain.points.is_empty() {
                return None;
            }
            let (mut low, mut high) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
            for point in &chain.points {
                low = (low.0.min(point.x), low.1.min(point.y));
                high = (high.0.max(point.x), high.1.max(point.y));
            }
            let name = if zone.name.is_empty() { "copper keepout".to_string() } else { zone.name.clone() };
            Some(format!("{name} on {}: {} x {} mm stays cut out", layers.join("/"), millimetres(high.0 - low.0), millimetres(high.1 - low.1)))
        })
        .collect()
}

fn cam_checks(input: &Input, removed: &Removed, via_pads: &(usize, Vec<String>), controls: &[Controlled]) -> Vec<String> {
    let found = smallest(input.board);
    let mut lines = Vec::new();
    if let (Some(diameter), Some(drill)) = (found.via_diameter, found.via_drill) {
        let filled = if via_pads.0 > 0 { ", and the vias in pads are filled and capped" } else { "" };
        lines.push(format!("Via pads are still {} mm and via drills {} mm, not enlarged{filled}.", millimetres(diameter), millimetres(drill)));
    }
    for control in controls {
        for run in &control.runs {
            lines.push(format!("{} on {} is still {}.", control.name(), run.layers.join("/"), control.run_text(run)));
        }
    }
    if removed.vias > 0 {
        lines.push(format!("Inner layers have no pads at the {}.", counted(removed.vias, "via that removes unused layers", "vias that remove unused layers")));
    }
    let cutouts = keepouts(input.board);
    let extra = cutouts.len().saturating_sub(LISTED);
    lines.extend(cutouts.into_iter().take(LISTED).map(|text| format!("{text}.")));
    if extra > 0 {
        lines.push(format!("{extra} more copper keepouts are unchanged."));
    }
    lines
}

fn file_rows(input: &Input) -> Vec<Vec<String>> {
    let written = &input.written;
    let assembly = input.assembly;
    let mut rows = vec![
        vec![written.zip.clone(), format!("{} Gerber and drill {}, the upload for {}", written.zipped, if written.zipped == 1 { "file" } else { "files" }, input.house.name())],
        vec!["gerbers/".to_string(), "the same files, loose".to_string()],
        vec![written.bom.clone(), format!("bill of materials, {}", counted(assembly.bom_lines, "line", "lines"))],
        vec![written.cpl.clone(), format!("component placements, {}", counted(assembly.placements, "part", "parts"))],
        vec![written.order.clone(), "the order form fields as plain text".to_string()],
        vec![written.preflight.clone(), "preflight sheet: every produced layer and the checks".to_string()],
        vec![written.sides[0].clone(), "top side picture".to_string()],
        vec![written.sides[1].clone(), "bottom side picture".to_string()],
        vec![written.report.clone(), "the checks and file hashes as JSON".to_string()],
    ];
    rows.push(vec![written.fabrication.clone(), "this file".to_string()]);
    rows
}

fn assembly_table(input: &Input) -> Option<String> {
    let assembly = input.assembly;
    if !input.house.assembles() || assembly.rows.is_empty() {
        return None;
    }
    let with_mpn = assembly.rows.iter().any(|row| !row.mpn.is_empty());
    let with_lcsc = assembly.rows.iter().any(|row| !row.lcsc.is_empty());
    let mut header = vec!["Refs", "Value", "Footprint"];
    if with_mpn {
        header.push("MPN");
    }
    if with_lcsc {
        header.push("LCSC");
    }
    let rows: Vec<Vec<String>> = assembly
        .rows
        .iter()
        .map(|row| {
            let mut cells = vec![row.designators.join(", "), row.value.clone(), row.footprint.clone()];
            if with_mpn {
                cells.push(row.mpn.clone());
            }
            if with_lcsc {
                cells.push(row.lcsc.clone());
            }
            cells
        })
        .collect();
    let mut text = table(&header, &rows);
    if !assembly.not_populated.is_empty() {
        text.push_str(&format!("\nNot fitted (DNP): {}.\n", assembly.not_populated.join(", ")));
    }
    Some(text)
}

pub fn render(input: &Input) -> String {
    let sheet = order_sheet(input.house, input.board, input.settings);
    let via_pads = via_pad_hits(input.board);
    let controls = controlled(input);
    let removed = removed_pads(input.board);
    let mut text = format!("# Fabrication: {}\n\nGenerated from `{}` for {}. Check each setting against the order form before you pay.\n\n", input.board_name.trim_end_matches(".kicad_pcb"), input.board_name, input.house.name());
    text.push_str("## Files\n\n");
    text.push_str(&table(&["File", "Content"], &file_rows(input)));
    text.push_str("\n## PCB order settings\n\n");
    text.push_str(&table(&["Setting", "Value", "Why"], &settings_rows(input, &sheet, &via_pads, &controls)));
    if input.board.design.has_stackup && !same_preset(input) {
        text.push_str("\n### Stackup\n\n");
        text.push_str(&layer_table(input.board));
    }
    let notes = order_note(&removed, &via_pads, &controls);
    if !notes.is_empty() {
        text.push_str("\n## Order note to the fab\n\n");
        text.push_str(&notes.iter().map(|note| format!("> {note}\n")).collect::<Vec<_>>().join(">\n"));
    }
    let checks = cam_checks(input, &removed, &via_pads, &controls);
    if !checks.is_empty() {
        text.push_str("\n## CAM check\n\nIf the fab sends modified production files, check these before approving:\n\n");
        for line in checks {
            text.push_str(&format!("- [ ] {line}\n"));
        }
        text.push_str("\nQuery any change to these features before you approve production.\n");
    }
    if let Some(section) = price_cliffs(input.cliffs) {
        text.push_str("\n## Price cliffs\n\n");
        text.push_str(&section);
    }
    if let Some(parts) = assembly_table(input) {
        text.push_str("\n## Assembly\n\n");
        text.push_str(&parts);
    }
    text
}

fn price_cliffs(cliffs: &[Cliff]) -> Option<String> {
    if cliffs.is_empty() {
        return None;
    }
    let mut kinds: Vec<_> = cliffs.iter().map(|cliff| cliff.kind).collect();
    kinds.sort();
    kinds.dedup();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for kind in kinds {
        let of: Vec<&Cliff> = cliffs.iter().filter(|cliff| cliff.kind == kind).collect();
        rows.extend(of.iter().take(LISTED).map(|cliff| vec![cliff.item.clone(), cliff.why.clone(), cliff.back.clone()]));
        if of.len() > LISTED {
            rows.push(vec![format!("{} more like these", of.len() - LISTED), of[0].why.clone(), of[0].back.clone()]);
        }
    }
    Some(format!("Each item below puts the order past the fab's standard price. Change it to drop back.\n\n{}", table(&["Item", "Why it costs more", "To drop back to the standard price"], &rows)))
}

fn same_preset(input: &Input) -> bool {
    PRESETS.iter().any(|preset| same_stackup(preset, input.board))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fab::house_rules::tests::board;

    const PROFILE: &str = r#"{"net_settings":{"meta":{"version":5},"classes":[{"name":"Default"},{"name":"USB","tuning_profile":"85 ohm differential"}]},
        "tuning_profiles":{"meta":{"version":0},"tuning_profiles_impedance_geometric":[{"profile_name":"85 ohm differential","type":1,"target_impedance":85.0,"enable_time_domain_tuning":false,
        "layer_entries":[
        {"signal_layer":"F.Cu","top_reference_layer":"UNDEFINED","bottom_reference_layer":"In1.Cu","width":100000,"diff_pair_gap":150000,"delay":0},
        {"signal_layer":"B.Cu","top_reference_layer":"In2.Cu","bottom_reference_layer":"UNDEFINED","width":100000,"diff_pair_gap":150000,"delay":0}],"via_overrides":[]}]}}"#;

    fn render_for(board: &Board, project: Option<&ProjectFile>) -> String {
        render_with(board, project, &[])
    }

    fn render_with(board: &Board, project: Option<&ProjectFile>, cliffs: &[Cliff]) -> String {
        let settings = NetSettings::load(project, &board.legacy);
        let name = |text: &str| text.to_string();
        let written = Written { zip: name("t-jlcpcb-gerbers.zip"), zipped: 9, bom: name("t-jlcpcb-bom.csv"), cpl: name("t-jlcpcb-cpl.csv"), order: name("t-jlcpcb-order.txt"), preflight: name("t-jlcpcb-preflight.png"), sides: [name("t-jlcpcb-top.png"), name("t-jlcpcb-bottom.png")], report: name("t-jlcpcb-report.json"), fabrication: name("t-jlcpcb-FABRICATION.md") };
        render(&Input { house: House::Jlcpcb, board, board_name: "t.kicad_pcb", settings: &settings, project, assembly: &Assembly::default(), cliffs, written })
    }

    #[test]
    fn a_differential_profile_gives_its_target_width_and_gap_on_the_layers_it_names() {
        let part = "(footprint \"QFN\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-000000000011\") (at 20 15) \
                    (property \"Reference\" \"U1\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"bbbbbbbb-0000-4000-8000-000000000012\")) \
                    (pad \"1\" smd rect (at 0 0) (size 0.2 0.5) (layers \"F.Cu\")) (pad \"2\" smd rect (at 0.5 0) (size 0.2 0.5) (layers \"F.Cu\")))";
        let (_, mut board) = board("fabmd-impedance", Some("jlcpcb-4-7628"), &[part]);
        board.design.stackup.has_dielectric_constrains = true;
        board.design.stackup.finish_type = "HAL lead-free".into();
        let project = ProjectFile::load(PROFILE).unwrap();
        let text = render_for(&board, Some(&project));
        let want = "85 ohm differential on L1/L4 (0.1 mm width, 0.15 mm gap)";
        assert!(text.contains(&format!("| Impedance control | **Yes, {want}** | set by the tuning profile of net class USB |")), "{text}");
        assert!(text.contains("- [ ] 85 ohm differential on L1/L4 is still 0.1 mm width, 0.15 mm gap."), "{text}");
        assert!(text.contains("| Stackup | **jlcpcb-4-7628** |"), "{text}");
        assert!(text.contains("| Layers and thickness | **4 layers, 1.6 mm** |"), "{text}");
        assert!(text.contains("| Copper weight | **1 oz outer, 0.5 oz inner** |"), "{text}");
        assert!(text.contains("| Surface finish | **ENIG** | 1 part with pads at 0.5 mm pitch or finer (finest U1); a flat finish keeps those pads even. The board sets HAL lead-free, which leaves them uneven |"), "{text}");
    }

}
