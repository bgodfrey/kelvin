use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::geom::V2;
use crate::pcb::export::place_file_exporter::PlaceFileExporter;
use crate::pcb::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::layer::B_CU;
use crate::pcb::pad::PadAttrib;
use crate::pcb::text::FieldId;
use crate::pcb::text_vars::field_shown_text;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::board::Board;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::house::House;
use super::rotations;

const TOOLKIT_NUMBER_FIELDS: &[&str] = &[
    "LCSC Part #", "LCSC Part", "LCSC PN", "LCSC P/N", "LCSC Part No.", "LCSC Part Number",
    "JLCPCB Part #", "JLCPCB Part", "JLCPCB PN", "JLCPCB P/N", "JLCPCB Part No.", "JLCPCB Part Number",
    "LCSC", "JLC",
];
const TOOLKIT_FALLBACK_FIELD: &str = "MPN";
const LCSC_KEYS: &[&str] = &["lcscpart", "lcscpartnumber", "lcscpn", "lcscpartno", "jlcpcbpart", "jlcpcbpartnumber", "jlcpcbpn", "jlcpcbpartno", "jlcpcb", "jlcpn"];
const MPN_KEYS: &[&str] = &["mpn", "manufacturerpartnumber", "mfgpart", "mfrpn", "mfgpartnumber", "mfrpartnumber", "partnumber", "pn", "manufacturerpart", "mfrpart", "mfgpn"];
const MANUFACTURER_KEYS: &[&str] = &["manufacturer", "mfg", "mfr", "mfrname", "manufacturername"];
const ROTATION_KEYS: &[&str] = &["ftrotationoffset", "rotationoffset", "rotoffset"];
const OFFSET_KEYS: &[&str] = &["ftpositionoffset", "positionoffset", "posoffset"];
const ORIGIN_KEYS: &[&str] = &["ftorigin", "origin"];
const SIDE_KEYS: &[&str] = &["ftlayeroverride", "layeroverride"];
const DISTINGUISHING: &[&[&str]] = &[&["tolerance"], &["voltage", "voltagerating", "ratedvoltage"], &["dielectric", "temperaturecoefficient", "tempco"], &["power", "powerrating", "wattage"]];
const ROW_LIMIT: usize = 200;
const UTF8_MARK: &str = "\u{feff}";

#[derive(Debug, Clone)]
pub struct Part {
    pub index: usize,
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub library: String,
    pub description: String,
    pub bottom: bool,
    pub smd: bool,
    pub through_hole: bool,
    pub has_pads: bool,
    pub dnp: bool,
    pub excluded_from_bom: bool,
    pub excluded_from_pos: bool,
    pub lcsc: String,
    pub mpn: String,
    pub manufacturer: String,
    pub named: Vec<(String, String)>,
    pub fields: BTreeMap<String, String>,
    pub anchor: V2,
    pub pad_center: V2,
    pub orient: f64,
}

