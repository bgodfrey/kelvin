mod ipc;
mod land;
mod schematic;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use ipc::{Density, Range};
pub(crate) use land::{explicit_land, package_land};
pub use land::{Package, paste_windows};
pub use schematic::Side;

use self::schematic::Draft;
use super::check::{Verification, verify};
use super::footprint::numbered_pads;
use super::symbol::{Dress, SymbolFields, set_fields};
use super::{FileWrite, LIBRARY_NICKNAME, PartError, PartLibrary, file_safe_name, write_all};
use crate::pcb::footprint::Footprint;
use crate::pcb::text::FieldId;
use crate::project::backup::sha256_hex;
use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::lib_symbol::{PinType, str_num_cmp};
use crate::sch::pin_type_token;

const MOST_UNITS: i32 = 64;
pub const EXAMPLE_SPEC: &str = include_str!("example.json");
const SPEC_FIELDS: &str = "A part spec is one JSON object. Sizes are millimetres; a size is a number or [min, max] from the datasheet drawing.

  name, mpn          text; give at least one
  manufacturer, description, datasheet, keywords, value
                     text
  reference          designator prefix, U when absent; R, C, L, D and LED parts get KiCad's standard symbol
  package            type, then the sizes of that type (square brackets: optional)
    chip             length width terminal [code polarized density]
    soic             pins pitch span body lead_length lead_width [family exposed_pad thermal_vias land density]
    sot              pins pitch span body lead_length lead_width [family land density]
    qfp              pins pitch span body lead_length lead_width [pins_x span_y family exposed_pad thermal_vias density]
    qfn              pins pitch span lead_length lead_width [pins_x span_y family exposed_pad thermal_vias density]
    bga              rows columns pitch body ball [pad depopulated density]
                     body and exposed_pad are [width, height]; density is most, nominal or least
                     thermal_vias is [columns, rows, drill] in the exposed pad, with a pad on B.Cu
                     land is {\"pad\": [length, width], \"spacing\": centre to centre of the two pad rows}, the
                     datasheet's recommended pads; span and the lead sizes are then not needed
    dip              pins pitch row_spacing body pad drill; down the left then up the right from pin 1 at top left
    connector        rows columns pitch body pad [row_pitch drill]; pads count row by row from the top
                     left, pin 1 at the origin; body and pad are [width, height]; drill makes them through-hole
  pins               every pad: number, name, type [side group unit]
                     side is left, right, top or bottom; pins of one group stay together; units start at 1";
const KINDS: [PinType; 12] = [
    PinType::Input,
    PinType::Output,
    PinType::Bidi,
    PinType::TriState,
    PinType::Passive,
    PinType::Nic,
    PinType::Unspecified,
    PinType::PowerIn,
    PinType::PowerOut,
    PinType::OpenCollector,
    PinType::OpenEmitter,
    PinType::Nc,
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinSpec {
    #[serde(default, deserialize_with = "text_or_number")]
    pub number: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub side: Option<Side>,
    #[serde(default)]
    pub group: String,
    pub unit: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mpn: String,
    #[serde(default)]
    pub manufacturer: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub datasheet: String,
    #[serde(default)]
    pub keywords: String,
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub value: String,
    pub package: Package,
    pub pins: Vec<PinSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CreateReport {
    pub name: String,
    pub symbol_id: String,
    pub footprint_id: String,
    pub units: i32,
    pub verification: Verification,
    pub notes: Vec<String>,
    pub written: Vec<PathBuf>,
}

fn text_or_number<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Written {
        Text(String),
        Number(u64),
    }
    Ok(match Written::deserialize(deserializer)? {
        Written::Text(text) if text.trim().is_empty() => return Err(serde::de::Error::custom("empty pin number; leave out every number for package order")),
        Written::Text(text) => text,
        Written::Number(number) => number.to_string(),
    })
}

fn bad(message: impl Into<String>) -> PartError {
    PartError::Spec(message.into())
}

pub fn spec_help() -> String {
    format!("{SPEC_FIELDS}\n                     type is one of {}\n\nExample:\n{EXAMPLE_SPEC}", KINDS.map(pin_type_token).join(", "))
}

pub fn parse_spec(text: &str) -> Result<PartSpec, PartError> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|error| bad(error.to_string()))
}

fn listed(numbers: &BTreeSet<String>) -> String {
    let mut sorted: Vec<&String> = numbers.iter().collect();
    sorted.sort_by(|a, b| str_num_cmp(a, b));
    let shown: Vec<&str> = sorted.iter().take(16).map(|number| number.as_str()).collect();
    let more = if sorted.len() > shown.len() { format!(" and {} more", sorted.len() - shown.len()) } else { String::new() };
    format!("{}{more}", shown.join(", "))
}

