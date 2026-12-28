use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};

use super::check::{Verification, read_library_footprint, verify};
use super::fetch::{Fetcher, Freshness, Request};
use super::import::{ImportReport, PlannedImport};
use super::library::{FileWrite, PartLibrary, Written};
use super::{LIBRARY_NICKNAME, PartError, file_safe_name};
use crate::pcb::footprint::{Footprint, LibId, Model3d};
use crate::pcb::text::FieldId as PcbFieldId;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::parse_symbol_lib;

const INDEX_URL: &str = "https://partreel.com/api/v1/parts.json";
const PART_URL: &str = "https://partreel.com/api/v1/parts";
const FILE_HOSTS: [&str; 2] = ["https://partreel.com/", "https://assets.partreel.com/"];
const DEFAULT_LICENSE: &str = "CC-BY-4.0";
pub const PREFIX: &str = "partreel:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReelRow {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default, skip_serializing)]
    pub keywords: Vec<String>,
    #[serde(default, deserialize_with = "count")]
    pub pins: Option<u64>,
    #[serde(default)]
    pub verified: bool,
}

// Forced by PartReel: the list states pins as an integer, a float or a string.
fn count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    let number = match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Number(number) => number.as_f64(),
        serde_json::Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };
    Ok(number.filter(|number| *number >= 1.0 && number.fract() == 0.0).map(|number| number as u64))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReelSearch {
    pub total: u64,
    pub stale: bool,
    pub items: Vec<ReelRow>,
}

#[derive(Deserialize)]
struct Index {
    parts: Vec<ReelRow>,
}

#[derive(Debug, Clone, Deserialize)]
struct Detail {
    id: String,
    name: String,
    #[serde(default)]
    manufacturer: Option<String>,
    #[serde(default)]
    mpn_pattern: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    datasheet: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    page: Option<String>,
    #[serde(default)]
    verified: bool,
    files: Files,
    #[serde(default)]
    provenance: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
struct Files {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    footprint: Option<String>,
    #[serde(default)]
    model_3d: Option<String>,
}

pub struct ReelPreview {
    pub symbol: LibSymbol,
    pub footprint: Footprint,
    pub notes: Vec<String>,
}

fn bad(what: &str, message: impl Into<String>) -> PartError {
    PartError::BadResponse { what: what.to_string(), message: message.into() }
}

fn check_id(id: &str) -> Result<&str, PartError> {
    let id = id.trim();
    let id = id.strip_prefix(PREFIX).unwrap_or(id);
    let plain = !id.is_empty() && id.len() <= 160 && !id.starts_with('.') && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));
    if plain { Ok(id) } else { Err(PartError::Spec(format!("{id:?} is not a PartReel part id; take one from part.search_online"))) }
}

fn get<T>(fetcher: &Fetcher, key: &str, url: &str, what: &str, accept: impl Fn(&[u8]) -> Result<T, PartError>) -> Result<(T, bool), PartError> {
    match fetcher.fetch(key, what, Freshness::Day, || Ok(Request::Get(url.to_string())), accept) {
        Ok((value, fetched)) => Ok((value, fetched.stale_since.is_some())),
        Err(PartError::NotFound(_)) => Err(bad(what, "PartReel has no such file")),
        Err(error) => Err(error),
    }
}

fn rank(row: &ReelRow, query: &str, words: &[&str]) -> Option<u8> {
    let name = row.name.to_lowercase();
    let mut haystack = format!("{} {name}", row.id);
    for text in [&row.manufacturer, &row.family, &row.category].into_iter().flatten().chain(&row.keywords) {
        haystack.push(' ');
        haystack.push_str(&text.to_lowercase());
    }
    if !words.iter().all(|word| haystack.contains(word)) {
        return None;
    }
    Some(if name == query {
        0
    } else if name.starts_with(query) {
        1
    } else if name.contains(query) {
        2
    } else {
        3
    })
}

