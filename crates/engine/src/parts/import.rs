use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;

use super::check::{Verification, verify};
use super::easyeda::{Component, component, model_step};
use super::footprint::{Drawn, Naming, numbered_pads};
use super::jlc::{PartData, part_data, stroke_font_text};
use super::klc::Layout;
use super::library::Written;
use super::model::{Placement, extent_of, place};
use super::step_marks;
use super::symbol::{SymbolFields, reference_prefix};
use super::{FileWrite, Fetcher, LIBRARY_NICKNAME, PartError, PartLibrary, PartNumber, footprint, symbol, write_all};
use crate::pcb::footprint::{Footprint, Model3d};
use crate::pcb::text::FieldId;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportOptions {
    pub replace: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Supply {
    pub category: String,
    pub stock: u64,
    pub basic: bool,
    pub price: Option<f64>,
    pub url: String,
    pub read_on: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportReport {
    pub number: String,
    pub mpn: String,
    pub manufacturer: String,
    pub package: String,
    pub description: String,
    pub datasheet: String,
    pub supply: Option<Supply>,
    pub data_is_old: bool,
    pub symbol_id: String,
    pub footprint_id: String,
    pub already_present: bool,
    pub units: i32,
    pub model: Option<String>,
    pub verification: Verification,
    pub notes: Vec<String>,
    pub written: Vec<PathBuf>,
}

pub struct PlannedImport {
    pub report: ImportReport,
    pub writes: Vec<FileWrite>,
}

pub struct Prepared {
    number: PartNumber,
    component: Component,
    facts: Facts,
    supply: Option<Supply>,
    data_is_old: bool,
    footprint: Footprint,
    model: Option<PreparedModel>,
    notes: Vec<String>,
}

struct PreparedModel {
    title: String,
    bytes: Vec<u8>,
    placement: Placement,
}

pub fn prepare_import(fetcher: &Fetcher, number: &PartNumber) -> Result<Prepared, PartError> {
    let component = component(fetcher, number)?;
    let mut notes = Vec::new();
    let mut read_on = String::new();
    let (data, data_is_old) = match part_data(fetcher, number) {
        Ok(Some((data, stale, read))) => {
            read_on = read;
            (Some(data), stale)
        }
        Ok(None) => {
            notes.push("JLCPCB lists no stock data for this number".to_string());
            (None, false)
        }
        Err(error) => {
            notes.push(format!("no stock and price: {error}"));
            (None, false)
        }
    };
    let facts = Facts::of(&component, data.as_ref());
    let layout = Layout::of(&reference_prefix(&component, &facts.category), &facts.category);
    let description = format!("Land pattern for {}, LCSC {number}", facts.mpn);
    let keywords = format!("{} {number}", component.tags.join(" "));
    let naming = Naming { number: number.as_str(), layout, description: &description, keywords: keywords.trim() };
    let drawn = footprint::build(&component, &naming, &mut notes)?;
    let model = prepare_model(fetcher, number, &component, &drawn, &mut notes);
    let supply = data.map(|data| Supply { category: data.category, stock: data.stock, basic: data.basic, price: data.price, url: data.url, read_on });
    Ok(Prepared { number: number.clone(), component, facts, supply, data_is_old, footprint: drawn.footprint, model, notes })
}

pub fn plan_import(library: &PartLibrary, prepared: Prepared, options: ImportOptions) -> Result<PlannedImport, PartError> {
    library.check_tables()?;
    let Prepared { number, component, facts, supply, data_is_old, footprint: mut drawn, model, mut notes } = prepared;
    let (footprint_name, state) = library.free_footprint_name(&drawn, number.as_str(), number.as_str(), options.replace);
    if let Some(value) = drawn.fields.iter_mut().find(|field| field.id == FieldId::Value) {
        value.text.base.text = footprint_name.clone();
    }
    let footprint_id = format!("{LIBRARY_NICKNAME}:{footprint_name}");
    let mut built = symbol::build(
        &component,
        &SymbolFields {
            number: number.as_str(),
            mpn: &facts.mpn,
            manufacturer: &facts.manufacturer,
            package: &facts.package,
            description: &facts.description,
            datasheet: &facts.datasheet,
            category: &facts.category,
            class: supply.as_ref().map_or("", |supply| if supply.basic { "Basic" } else { "Extended" }),
            footprint: &footprint_id,
        },
        &mut notes,
    )?;
    let (symbol_name, existing) = library.free_symbol_name(&built)?;
    built.name = symbol_name.clone();
    built.lib_id.item_name = symbol_name;
    let already_present = existing.is_some();

    let mut writes = Vec::new();
    let planned = match library.footprint(&footprint_name).filter(|_| state == Written::Kept) {
        Some(mut shared) => {
            let mut changed = false;
            if !shared.keywords.split_whitespace().any(|word| word == number.as_str()) {
                shared.keywords = format!("{} {number}", shared.keywords).trim().to_string();
                changed = true;
            }
            if shared.models.is_empty() {
                match model {
                    Some(model) => {
                        attach(library, &mut shared, model, &mut writes)?;
                        notes.push("the 3D model is added to the footprint that is already in the library".to_string());
                        changed = true;
                    }
                    None => notes.push(format!("the footprint is kept without a 3D model; `kelvin lib import {number}` adds it once the download works")),
                }
            }
            if changed {
                writes.push(library.footprint_write(&shared, &footprint_name)?);
            }
            shared
        }
        None => {
            if let Some(model) = model {
                attach(library, &mut drawn, model, &mut writes)?;
            }
            writes.push(library.footprint_write(&drawn, &footprint_name)?);
            drawn
        }
    };
    let saved_symbol = match existing {
        Some(existing) if !options.replace => {
            notes.push("the symbol is already in the library and is kept as it is; --replace draws it again".to_string());
            existing
        }
        _ => {
            writes.push(library.symbol_write(built.clone())?);
            built
        }
    };
    writes.extend(library.table_writes()?);
    let linked = saved_symbol.field(crate::sch::field::FieldId::Footprint).map(|field| field.text.text.clone()).unwrap_or_default();
    let linked_name = linked.strip_prefix(&format!("{LIBRARY_NICKNAME}:")).unwrap_or(&footprint_name);
    let saved_footprint = if linked_name == footprint_name { Some(planned) } else { library.footprint(linked_name) };
    let verification = verify(Some(&saved_symbol), saved_footprint.as_ref());
    let report = ImportReport {
        number: number.to_string(),
        mpn: facts.mpn,
        manufacturer: facts.manufacturer,
        package: facts.package,
        description: facts.description,
        datasheet: facts.datasheet,
        supply,
        data_is_old,
        symbol_id: format!("{LIBRARY_NICKNAME}:{}", saved_symbol.name),
        footprint_id: if linked.is_empty() { footprint_id } else { linked },
        already_present,
        units: saved_symbol.unit_count,
        model: saved_footprint.as_ref().and_then(|footprint| footprint.models.first()).map(|model| model.filename.clone()),
        verification,
        notes,
        written: writes.iter().map(|write| write.path.clone()).collect(),
    };
    Ok(PlannedImport { report, writes })
}

pub fn commit_import(library: &PartLibrary, prepared: Prepared, options: ImportOptions) -> Result<ImportReport, PartError> {
    let planned = plan_import(library, prepared, options)?;
    write_all(&planned.writes)?;
    Ok(planned.report)
}

pub fn import_part(fetcher: &Fetcher, library: &PartLibrary, number: &PartNumber, options: ImportOptions) -> Result<ImportReport, PartError> {
    library.check_tables()?;
    commit_import(library, prepare_import(fetcher, number)?, options)
}

fn attach(library: &PartLibrary, footprint: &mut Footprint, model: PreparedModel, writes: &mut Vec<FileWrite>) -> Result<(), PartError> {
    let (file, write) = library.model_file(&model.title, &model.bytes)?;
    writes.extend(write);
    footprint.models.push(Model3d {
        filename: PartLibrary::model_uri(&file),
        offset: model.placement.offset,
        scale: [1.0; 3],
        rotation: model.placement.rotation,
        opacity: 1.0,
        show: true,
    });
    Ok(())
}

struct Facts {
    mpn: String,
    manufacturer: String,
    package: String,
    description: String,
    datasheet: String,
    category: String,
}

impl Facts {
    fn of(component: &Component, data: Option<&PartData>) -> Facts {
        let first = |candidates: [Option<&String>; 3]| candidates.into_iter().flatten().find(|text| !text.is_empty()).cloned().unwrap_or_default();
        let param = |name: &str| component.params.get(name);
        Facts {
            mpn: first([data.map(|data| &data.mpn), param("Manufacturer Part"), Some(&component.title)]),
            manufacturer: first([data.map(|data| &data.manufacturer), param("Manufacturer"), None]),
            package: first([data.map(|data| &data.package), param("package"), Some(&component.package)]),
            description: stroke_font_text(&first([data.map(|data| &data.description), Some(&component.description), Some(&component.title)])),
            datasheet: first([data.map(|data| &data.datasheet), component.package_params.get("link"), None]),
            category: first([data.map(|data| &data.category), None, None]),
        }
    }
}

fn named_pin_count(title: &str) -> Option<usize> {
    let upper = title.to_ascii_uppercase();
    let (head, _) = upper.split_once("PIN")?;
    let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    head[head.len() - digits..].parse().ok()
}

fn prepare_model(fetcher: &Fetcher, number: &PartNumber, component: &Component, drawn: &Drawn, notes: &mut Vec<String>) -> Option<PreparedModel> {
    let Some(model) = &component.model else {
        notes.push("the part has no 3D model in the EasyEDA library".to_string());
        return None;
    };
    let cached = match model_step(fetcher, model) {
        Ok(path) => path,
        Err(error) => {
            notes.push(format!("no 3D model: {}", error.recover(&format!("kelvin lib import {number} --refresh"))));
            return None;
        }
    };
    let bytes = match std::fs::read(&cached) {
        Ok(bytes) => bytes,
        Err(error) => {
            notes.push(format!("no 3D model: {}: {error}", cached.display()));
            return None;
        }
    };
    let Some(extent) = extent_of(&cached) else {
        notes.push(format!("no 3D model: the STEP file of {} holds no solid", model.title));
        return None;
    };
    let pads: BTreeSet<&str> = numbered_pads(&drawn.footprint).map(|pad| pad.number.as_str()).collect();
    if let Some(named) = named_pin_count(&model.title).filter(|named| *named != pads.len()) {
        notes.push(format!("the 3D model is titled for {named} pins and the footprint has {}; compare it with the datasheet", pads.len()));
    }
    let placement = place(model, &component.footprint, extent, drawn.source_pads_mm, notes).moved(drawn.motion);
    let bytes = step_marks::without_source_mark(bytes, notes);
    Some(PreparedModel { title: model.title.clone(), bytes, placement })
}
