// Port of KiCad 10.0.8 eeschema/remote_symbol_download_manager.cpp, eeschema/remote_symbol_import_job.cpp and eeschema/remote_symbol_import_utils.cpp: the download with its checks, the files of the import and the library table entry, without the schematic frame.
// Forced by libcurl: the default fetch handler is the engine's own HTTP/1.1 transport; it follows no redirect, as KiCad's handler does, and its connect timeout is 30 s, not 10 s.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::io_error::IoError;
use super::metadata::RemoteProviderMetadata;
use super::models::{PartAsset, PartManifest};
use super::settings::RemoteProviderSettings;
use super::utils::{normalized_url_origin, validate_remote_url_security};
use crate::http_lib::transport::get_with_headers;
use crate::jobs::expand_env_substitutions;
use crate::project::backup::sha256_hex;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::sch::common::LibId;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::{parse_symbol_lib, write_symbol_lib};

#[derive(Clone, Debug, Default)]
pub struct FetchResponse {
    pub status_code: u16,
    pub content_type: String,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct FetchedAsset {
    pub content_type: String,
    pub payload: Vec<u8>,
}

pub type FetchHandler = Box<dyn Fn(&str) -> Result<FetchResponse, IoError>>;

pub struct SymbolDownloadManager {
    handler: Option<FetchHandler>,
}

const ASSET_LIMIT: u64 = 1 << 30;

fn default_fetch(url: &str, declared_size: u64) -> Result<FetchResponse, IoError> {
    let headers = [("User-Agent".to_owned(), "KiCad-RemoteProvider/1.0".to_owned())];
    let (status_code, received, within_limit) = get_with_headers(url, &headers, false, declared_size.min(ASSET_LIMIT))?;
    let payload = within_limit.unwrap_or_default();
    let content_type = received.iter().find(|(name, _)| name == "content-type").map(|(_, value)| value.clone()).unwrap_or_default();
    Ok(FetchResponse { status_code, content_type, payload })
}

fn validate_asset_url(provider: &RemoteProviderMetadata, url: &str) -> Result<(), IoError> {
    validate_remote_url_security(url, provider.allow_insecure_localhost, "Remote asset URL")?;
    let asset_origin = normalized_url_origin(url);
    let api_origin = normalized_url_origin(&provider.api_base_url);
    let panel_origin = normalized_url_origin(&provider.panel_url);
    let allowed = (!api_origin.is_empty() && asset_origin == api_origin) || (!panel_origin.is_empty() && asset_origin == panel_origin);
    if asset_origin.is_empty() || !allowed {
        return Err(IoError::new("Remote asset URL origin must match the selected provider."));
    }
    Ok(())
}

impl Default for SymbolDownloadManager {
    fn default() -> SymbolDownloadManager {
        SymbolDownloadManager { handler: None }
    }
}

impl SymbolDownloadManager {
    pub fn with_handler(handler: FetchHandler) -> SymbolDownloadManager {
        SymbolDownloadManager { handler: Some(handler) }
    }

    pub fn download_and_verify(&self, provider: &RemoteProviderMetadata, asset: &PartAsset, remaining_budget: i64) -> Result<FetchedAsset, IoError> {
        if asset.size_bytes <= 0 {
            return Err(IoError::new("Remote asset manifest declared an invalid size."));
        }
        if asset.sha256.is_empty() {
            return Err(IoError::new("Remote asset manifest must declare sha256 for URL-based downloads."));
        }
        validate_asset_url(provider, &asset.download_url)?;
        if remaining_budget >= 0 && asset.size_bytes > remaining_budget {
            return Err(IoError::new("Remote asset exceeds the provider download limit."));
        }
        let response = match &self.handler {
            Some(handler) => handler(&asset.download_url),
            None => default_fetch(&asset.download_url, asset.size_bytes as u64),
        }?;
        if !(200..300).contains(&response.status_code) {
            return Err(IoError::new(format!("Remote download failed with HTTP {}.", response.status_code)));
        }
        if response.content_type != asset.content_type {
            return Err(IoError::new("Remote asset content type did not match the manifest."));
        }
        if response.payload.len() as i64 != asset.size_bytes {
            return Err(IoError::new("Remote asset size did not match the manifest."));
        }
        if remaining_budget >= 0 && response.payload.len() as i64 > remaining_budget {
            return Err(IoError::new("Remote asset exceeds the remaining download limit."));
        }
        if !asset.sha256.is_empty() && !sha256_hex(&response.payload).eq_ignore_ascii_case(&asset.sha256) {
            return Err(IoError::new("Remote asset digest did not match the manifest."));
        }
        Ok(FetchedAsset { content_type: response.content_type, payload: response.payload })
    }
}

pub fn sanitize_remote_file_component(value: &str, default: &str, lower: bool) -> String {
    let trimmed = value.trim();
    let base = if trimmed.is_empty() { default } else { trimmed };
    let sanitized: String = base.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).collect();
    if lower { sanitized.to_lowercase() } else { sanitized }
}

