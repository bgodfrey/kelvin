// Port of KiCad 10.0.8 pcbnew/footprint_info.cpp, pcbnew/footprint_info_impl.cpp and the FP_CACHE of pcbnew/pcb_io/kicad_sexpr.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::io_error::IoError;
use crate::import::common::pcbnew_jobs_handler::{LIBRARY_PLUGINS, LibraryPlugin};
use crate::import::common::wx_log::WxLog;
use crate::pcb::footprint::{FP_SMD, FP_THROUGH_HOLE, Footprint, LibId};
use crate::pcb::layer::{F_CU, Lset};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::parse_footprint;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::pattern::SearchTerm;
use super::tables::LibraryRow;
use super::{FileStamp, LibraryError};

pub const FOOTPRINT_EXTENSION: &str = "kicad_mod";

#[derive(Debug)]
pub struct FootprintLibrary {
    pub nickname: String,
    pub dir: PathBuf,
    pub plugin: Option<&'static LibraryPlugin>,
    pub stamp: FileStamp,
    pub infos: Vec<FootprintInfo>,
    pub terms: Vec<Vec<SearchTerm>>,
    pub errors: Vec<ItemError>,
    held: BTreeMap<String, Footprint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemError {
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FootprintInfo {
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub pad_count: usize,
    pub unique_pad_count: usize,
    pub smd: bool,
    pub through_hole: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PadInfo {
    pub number: String,
    #[serde(rename = "type")]
    pub pad_type: &'static str,
    pub shape: &'static str,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    pub drill_width: i64,
    pub drill_height: i64,
    pub layers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootprintDetail {
    #[serde(flatten)]
    pub info: FootprintInfo,
    pub lib_id: String,
    pub reference: String,
    pub value: String,
    pub datasheet: String,
    pub attributes: Vec<&'static str>,
    pub layers: Vec<String>,
    pub pads: Vec<PadInfo>,
    pub models_3d: Vec<String>,
}

impl FootprintLibrary {
    pub fn load(row: &LibraryRow) -> Result<FootprintLibrary, LibraryError> {
        if row.library_type != "KiCad" {
            return FootprintLibrary::load_with_plugin(row, row_plugin(row)?);
        }
        let dir = &row.path;
        if !dir.is_dir() {
            return Err(LibraryError::Missing(dir.clone()));
        }
        let read_error = |error: std::io::Error| LibraryError::Read { path: dir.clone(), message: error.to_string() };
        let (files, stamp) = scan(dir).map_err(read_error)?;
        let mut infos = Vec::new();
        let mut errors = Vec::new();
        for (name, path) in files {
            match read_footprint(&row.nickname, &name, &path) {
                Ok(footprint) => infos.push(FootprintInfo::new(&name, &footprint)),
                Err(error) => errors.push(ItemError { name, message: error.into() }),
            }
        }
        infos.sort_by(|a, b| str_num_cmp_ignore_case(&a.name, &b.name));
        let terms = infos.iter().map(|info| search_terms(&row.nickname, info)).collect();
        Ok(FootprintLibrary { nickname: row.nickname.clone(), dir: dir.clone(), plugin: None, stamp, infos, terms, errors, held: BTreeMap::new() })
    }

    fn load_with_plugin(row: &LibraryRow, plugin: &'static LibraryPlugin) -> Result<FootprintLibrary, LibraryError> {
        let path = &row.path;
        let stamp = FileStamp::of(path).ok_or_else(|| LibraryError::Missing(path.clone()))?;
        let mut log = WxLog::default();
        let names = foreign_names(row)?;
        let mut infos = Vec::new();
        let mut errors = Vec::new();
        for name in names {
            match (plugin.footprint_load)(path, &name, &mut log) {
                Ok(Some(footprint)) => infos.push(FootprintInfo::new(&name, &footprint)),
                Ok(None) => {}
                Err(error) => errors.push(ItemError { name, message: error.into() }),
            }
        }
        infos.sort_by(|a, b| str_num_cmp_ignore_case(&a.name, &b.name));
        let terms = infos.iter().map(|info| search_terms(&row.nickname, info)).collect();
        Ok(FootprintLibrary { nickname: row.nickname.clone(), dir: path.clone(), plugin: Some(plugin), stamp, infos, terms, errors, held: BTreeMap::new() })
    }

    pub(super) fn with_held(base: Option<&FootprintLibrary>, nickname: &str, dir: &Path, held: BTreeMap<String, Footprint>) -> FootprintLibrary {
        let mut infos: Vec<FootprintInfo> = base.map(|base| base.infos.iter().filter(|info| !held.contains_key(&info.name)).cloned().collect()).unwrap_or_default();
        infos.extend(held.iter().map(|(name, footprint)| FootprintInfo::new(name, footprint)));
        infos.sort_by(|a, b| str_num_cmp_ignore_case(&a.name, &b.name));
        let terms = infos.iter().map(|info| search_terms(nickname, info)).collect();
        let stamp = base.map_or(FileStamp { modified: None, len: 0, files: 0 }, |base| base.stamp);
        let errors = base.map(|base| base.errors.clone()).unwrap_or_default();
        FootprintLibrary { nickname: nickname.to_string(), dir: dir.to_path_buf(), plugin: None, stamp, infos, terms, errors, held }
    }

    pub fn holds(&self, name: &str) -> bool {
        self.held.keys().any(|held| held.eq_ignore_ascii_case(name))
    }

    pub(super) fn held_footprints(&self) -> &BTreeMap<String, Footprint> {
        &self.held
    }

    pub fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.{FOOTPRINT_EXTENSION}"))
    }

    pub fn footprint(&self, name: &str) -> Result<Footprint, LibraryError> {
        if let Some(plugin) = self.plugin {
            return plugin_footprint(plugin, &self.nickname, &self.dir, name);
        }
        if let Some(held) = self.held.get(name) {
            let mut footprint = held.clone();
            footprint.fpid = LibId { library: self.nickname.clone(), item: name.to_string() };
            return Ok(footprint);
        }
        let path = self.path_of(name);
        if !path.is_file() {
            return Err(LibraryError::NoSuchItem { library: self.nickname.clone(), name: name.to_string() });
        }
        read_footprint(&self.nickname, name, &path).map_err(|error| LibraryError::Read { path, message: error.into() })
    }

    pub fn detail(&self, name: &str) -> Result<FootprintDetail, LibraryError> {
        let footprint = self.footprint(name)?;
        let field = |id: crate::pcb::text::FieldId| {
            footprint.fields.iter().find(|field| field.id == id).map(|field| field.text.base.text.clone()).unwrap_or_default()
        };
        let mut attributes = Vec::new();
        for (flag, name) in [
            (FP_THROUGH_HOLE, "through_hole"),
            (FP_SMD, "smd"),
            (crate::pcb::footprint::FP_EXCLUDE_FROM_POS_FILES, "exclude_from_pos_files"),
            (crate::pcb::footprint::FP_EXCLUDE_FROM_BOM, "exclude_from_bom"),
            (crate::pcb::footprint::FP_BOARD_ONLY, "board_only"),
        ] {
            if footprint.attributes & flag != 0 {
                attributes.push(name);
            }
        }
        let mut used = Lset::EMPTY;
        for pad in &footprint.pads {
            used = used.or(pad.padstack.layer_set);
        }
        for drawing in &footprint.drawings {
            used = used.or(drawing.layer_set());
        }
        Ok(FootprintDetail {
            info: FootprintInfo::new(name, &footprint),
            lib_id: format!("{}:{}", self.nickname, name),
            reference: field(crate::pcb::text::FieldId::Reference),
            value: field(crate::pcb::text::FieldId::Value),
            datasheet: field(crate::pcb::text::FieldId::Datasheet),
            attributes,
            layers: used.seq().map(|layer| layer.name()).collect(),
            pads: footprint.pads.iter().map(pad_info).collect(),
            models_3d: footprint.models.iter().map(|model| model.filename.clone()).collect(),
        })
    }
}

pub(crate) fn row_plugin(row: &LibraryRow) -> Result<&'static LibraryPlugin, LibraryError> {
    LIBRARY_PLUGINS
        .iter()
        .find(|plugin| plugin.name.eq_ignore_ascii_case(&row.library_type))
        .ok_or_else(|| LibraryError::UnsupportedType { nickname: row.nickname.clone(), library_type: row.library_type.clone() })
}

fn plugin_footprint(plugin: &LibraryPlugin, nickname: &str, path: &Path, name: &str) -> Result<Footprint, LibraryError> {
    let loaded = (plugin.footprint_load)(path, name, &mut WxLog::default()).map_err(|error| LibraryError::Read { path: path.to_path_buf(), message: error.into() })?;
    let mut footprint = loaded.ok_or_else(|| LibraryError::NoSuchItem { library: nickname.to_string(), name: name.to_string() })?;
    footprint.fpid = LibId { library: nickname.to_string(), item: name.to_string() };
    Ok(footprint)
}

pub fn foreign_names(row: &LibraryRow) -> Result<Vec<String>, LibraryError> {
    let path = &row.path;
    if !path.exists() {
        return Err(LibraryError::Missing(path.clone()));
    }
    (row_plugin(row)?.footprint_enumerate)(path, &mut WxLog::default()).map_err(|error| LibraryError::Read { path: path.clone(), message: error.into() })
}

pub fn footprint_names(row: &LibraryRow) -> Result<Vec<String>, LibraryError> {
    if row.library_type != "KiCad" {
        return foreign_names(row);
    }
    let (files, _) = scan(&row.path).map_err(|error| LibraryError::Read { path: row.path.clone(), message: error.to_string() })?;
    Ok(files.into_iter().map(|(name, _)| name).collect())
}

pub fn load_foreign(row: &LibraryRow, name: &str) -> Result<Footprint, LibraryError> {
    plugin_footprint(row_plugin(row)?, &row.nickname, &row.path, name)
}

pub(crate) fn load_foreign_set(row: &LibraryRow, names: &BTreeSet<String>) -> BTreeMap<String, Footprint> {
    let Some(load) = row_plugin(row).ok().and_then(|plugin| plugin.footprints_load) else {
        return names.iter().filter_map(|name| Some((name.clone(), load_foreign(row, name).ok()?))).collect();
    };
    let mut footprints = load(&row.path, names).unwrap_or_default();
    for (name, footprint) in &mut footprints {
        footprint.fpid = LibId { library: row.nickname.clone(), item: name.clone() };
    }
    footprints
}

fn search_terms(nickname: &str, info: &FootprintInfo) -> Vec<SearchTerm> {
    let mut terms = vec![
        SearchTerm::new(nickname, 4, false),
        SearchTerm::new(&info.name, 8, true),
        SearchTerm::new(&format!("{nickname}:{}", info.name), 16, true),
    ];
    terms.extend(info.keywords.split_whitespace().map(|word| SearchTerm::new(word, 4, false)));
    terms.push(SearchTerm::new(&info.keywords, 1, false));
    terms.push(SearchTerm::new(&info.description, 1, false));
    terms
}

impl FootprintInfo {
    pub fn new(name: &str, footprint: &Footprint) -> FootprintInfo {
        let copper_pads = || footprint.pads.iter().filter(|pad| pad.attribute != PadAttrib::Npth);
        let unique: BTreeSet<&str> = copper_pads()
            .filter(|pad| pad.padstack.layer_set.and(Lset::all_cu()).any() && !pad.number.is_empty())
            .map(|pad| pad.number.as_str())
            .collect();
        FootprintInfo {
            name: name.to_string(),
            description: footprint.lib_description.clone(),
            keywords: footprint.keywords.clone(),
            pad_count: copper_pads().count(),
            unique_pad_count: unique.len(),
            smd: footprint.attributes & FP_SMD != 0,
            through_hole: footprint.attributes & FP_THROUGH_HOLE != 0,
        }
    }
}

fn pad_info(pad: &Pad) -> PadInfo {
    let shape = &pad.padstack.copper_layer(F_CU).shape;
    PadInfo {
        number: pad.number.clone(),
        pad_type: match pad.attribute {
            PadAttrib::Pth => "thru_hole",
            PadAttrib::Smd => "smd",
            PadAttrib::Conn => "connect",
            PadAttrib::Npth => "np_thru_hole",
        },
        shape: match shape.shape {
            PadShape::Circle => "circle",
            PadShape::Rectangle => "rect",
            PadShape::Oval => "oval",
            PadShape::Trapezoid => "trapezoid",
            PadShape::RoundRect => "roundrect",
            PadShape::ChamferedRect => "chamfered_rect",
            PadShape::Custom => "custom",
        },
        x: i64::from(pad.pos.x),
        y: i64::from(pad.pos.y),
        width: i64::from(shape.size.x),
        height: i64::from(shape.size.y),
        drill_width: i64::from(pad.padstack.drill.size.x),
        drill_height: i64::from(pad.padstack.drill.size.y),
        layers: pad.padstack.layer_set.seq().map(|layer| layer.name()).collect(),
    }
}

pub(crate) fn read_footprint(nickname: &str, name: &str, path: &Path) -> Result<Footprint, IoError> {
    let text = crate::richio::read_utf8_text(path)?;
    let mut footprint = parse_footprint(&text)?;
    footprint.fpid = LibId { library: nickname.to_string(), item: name.to_string() };
    Ok(footprint)
}

fn scan(dir: &Path) -> std::io::Result<(Vec<(String, PathBuf)>, FileStamp)> {
    let mut files = Vec::new();
    let mut stamp = FileStamp { modified: None, len: 0, files: 0 };
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let is_footprint = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(FOOTPRINT_EXTENSION));
        let metadata = entry.metadata()?;
        if let (true, Some(stem)) = (is_footprint && metadata.is_file(), path.file_stem()) {
            stamp.len += metadata.len();
            stamp.files += 1;
            stamp.modified = stamp.modified.max(metadata.modified().ok());
            files.push((stem.to_string_lossy().into_owned(), path.clone()));
        }
    }
    Ok((files, stamp))
}

pub fn directory_stamp(dir: &Path) -> Option<FileStamp> {
    if dir.is_file() {
        return FileStamp::of(dir);
    }
    scan(dir).ok().map(|(_, stamp)| stamp)
}