pub fn search(fetcher: &Fetcher, query: &str, page: u64, page_size: u64) -> Result<ReelSearch, PartError> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Err(PartError::EmptyQuery);
    }
    let what = "the PartReel part list";
    let (index, stale) = get(fetcher, "partreel/parts.json", INDEX_URL, what, |bytes| serde_json::from_slice::<Index>(bytes).map_err(|error| bad(what, error.to_string())))?;
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, ReelRow)> = index.parts.into_iter().filter_map(|row| rank(&row, &query, &words).map(|rank| (rank, row))).collect();
    found.sort_by(|(a_rank, a), (b_rank, b)| (a_rank, !a.verified, &a.name, &a.id).cmp(&(b_rank, !b.verified, &b.name, &b.id)));
    let page_size = page_size.clamp(1, 50);
    let skip = usize::try_from((page.max(1) - 1).saturating_mul(page_size)).unwrap_or(usize::MAX);
    Ok(ReelSearch { total: found.len() as u64, stale, items: found.into_iter().skip(skip).take(page_size as usize).map(|(_, row)| row).collect() })
}

fn detail(fetcher: &Fetcher, id: &str) -> Result<Detail, PartError> {
    let what = format!("the PartReel part {id}");
    let (detail, _) = get(fetcher, &format!("partreel/{id}.json"), &format!("{PART_URL}/{id}.json"), &what, |bytes| {
        let detail: Detail = serde_json::from_slice(bytes).map_err(|error| bad(&what, error.to_string()))?;
        if detail.id == id { Ok(detail) } else { Err(bad(&what, format!("the answer describes {}", detail.id))) }
    })?;
    Ok(detail)
}

fn file_url<'a>(url: Option<&'a String>, what: &str) -> Result<&'a str, PartError> {
    let url = url.map(String::as_str).filter(|url| !url.is_empty()).ok_or_else(|| bad(what, "the part has no such file"))?;
    if FILE_HOSTS.iter().any(|host| url.starts_with(host)) { Ok(url) } else { Err(bad(what, format!("{url:?} is not a PartReel address"))) }
}

fn utf8<'a>(bytes: &'a [u8], what: &str) -> Result<&'a str, PartError> {
    std::str::from_utf8(bytes).map_err(|error| bad(what, error.to_string()))
}

fn symbol_of(fetcher: &Fetcher, detail: &Detail) -> Result<LibSymbol, PartError> {
    let what = format!("the PartReel symbol of {}", detail.id);
    let url = file_url(detail.files.symbol.as_ref(), &what)?;
    let (symbol, _) = get(fetcher, &format!("partreel/{}.kicad_sym", detail.id), url, &what, |bytes| {
        let mut library = parse_symbol_lib(utf8(bytes, &what)?).map_err(|error| bad(&what, error.to_string()))?;
        match (library.symbols.pop(), library.symbols.is_empty()) {
            (Some(symbol), true) => Ok(symbol),
            _ => Err(bad(&what, "the file must hold exactly one symbol")),
        }
    })?;
    Ok(symbol)
}

fn footprint_of(fetcher: &Fetcher, detail: &Detail) -> Result<Footprint, PartError> {
    let what = format!("the PartReel footprint of {}", detail.id);
    let url = file_url(detail.files.footprint.as_ref(), &what)?;
    let (footprint, _) = get(fetcher, &format!("partreel/{}.kicad_mod", detail.id), url, &what, |bytes| {
        read_library_footprint(utf8(bytes, &what)?).map_err(|error| bad(&what, error.to_string()))
    })?;
    Ok(footprint)
}

fn model_of(fetcher: &Fetcher, detail: &Detail, notes: &mut Vec<String>) -> Option<(Vec<u8>, PathBuf)> {
    detail.files.model_3d.as_ref()?;
    let what = format!("the PartReel 3D model of {}", detail.id);
    let key = format!("partreel/{}.step", detail.id);
    let found = file_url(detail.files.model_3d.as_ref(), &what).and_then(|url| {
        get(fetcher, &key, url, &what, |bytes| if bytes.starts_with(b"ISO-10303-21") { Ok(bytes.to_vec()) } else { Err(bad(&what, "the file is not a STEP model")) })
    });
    match found {
        Ok((bytes, _)) => Some((bytes, fetcher.path_of(&key))),
        Err(error) => {
            notes.push(format!("no 3D model: {error}"));
            None
        }
    }
}