pub fn remote_library_prefix(settings: &RemoteProviderSettings) -> String {
    let prefix = if settings.library_prefix.is_empty() { RemoteProviderSettings::default_library_prefix() } else { settings.library_prefix.clone() };
    sanitize_remote_file_component(&prefix, "remote", true)
}

pub fn write_remote_binary_file(output: &Path, payload: &[u8]) -> Result<(), IoError> {
    if payload.is_empty() {
        return Err(IoError::new("Payload was empty."));
    }
    if let Some(directory) = output.parent().filter(|directory| !directory.is_dir()) {
        std::fs::create_dir_all(directory).map_err(|_| IoError::new(format!("Unable to create '{}'.", directory.display())))?;
    }
    let mut file = std::fs::File::create(output).map_err(|_| IoError::new(format!("Unable to open '{}' for writing.", output.display())))?;
    std::io::Write::write_all(&mut file, payload).map_err(|_| IoError::new(format!("Failed to write '{}'.", output.display())))
}

fn normalized(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut clean = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean
}

pub fn ensure_remote_destination_root(settings: &RemoteProviderSettings, variables: &BTreeMap<String, String>) -> Result<PathBuf, IoError> {
    let destination = if settings.destination_dir.is_empty() { RemoteProviderSettings::default_destination_dir() } else { settings.destination_dir.clone() };
    let destination = expand_env_substitutions(&destination, variables);
    let destination = destination.trim();
    if destination.is_empty() {
        return Err(IoError::new("Destination directory is not configured."));
    }
    let directory = normalized(Path::new(destination));
    if !directory.is_dir() {
        std::fs::create_dir_all(&directory).map_err(|_| IoError::new(format!("Unable to create directory '{}'.", directory.display())))?;
    }
    Ok(directory)
}

pub fn ensure_remote_library_entry(table_file: &Path, table_type: LibraryTableType, nickname: &str, library_path: &str) -> Result<(), IoError> {
    let mut table = if table_file.is_file() {
        LibraryTable::read(table_file, table_type)?
    } else {
        LibraryTable { table_type, version: None, rows: Vec::new() }
    };
    if let Some(row) = table.rows.iter_mut().find(|row| row.nickname == nickname) {
        if row.uri != library_path {
            row.uri = library_path.to_owned();
            crate::atomic_file::write_text(table_file, &table.write()).map_err(|_| IoError::new("Failed to update the library table."))?;
        }
        return Ok(());
    }
    table.rows.push(LibraryTableRow {
        nickname: nickname.to_owned(),
        library_type: "KiCad".to_owned(),
        uri: library_path.to_owned(),
        options: String::new(),
        description: "Remote download".to_owned(),
        ..LibraryTableRow::default()
    });
    crate::atomic_file::write_text(table_file, &table.write()).map_err(|_| IoError::new("Failed to save the library table."))
}