impl Part {
    fn field(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|key| self.fields.get(*key)).map(String::as_str).filter(|value| !value.trim().is_empty())
    }

    fn turns_itself(&self) -> bool {
        self.library == crate::parts::LIBRARY_NICKNAME && self.field(&["ftrotationoffset"]).is_some()
    }

    fn table_correction(&self) -> Option<rotations::Correction> {
        if self.turns_itself() { None } else { rotations::lookup(&self.footprint, &self.library) }
    }

    fn distinguishing(&self) -> Vec<String> {
        DISTINGUISHING.iter().filter_map(|keys| self.field(keys)).map(|value| value.trim().to_string()).filter(|value| !value.is_empty()).collect()
    }

    fn is_polar(&self) -> bool {
        const POLAR_PACKAGES: &[&str] = &["SOT", "SOIC", "SSOP", "TSSOP", "QFN", "QFP", "DFN", "BGA", "LGA", "SOD", "SMA", "SMB", "SMC"];
        if ["U", "Q", "D", "IC", "LED"].iter().any(|prefix| self.reference.starts_with(prefix)) {
            return true;
        }
        let footprint = self.footprint.to_ascii_uppercase();
        POLAR_PACKAGES.iter().any(|name| footprint.contains(name))
    }

    fn named_field(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|(found, _)| found.trim().eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    fn lcsc_number(&self) -> &str {
        TOOLKIT_NUMBER_FIELDS.iter().find_map(|name| self.named_field(name)).or_else(|| self.field(LCSC_KEYS)).unwrap_or("")
    }

    fn jlc_number(&self) -> &str {
        match self.lcsc.as_str() {
            "" => self.named_field(TOOLKIT_FALLBACK_FIELD).unwrap_or(""),
            number => number,
        }
    }

    pub fn kind(&self) -> &'static str {
        match (self.smd, self.through_hole) {
            (true, false) => "SMD",
            (false, true) => "Thru-hole",
            (true, true) => "Mixed",
            (false, false) => "Other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Placement {
    pub designator: String,
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub bottom: bool,
}

#[derive(Debug, Clone)]
pub struct BomRow {
    pub designators: Vec<String>,
    pub value: String,
    pub footprint: String,
    pub mpn: String,
    pub lcsc: String,
}

impl BomRow {
    fn of(group: &Group) -> BomRow {
        let part = group.part;
        BomRow { designators: group.designators.clone(), value: part.value.clone(), footprint: part.footprint.clone(), mpn: part.mpn.clone(), lcsc: part.lcsc.clone() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Assembly {
    pub rows: Vec<BomRow>,
    pub bom: String,
    pub cpl: String,
    pub bom_lines: usize,
    pub placements: usize,
    pub missing_part_numbers: Vec<String>,
    pub odd_part_numbers: Vec<String>,
    pub duplicates: Vec<String>,
    pub unannotated: Vec<String>,
    pub not_populated: Vec<String>,
    pub left_out: Vec<String>,
    pub not_placed: Vec<String>,
    pub ambiguous: Vec<String>,
    pub rotated: Vec<String>,
    pub rotation_unchecked: Vec<String>,
}

fn normalized(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn schematic_of(board_path: &Path) -> Option<PathBuf> {
    let named = board_path.with_extension("kicad_sch");
    if named.is_file() {
        return Some(named);
    }
    let project = board_path.with_extension("kicad_pro");
    let text = std::fs::read_to_string(&project).ok()?;
    let name = project.file_stem()?.to_string_lossy();
    let dir = project.parent()?;
    crate::sch::project_top_level_sheets(&text, dir, &name).into_iter().map(|sheet| dir.join(sheet.file_name)).find(|file| file.is_file())
}

fn schematic_fields(board_path: &Path) -> HashMap<String, Vec<(String, String)>> {
    let Some(schematic) = schematic_of(board_path) else { return HashMap::new() };
    let Ok(netlist) = crate::pcb::drc::job::schematic_netlist(&schematic) else { return HashMap::new() };
    netlist.components.into_iter().map(|component| (component.reference, component.fields)).collect()
}

fn pad_center(footprint: &Footprint, max_error: i32) -> V2 {
    if footprint.pads.is_empty() {
        return footprint.pos;
    }
    let angle = footprint.orient.degrees();
    let mut upright = footprint.clone();
    let turned = angle % 90.0 != 0.0 && crate::pcb::footprint_rotate::set_footprint_orientation(&mut upright, EdaAngle(0.0), max_error);
    let mut bounds = crate::pcb::item_bbox::pad_bbox(&upright.pads[0], max_error);
    for pad in &upright.pads[1..] {
        bounds.merge(&crate::pcb::item_bbox::pad_bbox(pad, max_error));
    }
    let center = bounds.center();
    let center = V2::new(center.x as i32, center.y as i32);
    if !turned {
        return center;
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let (x, y) = (f64::from(center.x - footprint.pos.x), f64::from(center.y - footprint.pos.y));
    V2::new(footprint.pos.x + (x * cos + y * sin).round() as i32, footprint.pos.y + (-x * sin + y * cos).round() as i32)
}

pub fn parts(board: &Board, board_path: &Path) -> Vec<Part> {
    let schematic = schematic_fields(board_path);
    let mut parts: Vec<Part> = board
        .footprints
        .iter()
        .enumerate()
        .map(|(index, footprint)| {
            let reference = footprint.reference().to_string();
            let mut fields = BTreeMap::new();
            let mut named = Vec::new();
            for (name, value) in schematic.get(&reference).into_iter().flatten() {
                if !value.trim().is_empty() {
                    fields.insert(normalized(name), value.trim().to_string());
                    named.push((name.clone(), value.trim().to_string()));
                }
            }
            let mut value = footprint.value().to_string();
            let mut description = footprint.lib_description.clone();
            for field in &footprint.fields {
                let name = field.name();
                let text = field_shown_text(board, footprint, field, 0);
                match name.as_str() {
                    "Value" => value = text.clone(),
                    "Description" if !text.trim().is_empty() => description = text.clone(),
                    _ => {}
                }
                if !text.trim().is_empty() {
                    fields.insert(normalized(&name), text.trim().to_string());
                    named.push((name, text.trim().to_string()));
                }
            }
            let mut part = Part {
                index,
                reference,
                value,
                footprint: footprint.fpid.item.clone(),
                library: footprint.fpid.library.clone(),
                description,
                bottom: footprint.layer == B_CU,
                smd: footprint.attributes & FP_SMD != 0,
                through_hole: footprint.attributes & FP_THROUGH_HOLE != 0,
                has_pads: footprint.pads.iter().any(|pad| pad.attribute != PadAttrib::Npth),
                dnp: footprint.dnp_for_variant(&board.current_variant),
                excluded_from_bom: footprint.excluded_from_bom_for_variant(&board.current_variant),
                excluded_from_pos: footprint.excluded_from_pos_files_for_variant(&board.current_variant),
                lcsc: String::new(),
                mpn: String::new(),
                manufacturer: String::new(),
                named,
                fields,
                anchor: footprint.pos,
                pad_center: pad_center(footprint, board.design.max_error),
                orient: footprint.orient.degrees(),
            };
            part.lcsc = part.lcsc_number().to_string();
            part.mpn = part.field(MPN_KEYS).unwrap_or("").to_string();
            part.manufacturer = part.field(MANUFACTURER_KEYS).unwrap_or("").to_string();
            part.dnp |= part.value.eq_ignore_ascii_case("dnp") || part.fields.contains_key("dnp");
            part
        })
        .collect();
    parts.sort_by(|a, b| str_num_cmp_ignore_case(&a.reference, &b.reference));
    parts
}

fn number(value: f64) -> String {
    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" { "0".to_string() } else { text }
}

pub fn jlc_placement(part: &Part) -> Result<Placement, String> {
    let mut anchor = part.smd;
    match part.field(ORIGIN_KEYS).map(|text| text.trim().to_ascii_lowercase()).as_deref() {
        Some("anchor") => anchor = true,
        Some("center") => anchor = false,
        _ => {}
    }
    let origin = if anchor { part.anchor } else { part.pad_center };
    let bottom = match part.field(SIDE_KEYS).and_then(|text| text.chars().next()) {
        Some('b' | 'B') => true,
        Some('t' | 'T') => false,
        _ => part.bottom,
    };
    let number_field = |text: &str| text.trim().parse::<f64>().map_err(|_| format!("{}: '{text}' is not a number", part.reference));
    let turn = part.field(ROTATION_KEYS).map(number_field).transpose()?.unwrap_or(0.0);
    let (mut dx, mut dy) = match part.field(OFFSET_KEYS) {
        Some(text) => {
            let (x, y) = text.split_once(',').ok_or_else(|| format!("{}: position offset '{text}' is not 'x,y'", part.reference))?;
            (number_field(x)?, number_field(y)?)
        }
        None => (0.0, 0.0),
    };
    let correction = part.table_correction().unwrap_or_default();
    dx += correction.offset.0;
    dy += correction.offset.1;
    let (sin, cos) = part.orient.to_radians().sin_cos();
    let (ox, oy) = if bottom { (dx * cos + dy * sin, dx * sin - dy * cos) } else { (dx * cos - dy * sin, dx * sin + dy * cos) };
    let facing = if bottom { 180.0 - part.orient } else { part.orient };
    Ok(Placement {
        designator: part.reference.clone(),
        x: f64::from(origin.x) / 1e6 + ox,
        y: -f64::from(origin.y) / 1e6 + oy,
        rotation: (facing + correction.rotation + turn).rem_euclid(360.0),
        bottom,
    })
}

fn jlc_footprint_name(name: &str) -> String {
    static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"^(\w*_SMD:)?\w{1,4}_(\d+)_\d+Metric.*$").expect("the pattern compiles"));
    pattern.replace(name, "${2}").into_owned()
}

pub(super) fn value_key(value: &str) -> String {
    value.chars().flat_map(|c| if c == 'm' { vec![c] } else { c.to_uppercase().collect() }).collect()
}

fn annotated(reference: &str) -> bool {
    !reference.is_empty() && !reference.contains(['?', '*'])
}

struct Selection<'a> {
    parts: Vec<(String, &'a Part)>,
    report: Assembly,
}

fn select<'a>(parts: &'a [Part], keep: impl Fn(&Part) -> bool) -> Selection<'a> {
    let mut report = Assembly::default();
    let chosen: Vec<&Part> = parts
        .iter()
        .filter(|part| {
            if part.dnp {
                report.not_populated.push(part.reference.clone());
                return false;
            }
            let kept = !part.excluded_from_bom && part.has_pads && keep(part);
            if !kept && part.has_pads {
                report.left_out.push(part.reference.clone());
            }
            kept
        })
        .collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for part in &chosen {
        *count.entry(part.reference.to_uppercase()).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    let parts = chosen
        .into_iter()
        .map(|part| {
            let key = part.reference.to_uppercase();
            if !annotated(&part.reference) {
                report.unannotated.push(part.reference.clone());
            }
            if count[&key] < 2 {
                return (part.reference.clone(), part);
            }
            let nth = seen.entry(key).or_default();
            *nth += 1;
            if *nth == 1 {
                report.duplicates.push(part.reference.clone());
            }
            (format!("{}_{nth}", part.reference), part)
        })
        .collect();
    Selection { parts, report }
}

struct Group<'a> {
    designators: Vec<String>,
    part: &'a Part,
}

fn grouped<'a>(parts: &[(String, &'a Part)], key: impl Fn(&Part) -> Vec<String>) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    let mut open: HashMap<Vec<String>, usize> = HashMap::new();
    for (designator, part) in parts {
        let key = key(part);
        match open.get(&key) {
            Some(&at) if groups[at].designators.len() < ROW_LIMIT => groups[at].designators.push(designator.clone()),
            _ => {
                open.insert(key, groups.len());
                groups.push(Group { designators: vec![designator.clone()], part });
            }
        }
    }
    groups
}