fn drafts(pins: &[PinSpec], footprint: &Footprint) -> Result<(Vec<Draft>, BTreeSet<String>), PartError> {
    if pins.is_empty() {
        return Err(bad("pins is empty; list every pin of the datasheet"));
    }
    let ordered = pins.iter().all(|pin| pin.number.is_empty());
    let mut unique = BTreeSet::new();
    let mut pads = numbered_pads(footprint).map(|pad| pad.number.as_str()).filter(|number| unique.insert(*number));
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    let mut drafted = Vec::new();
    for (index, pin) in pins.iter().enumerate() {
        let number = if ordered {
            pads.next().ok_or_else(|| bad(format!("pins[{index}] has no matching pad. Supply one pin per distinct package pad, including exposed pads.")))?
        } else {
            pin.number.trim()
        };
        if number.is_empty() {
            return Err(bad(format!("pins[{index}] has no number. Number every pin or omit every number to use pad order.")));
        }
        let (expanded, valid) = expand_stacked_pin_notation(number);
        if !valid {
            return Err(bad(format!("pins[{index}] has the number {number:?}, which is not a valid stacked pin list")));
        }
        for number in expanded {
            if !seen.insert(number.clone()) {
                repeated.insert(number);
            }
        }
        let kind = KINDS.into_iter().find(|kind| pin_type_token(*kind) == pin.kind).ok_or_else(|| {
            bad(format!("pin {number} has the type {:?}; use one of {}", pin.kind, KINDS.map(pin_type_token).join(", ")))
        })?;
        let unit = pin.unit.unwrap_or(1);
        if !(1..=MOST_UNITS).contains(&unit) {
            return Err(bad(format!("pin {number} has the unit {unit}; units run from 1 to {MOST_UNITS}")));
        }
        drafted.push(Draft { number: number.to_string(), name: pin.name.trim().to_string(), kind, side: pin.side, group: pin.group.clone(), unit });
    }
    if !repeated.is_empty() {
        return Err(bad(format!("pin numbers appear twice: {}", listed(&repeated))));
    }
    Ok((drafted, seen))
}

fn match_pads(pins: &BTreeSet<String>, footprint: &Footprint) -> Result<(), PartError> {
    let pads: BTreeSet<String> = numbered_pads(footprint).map(|pad| pad.number.clone()).collect();
    let loose: BTreeSet<String> = pins.difference(&pads).cloned().collect();
    if !loose.is_empty() {
        return Err(bad(format!("pins {} have no pad in this package; check the pin numbers and the package", listed(&loose))));
    }
    let bare: BTreeSet<String> = pads.difference(pins).cloned().collect();
    if !bare.is_empty() {
        return Err(bad(format!("pads {} have no pin; add each to pins, with the type no_connect if the datasheet leaves it unused", listed(&bare))));
    }
    Ok(())
}

pub(crate) fn number_pads_by_pins(footprint: &mut Footprint, pin_numbers: &[String]) -> Result<(), PartError> {
    let numbers: Vec<&str> = pin_numbers.iter().map(|number| number.trim()).collect();
    let plain = |number: &&str| !number.is_empty() && matches!(expand_stacked_pin_notation(number), (list, true) if list.len() == 1);
    if numbers.is_empty() || !numbers.iter().all(plain) || numbers.iter().collect::<BTreeSet<_>>().len() != numbers.len() {
        return Ok(());
    }
    let mut unique = BTreeSet::new();
    let pads: Vec<String> = numbered_pads(footprint).map(|pad| pad.number.clone()).filter(|number| unique.insert(number.clone())).collect();
    let loose: BTreeSet<String> = numbers.iter().filter(|number| !unique.contains(**number)).map(|number| number.to_string()).collect();
    if loose.is_empty() {
        return Ok(());
    }
    if pads.len() != numbers.len() {
        return Err(bad(format!(
            "pins {} have no pad in this package, which has {} pads for {} pins; to give pads any numbers, give pads (an explicit list with at_mm per number) instead of a package",
            listed(&loose),
            pads.len(),
            numbers.len()
        )));
    }
    let renumbered: BTreeMap<&str, &str> = pads.iter().map(String::as_str).zip(numbers.iter().copied()).collect();
    for pad in &mut footprint.pads {
        if let Some(number) = renumbered.get(pad.number.as_str()) {
            pad.number = number.to_string();
        }
    }
    Ok(())
}

pub struct PlannedPart {
    pub report: CreateReport,
    pub writes: Vec<FileWrite>,
}

pub fn create_part(library: &PartLibrary, spec: &PartSpec, replace: bool) -> Result<CreateReport, PartError> {
    let PlannedPart { mut report, writes } = plan_part(library, spec, replace)?;
    report.written = write_all(&writes)?;
    let name = report.footprint_id.split_once(':').map_or("", |(_, name)| name);
    let symbol = library.symbols()?.symbols.into_iter().find(|symbol| symbol.name == report.name);
    report.verification = verify(symbol.as_ref(), library.footprint(name).as_ref());
    Ok(report)
}