pub fn save_remote_symbol_to_library(library_file: &Path, symbol: LibSymbol) -> Result<(), IoError> {
    let mut library = if library_file.is_file() {
        let text = std::fs::read_to_string(library_file).map_err(|_| IoError::new("Unable to save the downloaded symbol."))?;
        parse_symbol_lib(&text).map_err(|_| IoError::new("Unable to save the downloaded symbol."))?
    } else {
        SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_owned(), symbols: Vec::new(), kicad11: None }
    };
    if let Some(why) = crate::kicad11::refuse_in_kicad10_library(&library, &symbol) {
        return Err(IoError::new(why));
    }
    match library.symbols.iter_mut().find(|existing| existing.name == symbol.name) {
        Some(existing) => *existing = symbol,
        None => library.symbols.push(symbol),
    }
    if let Some(directory) = library_file.parent().filter(|directory| !directory.is_dir()) {
        std::fs::create_dir_all(directory).map_err(|_| IoError::new(format!("Unable to create '{}'.", library_file.display())))?;
    }
    crate::atomic_file::write_text(library_file, &write_symbol_lib(&library)).map_err(|_| IoError::new("Unable to save the downloaded symbol."))
}

pub fn load_remote_symbol_from_payload(payload: &[u8], lib_item_name: &str) -> Result<LibSymbol, IoError> {
    if payload.is_empty() {
        return Err(IoError::new("Symbol payload was empty."));
    }
    let library = parse_symbol_lib(&String::from_utf8_lossy(payload)).map_err(|error| IoError::new(format!("Unable to decode the symbol payload: {error}")))?;
    library.symbol(lib_item_name).cloned().ok_or(IoError::new("Symbol payload did not include the expected symbol."))
}

pub fn build_remote_lib_id(prefix: &str, resolved_library: &str, resolved_item_name: &str) -> LibId {
    LibId {
        lib_nickname: format!("{prefix}_{}", sanitize_remote_file_component(resolved_library, "footprints", true)),
        item_name: sanitize_remote_file_component(resolved_item_name, "footprint", false),
    }
}

pub fn apply_footprint_links(symbol: &mut LibSymbol, links: &[LibId]) {
    let Some(first) = links.first() else { return };
    if let Some(field) = symbol.field_mut(FieldId::Footprint) {
        field.set_text(&first.format());
    }
    for link in &links[1..] {
        symbol.fp_filters.push(link.item_name.clone());
    }
}

