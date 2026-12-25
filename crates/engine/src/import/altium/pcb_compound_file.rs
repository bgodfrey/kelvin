// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb_compound_file.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use crate::io_error::IoError;
use super::binary_parser::{AltiumBinaryParser, AltiumCompoundFile};
use super::compound_file_reader::CfbEntry;
use super::parser_pcb::AModel;
use super::props_utils::{read_string, read_unicode_string};

#[derive(Debug, Clone)]
pub struct NoCaseMap<V> {
    map: BTreeMap<String, (String, V)>,
}

impl<V> Default for NoCaseMap<V> {
    fn default() -> NoCaseMap<V> {
        NoCaseMap { map: BTreeMap::new() }
    }
}

fn fold_case(key: &str) -> String {
    key.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

impl<V> NoCaseMap<V> {
    pub fn get(&self, key: &str) -> Option<(&str, &V)> {
        self.map.get(&fold_case(key)).map(|(stored, value)| (stored.as_str(), value))
    }

    pub fn set(&mut self, key: String, value: V) {
        match self.map.entry(fold_case(&key)) {
            std::collections::btree_map::Entry::Occupied(mut slot) => slot.get_mut().1 = value,
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert((key, value));
            }
        }
    }

    pub fn emplace(&mut self, key: String, value: V) {
        self.map.entry(fold_case(&key)).or_insert((key, value));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.map.values().map(|(key, value)| (key.as_str(), value))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}

pub struct AltiumPcbCompoundFile {
    pub file: AltiumCompoundFile,
    lib_footprint_name_cache: NoCaseMap<CfbEntry>,
    lib_footprint_dir_name_cache: NoCaseMap<String>,
    lib_models_cache: NoCaseMap<(AModel, Vec<u8>)>,
}

impl AltiumPcbCompoundFile {
    pub fn open(path: &Path) -> Result<AltiumPcbCompoundFile, IoError> {
        Ok(AltiumPcbCompoundFile::new(AltiumCompoundFile::open(path)?))
    }

    pub fn new(file: AltiumCompoundFile) -> AltiumPcbCompoundFile {
        AltiumPcbCompoundFile {
            file,
            lib_footprint_name_cache: NoCaseMap::default(),
            lib_footprint_dir_name_cache: NoCaseMap::default(),
            lib_models_cache: NoCaseMap::default(),
        }
    }

    pub fn list_lib_footprints(&mut self) -> Result<NoCaseMap<String>, IoError> {
        if self.lib_footprint_dir_name_cache.is_empty() {
            self.cache_lib_footprint_names()?;
        }
        Ok(self.lib_footprint_dir_name_cache.clone())
    }

    pub fn find_lib_footprint_dir_name(&mut self, fp_unicode_name: &str) -> Result<Option<(String, CfbEntry)>, IoError> {
        if self.lib_footprint_name_cache.is_empty() {
            self.cache_lib_footprint_names()?;
        }
        Ok(self.lib_footprint_name_cache.get(fp_unicode_name).map(|(name, entry)| (name.to_string(), *entry)))
    }

    pub fn get_lib_model(&self, model_name: &str) -> Option<&(AModel, Vec<u8>)> {
        self.lib_models_cache.get(model_name).map(|(_, value)| value)
    }

    fn cache_lib_footprint_names(&mut self) -> Result<(), IoError> {
        self.lib_footprint_dir_name_cache.clear();
        self.lib_footprint_name_cache.clear();
        let reader = &self.file.reader;
        let Some(root) = reader.get_root_entry()? else { return Ok(()) };
        let mut found: Vec<(String, String, CfbEntry)> = Vec::new();
        let mut failure = None;
        reader.enum_files(&root, 1, &mut |dir_entry, _, _| {
            if reader.is_stream(dir_entry) {
                return Ok(0);
            }
            reader.enum_files(dir_entry, 1, &mut |entry, _, _| {
                if reader.is_stream(entry) && entry.name_wstring() == "Parameters" {
                    match AltiumBinaryParser::from_stream(&self.file, entry) {
                        Ok(mut parameters_reader) => {
                            let props = parameters_reader.read_properties();
                            let key = read_string(&props, "PATTERN", "");
                            let fp_name = read_unicode_string(&props, "PATTERN", "");
                            found.push((key, fp_name, *dir_entry));
                        }
                        Err(error) => failure = Some(error),
                    }
                }
                Ok(0)
            })?;
            Ok(0)
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        for (key, fp_name, dir_entry) in found {
            self.lib_footprint_dir_name_cache.set(key, fp_name.clone());
            self.lib_footprint_name_cache.set(fp_name, dir_entry);
        }
        Ok(())
    }

    pub fn cache_lib_models(&mut self) -> Result<bool, IoError> {
        if !self.lib_models_cache.is_empty() {
            return Ok(false);
        }
        let Some(models_data) = self.file.find_stream(&["Library", "Models", "Data"])? else { return Ok(false) };
        let mut parser = AltiumBinaryParser::from_stream(&self.file, &models_data)?;
        if parser.get_remaining_bytes() == 0 {
            return Ok(false);
        }
        let mut models = Vec::new();
        while parser.get_remaining_bytes() >= 4 {
            models.push(AModel::read(&mut parser)?);
        }
        let reader = &self.file.reader;
        let Some(root) = reader.get_root_entry()? else { return Ok(false) };
        let mut models_root = None;
        reader.enum_files(&root, 2, &mut |entry, dir, _| {
            if models_root.is_some() {
                return Ok(1);
            }
            if reader.is_stream(entry) {
                return Ok(0);
            }
            if String::from_utf16_lossy(dir) == "Library" && entry.name_utf8() == "Models" {
                models_root = Some(*entry);
                return Ok(1);
            }
            Ok(0)
        })?;
        let Some(models_root) = models_root else { return Ok(false) };
        let mut cached: Vec<(String, AModel, Vec<u8>)> = Vec::new();
        reader.enum_files(&models_root, 1, &mut |step_entry, _, _| {
            let Ok(file_number) = step_entry.name_wstring().parse::<i64>() else { return Ok(0) };
            if !reader.is_stream(step_entry) || file_number < 0 || file_number >= models.len() as i64 {
                return Ok(0);
            }
            let content = reader.read_file(step_entry, 0, step_entry.size as usize)?;
            if content.is_empty() {
                return Ok(0);
            }
            let model = models[file_number as usize].clone();
            cached.push((model.id.clone(), model, content));
            Ok(0)
        })?;
        for (name, model, content) in cached {
            self.lib_models_cache.emplace(name, (model, content));
        }
        Ok(true)
    }
}
