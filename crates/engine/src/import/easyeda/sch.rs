// Port of KiCad 10.0.8 eeschema/sch_io/easyeda/sch_io_easyeda.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::io_error::IoError;
use crate::import::common::imported_schematic::imported_schematic;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::sch::common::KiidPath;
use crate::sch::field::Field;
use crate::sch::hierarchy::{LoadedScreen, Schematic};
use crate::sch::sheet::{Sheet, SheetInstance};
use crate::sch::transform::sheet_autoplace_fields;
use crate::font::strings::{escape_string, EscapeContext};
use crate::sch::bounding_box::DrawingSettings;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::{SchItem, Screen};

use super::base::{convert, wx_split};
use super::pcb::strip_bom;
use super::sch_parser::{lib_params, SchParser};
use super::structs::{document_schematics, document_sym_c_para, DocType, Document};
use super::zip;

pub struct SchFile {
    pub json: Value,
    pub doc: Document,
    pub doc_type: DocType,
}

pub fn find_sch_file_in_stream(name: &str, bytes: &[u8]) -> Result<Option<SchFile>, IoError> {
    let lower = name.to_lowercase();
    if lower.ends_with(".json") {
        let Ok(json) = serde_json::from_slice::<Value>(strip_bom(bytes)) else { return Ok(None) };
        let doc = Document::from_json(&json)?;
        let doc_type = doc.doc_type.unwrap_or(doc.head.doc_type);
        if matches!(doc_type, DocType::SchematicSheet | DocType::SchematicList | DocType::Symbol) {
            return Ok(Some(SchFile { json, doc, doc_type }));
        }
    } else if lower.ends_with(".zip") {
        let Ok(entries) = zip::read_entries(bytes) else { return Ok(None) };
        for entry in entries {
            if let Some(found) = find_sch_file_in_stream(&entry.name, &entry.data)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn read_sch_file(path: &Path) -> Result<Option<SchFile>, IoError> {
    let bytes = std::fs::read(path).unwrap_or_default();
    find_sch_file_in_stream(&path.to_string_lossy(), &bytes)
}

fn find_or_fail(path: &Path) -> Result<SchFile, IoError> {
    read_sch_file(path)?.ok_or_else(|| IoError::new(format!("Unable to find a valid schematic file in '{}'", path.display())))
}

pub fn can_read_schematic_file(path: &Path) -> bool {
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        return false;
    }
    matches!(read_sch_file(path), Ok(Some(_)))
}

fn wrap_json_error(error: IoError, wrap: impl FnOnce(&str) -> String) -> IoError {
    if error.message().starts_with("[json.exception") { IoError::new(wrap(error.message())) } else { error }
}

fn sheet_documents(json: &Value) -> Result<Vec<(Document, Document)>, IoError> {
    let mut sheets = Vec::new();
    for sub_doc in document_schematics(json)?.unwrap_or_default() {
        if sub_doc.doc_type.unwrap_or(sub_doc.head.doc_type) != DocType::SchematicSheet {
            continue;
        }
        let data_str_doc = Document::from_json(sub_doc.data_str.as_ref().unwrap_or(&Value::Null))?;
        sheets.push((sub_doc, data_str_doc));
    }
    Ok(sheets)
}

fn lib_shapes(shapes: &[String]) -> Vec<(Vec<String>, Vec<String>)> {
    let mut libs = Vec::new();
    for shap in shapes {
        if !shap.contains("LIB") {
            continue;
        }
        let mut parts = wx_split(&shap.replace("#@$", "\n"), '\n');
        if parts.is_empty() {
            continue;
        }
        let params_root = wx_split(&parts[0], '~');
        if params_root.len() < 4 || params_root[0] != "LIB" {
            continue;
        }
        parts.remove(0);
        libs.push((params_root, parts));
    }
    libs
}

fn clear_reference_number(symbol: &mut LibSymbol) {
    let field = symbol.field_mut(FieldId::Reference).expect("a library symbol has its mandatory fields");
    let reference: String = field.text.text.chars().take_while(|c| !c.is_ascii_digit()).collect();
    field.set_text(&reference);
}

fn symbol_c_para(file: &SchFile) -> Result<Option<BTreeMap<String, String>>, IoError> {
    Ok(document_sym_c_para(&file.json)?.or_else(|| file.doc.head.c_para.clone()))
}

fn load_symbol_from(file: &SchFile, alias_name: &str) -> Result<Option<LibSymbol>, IoError> {
    let mut parser = SchParser::default();
    let mut names_counter = BTreeMap::new();
    match file.doc_type {
        DocType::SchematicSheet | DocType::SchematicList => {
            for (_, data_str_doc) in sheet_documents(&file.json)? {
                for (params_root, parts) in lib_shapes(&data_str_doc.shape) {
                    let origin = V2D::new(convert(&params_root[1])?, convert(&params_root[2])?);
                    let (symbol_name, params) = lib_params(&params_root, &mut names_counter);
                    if symbol_name == alias_name {
                        let mut symbol = parser.parse_symbol(origin, &params, &parts)?;
                        clear_reference_number(&mut symbol);
                        return Ok(Some(symbol));
                    }
                }
            }
            Ok(None)
        }
        DocType::Symbol => {
            let Some(c_para) = symbol_c_para(file)? else { return Ok(None) };
            let symbol_name = c_para.get("name").cloned().unwrap_or_else(|| "Unknown".to_string());
            if symbol_name != alias_name {
                return Ok(None);
            }
            let origin = V2D::new(file.doc.head.x, file.doc.head.y);
            let mut symbol = parser.parse_symbol(origin, &c_para, &file.doc.shape)?;
            clear_reference_number(&mut symbol);
            Ok(Some(symbol))
        }
        _ => Ok(None),
    }
}

pub fn load_symbol(path: &Path, alias_name: &str) -> Result<Option<LibSymbol>, IoError> {
    let file = find_or_fail(path)?;
    load_symbol_from(&file, alias_name).map_err(|error| {
        wrap_json_error(error, |what| format!("Error loading symbol '{alias_name}' from library '{}': {what}", path.display()))
    })
}

fn symbol_names(file: &SchFile) -> Result<Vec<String>, IoError> {
    let mut names = Vec::new();
    let mut names_counter = BTreeMap::new();
    match file.doc_type {
        DocType::SchematicSheet | DocType::SchematicList => {
            for (_, data_str_doc) in sheet_documents(&file.json)? {
                for (params_root, _) in lib_shapes(&data_str_doc.shape) {
                    names.push(lib_params(&params_root, &mut names_counter).0);
                }
            }
        }
        DocType::Symbol => {
            let c_para = symbol_c_para(file)?;
            names.push(c_para.and_then(|c_para| c_para.get("name").cloned()).unwrap_or_else(|| "Unknown".to_string()));
        }
        _ => {}
    }
    Ok(names)
}

pub fn enumerate_symbol_lib(path: &Path) -> Result<Vec<String>, IoError> {
    let file = find_or_fail(path)?;
    symbol_names(&file).map_err(|error| {
        wrap_json_error(error, |what| format!("Error enumerating symbol library '{}': {what}", path.display()))
    })
}

pub fn enumerate_symbols(path: &Path) -> Result<Vec<LibSymbol>, IoError> {
    let file = find_or_fail(path)?;
    let wrap = |error| wrap_json_error(error, |what| format!("Error enumerating symbol library '{}': {what}", path.display()));
    let mut symbols = Vec::new();
    for name in symbol_names(&file).map_err(wrap)? {
        if let Some(symbol) = load_symbol(path, &name)? {
            symbols.push(symbol);
        }
    }
    Ok(symbols)
}

pub struct LoadedSchematic {
    pub schematic: Schematic,
}

fn mils(value: i32) -> i32 {
    crate::sch::format::mils_to_iu(f64::from(value))
}

pub fn set_references(screen: &mut Screen, sheet_path: &KiidPath) {
    for item in &mut screen.items {
        let SchItem::Symbol(symbol) = item else { continue };
        let Some(instance) = symbol.instance(sheet_path).cloned() else { continue };
        symbol.field_mut(FieldId::Reference).set_text(&instance.reference);
        symbol.unit = instance.unit;
    }
}

pub fn new_sub_sheet(title: &str, file_name: &str, page_number: usize) -> Sheet {
    let mut sheet = Sheet::new();
    sheet.size = V2::new(mils(500), mils(150));
    sheet.set_fields(vec![Field::new(FieldId::SheetName, "Sheetname", 0), Field::new(FieldId::SheetFilename, "Sheetfile", 0)]);
    sheet_autoplace_fields(&mut sheet, &DrawingSettings::default());
    let position = V2::new(mils(200), mils(200) + (sheet.size.y + mils(200)) * (page_number as i32 - 1));
    let delta = position - sheet.position;
    sheet.position = position;
    for field in &mut sheet.fields {
        field.text.pos += delta;
        match field.id {
            FieldId::SheetName => field.set_text(title),
            FieldId::SheetFilename => field.set_text(file_name),
            _ => {}
        }
    }
    sheet
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str) -> Result<LoadedSchematic, IoError> {
    let file = find_or_fail(path)?;
    let wrap = |error| wrap_json_error(error, |what| format!("Error loading schematic '{}': {what}", path.display()));
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let root_path = KiidPath(vec![root_uuid]);
    let mut screens = vec![LoadedScreen { file: project_dir.join(format!("{project_name}.kicad_sch")), screen: root.into() }];
    let mut sheet_screens = vec![Vec::new()];

    if matches!(file.doc_type, DocType::SchematicSheet | DocType::SchematicList) {
        let sheets = sheet_documents(&file.json).map_err(wrap)?;
        let schematic_count = document_schematics(&file.json).map_err(wrap)?.map_or(0, |schematics| schematics.len());
        let mut parser = SchParser::default();
        for (index, (sub_doc, data_str_doc)) in sheets.iter().enumerate() {
            let page_number = index + 1;
            if schematic_count > 1 {
                let title = if sub_doc.title.is_empty() { page_number.to_string() } else { sub_doc.title.clone() };
                let file_name = format!("{}.kicad_sch", escape_string(&title, EscapeContext::Filename));
                let mut sheet = new_sub_sheet(&title, &file_name, page_number);
                sheet.instances.push(SheetInstance {
                    path: root_path.clone(),
                    page_number: page_number.to_string(),
                    project_name: String::new(),
                    variants: Default::default(),
                });
                let mut screen = Screen::new();
                let sheet_path = KiidPath(vec![root_uuid, sheet.uuid]);
                parser.parse_schematic(&mut screen, &sheet_path, &data_str_doc.shape).map_err(wrap)?;
                set_references(&mut screen, &sheet_path);
                sheet_screens[0].push(screens.len());
                sheet_screens.push(Vec::new());
                screens.push(LoadedScreen { file: project_dir.join(&file_name), screen: screen.into() });
                screens[0].screen.items.push(SchItem::Sheet(sheet));
            } else {
                parser.parse_schematic(&mut screens[0].screen, &root_path, &data_str_doc.shape).map_err(wrap)?;
                set_references(&mut screens[0].screen, &root_path);
            }
        }
    }

    let mut schematic = imported_schematic(screens, sheet_screens, root_uuid, project_name);
    schematic.refresh_hierarchy();
    Ok(LoadedSchematic { schematic })
}