fn validate_symbol_payload(payload: &[u8], expected_symbol_name: &str) -> Result<(), IoError> {
    if expected_symbol_name.is_empty() {
        return Ok(());
    }
    if payload.is_empty() {
        return Err(IoError::new("Downloaded symbol payload was empty."));
    }
    let text = String::from_utf8_lossy(payload);
    if !text.contains("(kicad_symbol_lib") {
        return Err(IoError::new("Downloaded symbol payload was not a KiCad symbol library."));
    }
    if !text.contains(&format!("(symbol \"{expected_symbol_name}\"")) {
        return Err(IoError::new(format!("Downloaded symbol payload did not include expected symbol '{expected_symbol_name}'.")));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportContext {
    pub symbol_name: String,
    pub library_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedSymbol {
    pub nickname: String,
    pub symbol_name: String,
}

pub type LibraryRegistrar = Box<dyn FnMut(LibraryTableType, &Path, &str) -> Result<(), IoError>>;

pub struct ImportJob {
    pub downloader: SymbolDownloadManager,
    pub settings: RemoteProviderSettings,
    pub variables: BTreeMap<String, String>,
    pub registrar: Option<LibraryRegistrar>,
}

impl ImportJob {
    pub fn import(&mut self, provider: &RemoteProviderMetadata, context: &ImportContext, manifest: &PartManifest, place_symbol: bool) -> Result<Option<ImportedSymbol>, IoError> {
        let base_dir = ensure_remote_destination_root(&self.settings, &self.variables)?;
        let mut remaining_budget = provider.max_download_bytes;
        let prefix = remote_library_prefix(&self.settings);
        let mut imported: Option<ImportedSymbol> = None;

        let of_type = |wanted: &str| -> Vec<usize> { (0..manifest.assets.len()).filter(|index| manifest.assets[*index].asset_type == wanted).collect() };
        let footprints = of_type("footprint");
        let symbols = of_type("symbol");
        let others: Vec<usize> = (0..manifest.assets.len()).filter(|index| !footprints.contains(index) && !symbols.contains(index)).collect();
        let mut footprint_links: Vec<LibId> = Vec::new();

        let download = |index: usize, remaining: &mut i64, downloader: &SymbolDownloadManager| -> Result<FetchedAsset, IoError> {
            let fetched = downloader.download_and_verify(provider, &manifest.assets[index], *remaining)?;
            *remaining -= manifest.assets[index].size_bytes;
            Ok(fetched)
        };

        for index in footprints {
            let asset = &manifest.assets[index];
            let fetched = download(index, &mut remaining_budget, &self.downloader)?;
            let resolved_library = if asset.target_library.is_empty() { &asset.name } else { &asset.target_library };
            let resolved_name = if asset.target_name.is_empty() { &asset.name } else { &asset.target_name };
            let footprint_id = build_remote_lib_id(&prefix, resolved_library, resolved_name);
            let library_dir = base_dir.join("footprints").join(format!("{}.pretty", footprint_id.lib_nickname));
            let mut file_name = footprint_id.item_name.clone();
            if !file_name.to_lowercase().ends_with(".kicad_mod") {
                file_name.push_str(".kicad_mod");
            }
            write_remote_binary_file(&library_dir.join(file_name), &fetched.payload)?;
            if let Some(registrar) = self.registrar.as_mut() {
                registrar(LibraryTableType::Footprint, &library_dir, &footprint_id.lib_nickname)?;
            }
            footprint_links.push(footprint_id);
        }

        for index in others {
            let asset = &manifest.assets[index];
            let fetched = download(index, &mut remaining_budget, &self.downloader)?;
            let name = if asset.target_name.is_empty() { &asset.name } else { &asset.target_name };
            if asset.asset_type == "3dmodel" {
                let file_name = sanitize_remote_file_component(name, &format!("{prefix}_model"), false);
                write_remote_binary_file(&base_dir.join(format!("{prefix}_3d")).join(file_name), &fetched.payload)?;
            } else if asset.asset_type == "spice" {
                let mut file_name = sanitize_remote_file_component(name, &format!("{prefix}_model.cir"), false);
                if !file_name.to_lowercase().ends_with(".cir") {
                    file_name.push_str(".cir");
                }
                write_remote_binary_file(&base_dir.join(format!("{prefix}_spice")).join(file_name), &fetched.payload)?;
            }
        }

        for index in symbols {
            let asset = &manifest.assets[index];
            let fetched = download(index, &mut remaining_budget, &self.downloader)?;
            let symbol_dir = base_dir.join("symbols");
            let library_name = sanitize_remote_file_component(if asset.target_library.is_empty() { &context.library_name } else { &asset.target_library }, "symbols", true);
            let symbol_name = if asset.target_name.is_empty() { context.symbol_name.clone() } else { asset.target_name.clone() };
            let nickname = format!("{prefix}_{library_name}");
            let out_file = symbol_dir.join(format!("{nickname}.kicad_sym"));
            validate_symbol_payload(&fetched.payload, &symbol_name)?;
            let mut loaded = load_remote_symbol_from_payload(&fetched.payload, &symbol_name)?;
            loaded.name = symbol_name.clone();
            loaded.lib_id = LibId { lib_nickname: nickname.clone(), item_name: symbol_name.clone() };
            apply_footprint_links(&mut loaded, &footprint_links);
            std::fs::create_dir_all(&symbol_dir).map_err(|_| IoError::new(format!("Unable to create '{}'.", symbol_dir.display())))?;
            if let Some(registrar) = self.registrar.as_mut() {
                registrar(LibraryTableType::Symbol, &out_file, &nickname)?;
                save_remote_symbol_to_library(&out_file, loaded)?;
            } else {
                write_remote_binary_file(&out_file, &fetched.payload)?;
                if !footprint_links.is_empty() {
                    save_remote_symbol_to_library(&out_file, loaded)?;
                }
            }
            imported = Some(ImportedSymbol { nickname, symbol_name });
        }

        if place_symbol && imported.is_none() {
            return Err(IoError::new("No symbol asset was available to place."));
        }
        Ok(imported)
    }
}