fn source_notes(detail: &Detail) -> Vec<String> {
    let (license, attribution) = (license(detail), attribution(detail));
    let credit = if attribution.contains(license) { attribution.to_string() } else { format!("{attribution}, {license}") };
    let mut notes = vec![format!("PartReel community part from {credit}. Check it against the datasheet")];
    if !detail.verified {
        notes.push("PartReel has not verified this part".to_string());
    }
    notes
}

fn mpn_of(detail: &Detail) -> &str {
    detail.mpn_pattern.as_deref().filter(|mpn| !mpn.is_empty()).unwrap_or(&detail.name)
}

fn license(detail: &Detail) -> &str {
    detail.license.as_deref().filter(|text| !text.is_empty()).unwrap_or(DEFAULT_LICENSE)
}

fn attribution(detail: &Detail) -> &str {
    detail.provenance.pointer("/import/attribution").and_then(serde_json::Value::as_str).unwrap_or("PartReel")
}

pub struct FetchedReel {
    detail: Detail,
    symbol: LibSymbol,
    footprint: Footprint,
    model: Option<(Vec<u8>, PathBuf)>,
    verification: Verification,
    notes: Vec<String>,
}

pub fn fetch(fetcher: &Fetcher, id: &str) -> Result<FetchedReel, PartError> {
    let id = check_id(id)?;
    let detail = detail(fetcher, id)?;
    let mut symbol = symbol_of(fetcher, &detail)?;
    set_mandatory(&mut symbol, FieldId::Value, mpn_of(&detail));
    let mut footprint = footprint_of(fetcher, &detail)?;
    let verification = verify(Some(&symbol), Some(&footprint));
    let what = format!("the PartReel part {id}");
    if verification.pins == 0 || verification.pads == 0 {
        return Err(bad(&what, "the symbol or the footprint has no numbered connection, so it is not imported"));
    }
    if !verification.pins_without_pad.is_empty() {
        return Err(bad(&what, format!("the symbol pins {} have no pad in the footprint, so it is not imported", verification.pins_without_pad.join(", "))));
    }
    let mut notes = source_notes(&detail);
    if !verification.pads_without_pin.is_empty() {
        notes.push(format!("the footprint pads {} have no symbol pin", verification.pads_without_pin.join(", ")));
    }
    let model = model_of(fetcher, &detail, &mut notes);
    let placed = std::mem::take(&mut footprint.models).into_iter().next();
    if let Some((_, path)) = &model {
        let filename = path.to_string_lossy().into_owned();
        footprint.models.push(match placed {
            Some(placed) => Model3d { filename, ..placed },
            None => Model3d { filename, offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true },
        });
    }
    Ok(FetchedReel { detail, symbol, footprint, model, verification, notes })
}

pub fn preview(fetcher: &Fetcher, id: &str) -> Result<ReelPreview, PartError> {
    let part = fetch(fetcher, id)?;
    Ok(ReelPreview { symbol: part.symbol, footprint: part.footprint, notes: part.notes })
}

fn add_hidden_field(symbol: &mut LibSymbol, name: &str, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    symbol.fields.retain(|field| field.id != FieldId::User || field.name != name);
    let mut field = Field::new(FieldId::User, name, symbol.next_field_ordinal());
    field.set_text(value);
    field.text.visible = false;
    symbol.fields.push(field);
}

fn set_mandatory(symbol: &mut LibSymbol, id: FieldId, value: &str) {
    if let Some(field) = symbol.field_mut(id).filter(|_| !value.is_empty()) {
        field.set_text(value);
    }
}

pub fn plan_import(library: &PartLibrary, fetcher: &Fetcher, id: &str, replace: bool) -> Result<PlannedImport, PartError> {
    library.check_tables()?;
    plan_fetched(library, fetch(fetcher, id)?, replace)
}