fn jlc(board_parts: &[Part], smd_only: bool) -> Result<Assembly, String> {
    let Selection { parts, mut report } = select(board_parts, |part| !part.excluded_from_pos && (!smd_only || part.smd));
    let groups = grouped(&parts, |part| {
        let mut key = vec![value_key(&part.value), jlc_footprint_name(&part.footprint)];
        key.extend(part.distinguishing());
        key.push(part.jlc_number().to_string());
        key
    });
    report.bom = format!("{UTF8_MARK}{}", super::csv_row(&["Comment", "Designator", "Footprint", "LCSC Part #"]));
    for group in &groups {
        let part = group.part;
        let distinguishing = part.distinguishing();
        let comment = if distinguishing.is_empty() { part.value.clone() } else { format!("{} {}", part.value, distinguishing.join(" ")) };
        report.bom.push_str(&super::csv_row(&[&comment, &group.designators.join(","), &jlc_footprint_name(&part.footprint), part.jlc_number()]));
    }
    report.bom_lines = groups.len();
    report.rows = groups.iter().map(BomRow::of).collect();
    let mut pairs = Vec::new();
    for (first_at, first) in groups.iter().enumerate() {
        for second in &groups[first_at + 1..] {
            let (a, b) = (first.part, second.part);
            if value_key(&a.value) == value_key(&b.value) && jlc_footprint_name(&a.footprint) == jlc_footprint_name(&b.footprint) && (a.jlc_number().is_empty() || b.jlc_number().is_empty()) {
                pairs.push(format!("{} and {} ({} {})", first.designators[0], second.designators[0], a.value, jlc_footprint_name(&a.footprint)));
            }
        }
    }
    report.ambiguous = pairs.iter().take(6).cloned().collect();
    if pairs.len() > 6 {
        report.ambiguous.push(format!("+{} more", pairs.len() - 6));
    }
    report.cpl = super::csv_row(&["Designator", "Mid X", "Mid Y", "Layer", "Rotation"]);
    for (designator, part) in &parts {
        let placement = jlc_placement(part)?;
        let correction = part.table_correction().unwrap_or_default();
        if correction.rotation != 0.0 || correction.offset != (0.0, 0.0) {
            report.rotated.push(format!("{designator} ({})", part.footprint));
        }
        if part.smd && part.has_pads && part.is_polar() && !part.turns_itself() && !rotations::matched(&part.footprint, &part.library) {
            report.rotation_unchecked.push(format!("{designator} ({})", part.footprint));
        }
        report.cpl.push_str(&super::csv_row(&[designator, &number(placement.x), &number(placement.y), if placement.bottom { "Bottom" } else { "Top" }, &number(placement.rotation)]));
        let found = part.jlc_number();
        if found.is_empty() {
            report.missing_part_numbers.push(designator.clone());
        } else if !found.strip_prefix('C').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())) {
            report.odd_part_numbers.push(format!("{designator}: {found}"));
        }
    }
    report.placements = parts.len();
    Ok(report)
}