fn validate_reference(reference: &str) -> Result<(), PartError> {
    if reference.is_empty() || reference.len() > 6 || !reference.chars().all(|c| c.is_ascii_alphabetic() || c == '#') {
        return Err(bad("reference is a designator prefix of up to 6 letters, such as U, R or J"));
    }
    Ok(())
}

fn draw_symbol(
    library: &str, name: &str, reference: &str, about: &str, pins: &[Draft],
    value: String, keywords: &[String], fields: &SymbolFields,
) -> Result<crate::sch::lib_symbol::LibSymbol, PartError> {
    let mut drawing = schematic::draw(name, reference, about, pins)?;
    drawing.symbol.lib_id.lib_nickname = library.to_string();
    let places = drawing.standard.then(|| drawing.symbol.clone());
    let mut symbol = drawing.symbol;
    set_fields(&mut symbol, fields, &Dress { prefix: reference, value, keywords, corners: places.is_none(), source: "" });
    if let Some(template) = &places {
        schematic::keep_standard_places(&mut symbol, template);
    }
    Ok(symbol)
}

pub(crate) fn linked_symbol(
    library: &str, name: &str, reference: &str, description: &str, pins: &[PinSpec], footprint: &Footprint,
) -> Result<crate::sch::lib_symbol::LibSymbol, PartError> {
    validate_reference(reference)?;
    let (pins, numbers) = drafts(pins, footprint)?;
    match_pads(&numbers, footprint)?;
    let fields = SymbolFields {
        number: "", mpn: "", manufacturer: "", package: &footprint.fpid.item, description,
        datasheet: "", category: "", class: "", footprint: &format!("{}:{}", footprint.fpid.library, footprint.fpid.item),
    };
    draw_symbol(library, name, reference, &format!("{name} {description}"), &pins, name.to_string(), &[], &fields)
}

pub fn plan_part(library: &PartLibrary, spec: &PartSpec, replace: bool) -> Result<PlannedPart, PartError> {
    library.check_tables()?;
    let wanted = [&spec.name, &spec.mpn].into_iter().map(|text| text.trim()).find(|text| !text.is_empty()).ok_or_else(|| bad("give the part a name or an mpn"))?;
    let name = file_safe_name(wanted, &sha256_hex(wanted.as_bytes())[..8]);
    let mpn = if spec.mpn.trim().is_empty() { name.clone() } else { spec.mpn.trim().to_string() };
    let reference = if spec.reference.trim().is_empty() { "U" } else { spec.reference.trim() };
    validate_reference(reference)?;
    let mut notes = Vec::new();
    let mut land = land::land_pattern(&spec.package, reference, &mut notes)?;
    let (pins, numbers) = drafts(&spec.pins, &land)?;
    match_pads(&numbers, &land)?;

    let about = format!("{} {} {}", wanted, spec.description, spec.keywords);
    let (footprint_name, _) = library.free_footprint_name(&land, &name, &mpn, replace);
    if let Some(value) = land.fields.iter_mut().find(|field| field.id == FieldId::Value) {
        value.text.base.text = footprint_name.clone();
    }
    let footprint_id = format!("{LIBRARY_NICKNAME}:{footprint_name}");
    let keywords: Vec<String> = spec.keywords.split_whitespace().map(str::to_string).collect();
    let value = if spec.value.trim().is_empty() { name.clone() } else { spec.value.trim().to_string() };
    let mut symbol = draw_symbol(LIBRARY_NICKNAME, &name, reference, &about, &pins, value, &keywords,
        &SymbolFields {
            number: "",
            mpn: &mpn,
            manufacturer: &spec.manufacturer,
            package: &footprint_name,
            description: &spec.description,
            datasheet: &spec.datasheet,
            category: "",
            class: "",
            footprint: &footprint_id,
        },
    )?;
    let (symbol_name, existing) = library.free_symbol_name(&symbol)?;
    if existing.is_some() && !replace {
        return Err(bad(format!("{symbol_name} is already in the project library; pass --replace to draw it again")));
    }
    symbol.name = symbol_name.clone();
    symbol.lib_id.item_name = symbol_name.clone();

    let mut writes = vec![library.footprint_write(&land, &footprint_name), library.symbol_write(symbol.clone())?];
    writes.extend(library.table_writes()?);
    let report = CreateReport {
        name: symbol_name.clone(),
        symbol_id: format!("{LIBRARY_NICKNAME}:{symbol_name}"),
        footprint_id,
        units: symbol.unit_count,
        verification: verify(Some(&symbol), Some(&land)),
        notes,
        written: Vec::new(),
    };
    Ok(PlannedPart { report, writes })
}