pub fn plan_fetched(library: &PartLibrary, fetched: FetchedReel, replace: bool) -> Result<PlannedImport, PartError> {
    library.check_tables()?;
    let FetchedReel { detail, mut symbol, mut footprint, model, verification, mut notes } = fetched;
    let id = detail.id.clone();
    let mpn = mpn_of(&detail).to_string();
    let manufacturer = detail.manufacturer.clone().unwrap_or_default();
    let description = detail.description.clone().unwrap_or_default();
    let datasheet = detail.datasheet.clone().unwrap_or_default();

    let source_name = if footprint.fpid.item.is_empty() { &id } else { &footprint.fpid.item };
    footprint.fpid = LibId { library: String::new(), item: file_safe_name(source_name, &id) };
    let (footprint_name, footprint_state) = library.free_footprint_name(&footprint, &id, &id, replace);
    if let Some(value) = footprint.fields.iter_mut().find(|field| field.id == PcbFieldId::Value) {
        value.text.base.text = footprint_name.clone();
    }
    let footprint_id = format!("{LIBRARY_NICKNAME}:{footprint_name}");

    let name = file_safe_name(&mpn, &id);
    symbol.name = name.clone();
    symbol.lib_id.lib_nickname = LIBRARY_NICKNAME.to_string();
    symbol.lib_id.item_name = name;
    symbol.parent_name.clear();
    symbol.fp_filters = vec![footprint_name.clone()];
    set_mandatory(&mut symbol, FieldId::Footprint, &footprint_id);
    set_mandatory(&mut symbol, FieldId::Datasheet, &datasheet);
    set_mandatory(&mut symbol, FieldId::Description, &description);
    add_hidden_field(&mut symbol, "PartReel", &id);
    add_hidden_field(&mut symbol, "MPN", &mpn);
    add_hidden_field(&mut symbol, "Manufacturer", &manufacturer);
    add_hidden_field(&mut symbol, "License", license(&detail));
    add_hidden_field(&mut symbol, "Attribution", attribution(&detail));
    add_hidden_field(&mut symbol, "Source", detail.page.as_deref().unwrap_or("https://partreel.com"));
    let (symbol_name, existing) = library.free_symbol_name(&symbol)?;
    symbol.name = symbol_name.clone();
    symbol.lib_id.item_name = symbol_name;
    let already_present = existing.is_some();

    let mut writes: Vec<FileWrite> = Vec::new();
    if footprint_state != Written::Kept {
        footprint.models.iter_mut().for_each(|placed| {
            if let Some((bytes, _)) = &model {
                match library.model_file(&mpn, bytes) {
                    Ok((file, write)) => {
                        writes.extend(write);
                        placed.filename = PartLibrary::model_uri(&file);
                    }
                    Err(error) => notes.push(format!("no 3D model: {error}")),
                }
            }
        });
        footprint.models.retain(|placed| placed.filename.starts_with("${KIPRJMOD}"));
        writes.push(library.footprint_write(&footprint, &footprint_name)?);
    }
    let saved_symbol = match existing {
        Some(existing) if !replace => {
            notes.push("the symbol is already in the library and is kept; set replace to draw it again".to_string());
            existing
        }
        _ => {
            writes.push(library.symbol_write(symbol.clone())?);
            symbol
        }
    };
    writes.extend(library.table_writes()?);
    let linked = saved_symbol.field(FieldId::Footprint).map(|field| field.text.text.clone()).filter(|link| !link.is_empty()).unwrap_or(footprint_id);
    let saved_footprint = match linked.strip_prefix(&format!("{LIBRARY_NICKNAME}:")) {
        Some(linked_name) if linked_name != footprint_name => library.footprint(linked_name),
        _ if footprint_state == Written::Kept => library.footprint(&footprint_name),
        _ => Some(footprint),
    };
    let report = ImportReport {
        number: format!("{PREFIX}{id}"),
        mpn,
        manufacturer,
        package: String::new(),
        description,
        datasheet,
        supply: None,
        data_is_old: false,
        symbol_id: format!("{LIBRARY_NICKNAME}:{}", saved_symbol.name),
        footprint_id: linked,
        already_present,
        units: saved_symbol.unit_count,
        model: saved_footprint.as_ref().and_then(|footprint| footprint.models.first()).map(|model| model.filename.clone()),
        verification: if already_present && !replace { verify(Some(&saved_symbol), saved_footprint.as_ref()) } else { verification },
        notes,
        written: writes.iter().map(|write| write.path.clone()).collect(),
    };
    Ok(PlannedImport { report, writes })
}

#[cfg(test)]
mod tests;