fn generic(house: House, board: &Board, board_parts: &[Part], smd_only: bool) -> Assembly {
    let Selection { parts, mut report } = select(board_parts, |part| !smd_only || part.smd);
    let groups = grouped(&parts, |part| vec![value_key(&part.value), part.footprint.clone(), part.mpn.clone(), part.manufacturer.clone()]);
    let header: &[&str] = if house == House::Pcbway {
        &["Item #", "*Designator", "*Qty", "Manufacturer", "*Mfg Part #", "Description / Value", "*Package/Footprint", "Type", "Your Instructions / Notes"]
    } else {
        &["Item #", "Designator", "Qty", "Manufacturer", "Mfg Part #", "Description / Value", "Package/Footprint", "Type", "Notes"]
    };
    report.bom = format!("{UTF8_MARK}{}", super::csv_row(header));
    for (index, group) in groups.iter().enumerate() {
        let part = group.part;
        let description = match part.description.trim() {
            "" => part.value.clone(),
            text if part.value.trim().is_empty() => text.to_string(),
            text => format!("{} {text}", part.value),
        };
        report.bom.push_str(&super::csv_row(&[
            &(index + 1).to_string(),
            &group.designators.join(","),
            &group.designators.len().to_string(),
            &part.manufacturer,
            &part.mpn,
            &description,
            &part.footprint,
            part.kind(),
            "",
        ]));
    }
    report.bom_lines = groups.len();
    report.rows = groups.iter().map(BomRow::of).collect();
    for (designator, part) in &parts {
        if part.mpn.is_empty() {
            report.missing_part_numbers.push(designator.clone());
        }
    }
    report.not_placed = parts.iter().filter(|(_, part)| part.excluded_from_pos).map(|(designator, _)| designator.clone()).collect();
    let fitted = fitted_only(board, &parts);
    let mut exporter = PlaceFileExporter::new(&fitted, true, smd_only, false, true, false, true, true, true, false, false);
    exporter.set_variant(&board.current_variant);
    report.cpl = exporter.gen_position_data();
    report.placements = exporter.footprint_count();
    report
}

fn fitted_only(board: &Board, parts: &[(String, &Part)]) -> Board {
    let designators: HashMap<usize, &str> = parts.iter().map(|(designator, part)| (part.index, designator.as_str())).collect();
    let mut fitted = board.clone();
    fitted.footprints = board
        .footprints
        .iter()
        .enumerate()
        .filter_map(|(index, footprint)| {
            let designator = designators.get(&index)?;
            let mut footprint = footprint.clone();
            if footprint.reference() != *designator {
                if let Some(field) = footprint.fields.iter_mut().find(|field| field.id == FieldId::Reference) {
                    field.text.base.text = designator.to_string();
                }
            }
            Some(footprint)
        })
        .collect();
    fitted
}

pub fn assembly(house: House, board: &Board, parts: &[Part], smd_only: bool) -> Result<Assembly, String> {
    match house {
        House::Jlcpcb => jlc(parts, smd_only),
        House::Pcbway | House::Oshpark => Ok(generic(house, board, parts, smd_only)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(reference: &str, orient: f64, bottom: bool, footprint: &str) -> Part {
        Part {
            index: 0,
            reference: reference.into(),
            value: "10k".into(),
            footprint: footprint.into(),
            library: String::new(),
            description: String::new(),
            bottom,
            smd: true,
            through_hole: false,
            has_pads: true,
            dnp: false,
            excluded_from_bom: false,
            excluded_from_pos: false,
            lcsc: "C25804".into(),
            mpn: String::new(),
            manufacturer: String::new(),
            named: Vec::new(),
            fields: BTreeMap::new(),
            anchor: V2::new(10_000_000, 20_000_000),
            pad_center: V2::new(11_000_000, 20_000_000),
            orient,
        }
    }

    #[test]
    fn jlc_rotation_follows_the_community_toolkit() {
        let top = jlc_placement(&part("Q1", 90.0, false, "SOT-23")).unwrap();
        assert_eq!((top.x, top.y, top.rotation, top.bottom), (10.0, -20.0, 270.0, false));
        let bottom = jlc_placement(&part("U1", 90.0, true, "SOIC-8_3.9x4.9mm_P1.27mm")).unwrap();
        assert_eq!(bottom.rotation, 0.0);
        let mut shifted = part("J1", 90.0, false, "R_0402_1005Metric");
        shifted.smd = false;
        shifted.fields.insert("ftpositionoffset".into(), "1,0".into());
        let placed = jlc_placement(&shifted).unwrap();
        assert!((placed.x - 11.0).abs() < 1e-9 && (placed.y + 19.0).abs() < 1e-9);
    }

    #[test]
    fn imported_parts_turn_by_their_own_offset_not_the_table() {
        let mut imported = part("U1", 0.0, false, "SOT-23-6_L2.9-W1.6-P0.95-LS2.8-BL");
        imported.library = crate::parts::LIBRARY_NICKNAME.into();
        assert_eq!(jlc_placement(&imported).unwrap().rotation, 180.0, "an import from 0.2.0 has no turn of its own and keeps the table");
        imported.fields.insert(normalized("ft_rotation_offset"), "0".into());
        assert_eq!(jlc_placement(&imported).unwrap().rotation, 0.0);
        imported.fields.insert(normalized("ft_rotation_offset"), "270".into());
        assert_eq!(jlc_placement(&imported).unwrap().rotation, 270.0);
    }

    #[test]
    fn part_numbers_are_read_in_the_toolkits_order() {
        let mut part = part("R1", 0.0, false, "R_0402_1005Metric");
        let found = |part: &mut Part, named: &[(&str, &str)]| {
            part.named = named.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            part.fields = named.iter().map(|(name, value)| (normalized(name), value.to_string())).collect();
            part.lcsc = part.lcsc_number().to_string();
            part.jlc_number().to_string()
        };
        assert_eq!(found(&mut part, &[("LCSC", "C2"), ("LCSC Part #", "C1")]), "C1");
        assert_eq!(found(&mut part, &[("LCSC Part", "C4"), ("LCSC Part #", "C3")]), "C3");
        assert_eq!(found(&mut part, &[("JLCPCB P/N", "C5")]), "C5");
        assert_eq!(found(&mut part, &[("JLCPCB Part No.", "C6")]), "C6");
        assert_eq!(found(&mut part, &[("JLCPCB PN", "C7"), ("LCSC", "C8")]), "C7");
        assert_eq!(found(&mut part, &[("mpn", "RC0402")]), "RC0402");
        assert_eq!(found(&mut part, &[("MPN", "RC0402"), ("JLC", "C9")]), "C9");
    }

    #[test]
    fn values_group_without_regard_to_case_but_milli_stays_apart_from_mega() {
        let valued = |reference: &str, value: &str| {
            let mut part = part(reference, 0.0, false, "R_0402_1005Metric");
            part.value = value.to_string();
            part
        };
        let assembly = jlc(&[valued("R1", "10k"), valued("R2", "10K"), valued("R3", "1mR"), valued("R4", "1MR")], false).unwrap();
        assert_eq!(assembly.bom_lines, 3, "{}", assembly.bom);
        assert!(assembly.bom.contains("10k,\"R1,R2\",0402,C25804\r\n"), "{}", assembly.bom);
    }

    #[test]
    fn a_house_file_carries_a_value_as_the_board_holds_it() {
        let mut supply = part("R1", 0.0, false, "R_0402_1005Metric");
        supply.value = "+5V".to_string();
        let assembly = jlc(&[supply], false).unwrap();
        assert!(assembly.bom.contains("\r\n+5V,R1,"), "{}", assembly.bom);
    }

    #[test]
    fn every_preset_lists_the_same_fitted_parts_in_bom_and_placements() {
        let footprint = |n: u32, reference: &str, value: &str, attributes: &str, extra: &str| {
            format!(
                "(footprint \"R_0402_1005Metric\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-{n:012}\") (at {x} 5) (attr {attributes}) \
                 (property \"Reference\" \"{reference}\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-{r:012}\")) \
                 (property \"Value\" \"{value}\" (at 0 1 0) (layer \"F.Fab\") (uuid \"aaaaaaaa-0000-4000-8000-{v:012}\")) {extra} \
                 (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\")))",
                x = n * 2, r = n * 100 + 1, v = n * 100 + 2
            )
        };
        let logo = footprint(8, "LOGO1", "logo", "smd", "").replace("(pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\"))", "");
        let items = [
            footprint(1, "R1", "10k", "smd", ""),
            footprint(2, "R2", "DNP", "smd", ""),
            footprint(3, "R3", "10k", "smd", "(property \"dnp\" \"x\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"aaaaaaaa-0000-4000-8000-000000000303\"))"),
            footprint(4, "R4", "10k", "smd exclude_from_bom", ""),
            footprint(5, "R5", "10k", "smd exclude_from_pos_files", ""),
            footprint(6, "R6", "10k", "smd", ""),
            footprint(7, "R6", "10k", "smd", ""),
            logo,
        ];
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        let (path, board) = super::super::house_rules::tests::board("fitted", None, &items);
        let listed = parts(&board, &path);
        for house in House::ALL {
            let made = assembly(house, &board, &listed, false).unwrap();
            let designators = |text: &str, column: usize| {
                let mut found: Vec<String> = text.lines().skip(1).flat_map(|line| cells(line)[column].split(',').map(str::to_string).collect::<Vec<_>>()).collect();
                found.sort();
                found
            };
            let bom = designators(made.bom.trim_start_matches(UTF8_MARK), 1);
            let placed = designators(&made.cpl, 0);
            let expected: &[&str] = if house == House::Jlcpcb { &["R1", "R6_1", "R6_2"] } else { &["R1", "R5", "R6_1", "R6_2"] };
            assert_eq!(bom, expected, "{}: {}", house.id(), made.bom);
            assert_eq!(placed, ["R1", "R6_1", "R6_2"], "{}: {}", house.id(), made.cpl);
            assert_eq!(made.placements, 3);
        }
    }

    fn cells(line: &str) -> Vec<String> {
        let (mut cells, mut cell, mut quoted) = (Vec::new(), String::new(), false);
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => cells.push(std::mem::take(&mut cell)),
                _ => cell.push(c),
            }
        }
        cells.push(cell);
        cells
    }

    #[test]
    fn bom_rows_group_equal_parts_and_rename_duplicates() {
        let parts = [part("R1", 0.0, false, "R_0402_1005Metric"), part("R2", 0.0, false, "R_0402_1005Metric"), part("R2", 0.0, false, "R_0402_1005Metric")];
        let assembly = jlc(&parts, false).unwrap();
        assert_eq!(assembly.bom, "\u{feff}Comment,Designator,Footprint,LCSC Part #\r\n10k,\"R1,R2_1,R2_2\",0402,C25804\r\n");
        assert_eq!(assembly.duplicates, ["R2"]);
        assert!(assembly.cpl.contains("R2_2,10,-20,Top,0\r\n"));
    }

    #[test]
    fn two_resistors_that_differ_in_tolerance_are_two_bom_lines() {
        let resistor = |reference: &str, tolerance: &str| {
            let mut part = part(reference, 0.0, false, "R_0402_1005Metric");
            part.value = "47k".into();
            part.lcsc = String::new();
            part.fields.insert("tolerance".into(), tolerance.into());
            part
        };
        let assembly = jlc(&[resistor("R1", "1%"), resistor("R2", "5%")], false).unwrap();
        assert_eq!(assembly.bom, "\u{feff}Comment,Designator,Footprint,LCSC Part #\r\n47k 1%,R1,0402,\r\n47k 5%,R2,0402,\r\n");
        assert_eq!(assembly.ambiguous, ["R1 and R2 (47k 0402)"]);
    }

    #[test]
    fn the_same_distinguishing_values_still_merge() {
        let resistor = |reference: &str| {
            let mut part = part(reference, 0.0, false, "R_0402_1005Metric");
            part.value = "47k".into();
            part.lcsc = String::new();
            part.fields.insert("tolerance".into(), "1%".into());
            part
        };
        let assembly = jlc(&[resistor("R1"), resistor("R2")], false).unwrap();
        assert_eq!(assembly.bom_lines, 1, "{}", assembly.bom);
        assert!(assembly.bom.contains("47k 1%,\"R1,R2\",0402,\r\n"), "{}", assembly.bom);
    }

    #[test]
    fn a_polar_package_with_no_table_row_is_listed() {
        let mut chip = part("U4", 0.0, false, "BGA-144_10x10mm");
        chip.library = "Package_BGA".into();
        let resistor = part("R1", 0.0, false, "R_0402_1005Metric");
        let assembly = jlc(&[chip, resistor], false).unwrap();
        assert_eq!(assembly.rotation_unchecked, ["U4 (BGA-144_10x10mm)"]);
    }

    #[test]
    fn a_part_in_the_table_is_not_listed_as_unchecked() {
        let transistor = part("Q1", 0.0, false, "SOT-23");
        let assembly = jlc(&[transistor], false).unwrap();
        assert_eq!(assembly.rotation_unchecked, Vec::<String>::new());
        assert_eq!(assembly.rotated, ["Q1 (SOT-23)"]);
    }

    #[test]
    fn a_layout_named_differently_from_its_schematic_reads_the_fields_of_the_shared_sheet() {
        let dir = std::env::temp_dir().join(format!("kelvin-assembly-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.kicad_sch"), "").unwrap();
        std::fs::write(dir.join("debug.kicad_pro"), r#"{"meta":{"version":1},"schematic":{"top_level_sheets":[{"filename":"main.kicad_sch"}]}}"#).unwrap();
        assert_eq!(schematic_of(&dir.join("debug.kicad_pcb")), Some(dir.join("main.kicad_sch")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
