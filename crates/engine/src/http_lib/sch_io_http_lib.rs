// Port of KiCad 10.0.8 eeschema/sch_io/http_lib/sch_io_http_lib.cpp.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::io_error::IoError;
use crate::database::sch_io_database::{SymbolLoader, enter_load, leave_load};
use crate::sch::common::LibId;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibSymbol, PowerKind};

use super::connection::HttpLibConnection;
use super::settings::{HttpLibCategory, HttpLibPart, HttpLibSettings, HttpLibSource, HttpLibSourceType};

pub type ConnectionBuilder = Box<dyn Fn(&HttpLibSource) -> HttpLibConnection>;
pub type SourcePatcher = Box<dyn Fn(&mut HttpLibSource)>;

fn unix_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn fetch_category_parts(conn: &mut HttpLibConnection, category: &HttpLibCategory) -> Option<Vec<HttpLibPart>> {
    let mut parts = conn.select_all(category)?;
    for part in &mut parts {
        if part.details_loaded {
            continue;
        }
        if let Some(mut full_part) = conn.select_one(&part.id) {
            if full_part.desc.is_empty() {
                full_part.desc = part.desc.clone();
            }
            if full_part.keywords.is_empty() {
                full_part.keywords = part.keywords.clone();
            }
            full_part.id = part.id.clone();
            full_part.name = part.name.clone();
            *part = full_part;
        }
    }
    Some(parts)
}

pub fn can_read_library(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_httplib"))
}

fn library_nickname(library_path: &str) -> String {
    Path::new(library_path).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

#[derive(Default)]
pub struct SchIoHttpLib {
    pub settings: Option<HttpLibSettings>,
    conn: Option<HttpLibConnection>,
    connection_builder: Option<ConnectionBuilder>,
    source_patcher: Option<SourcePatcher>,
    last_error: String,
    library_path: String,
    custom_fields: BTreeSet<String>,
    symbol_cache: BTreeMap<String, Arc<LibSymbol>>,
    part_id_map: BTreeMap<String, (String, String)>,
    cache_populated: bool,
    cache_signature: u64,
    cache_timestamp: i64,
    modify_hash: i32,
    in_cache_lib: bool,
}

type CategoryData = BTreeMap<String, HttpLibCategory>;

impl SchIoHttpLib {
    pub fn new() -> SchIoHttpLib {
        SchIoHttpLib::default()
    }

    pub fn set_connection_builder(&mut self, builder: ConnectionBuilder) {
        self.connection_builder = Some(builder);
    }

    pub fn set_source_patcher(&mut self, patcher: SourcePatcher) {
        self.source_patcher = Some(patcher);
    }

    pub fn get_modify_hash(&self) -> i32 {
        self.modify_hash
    }

    pub fn enumerate_symbol_lib(&mut self, library_path: &str, power_symbols_only: bool, loader: SymbolLoader) -> Result<Vec<Arc<LibSymbol>>, IoError> {
        self.ensure_settings(library_path)?;
        self.ensure_connection()?;
        if self.conn.is_none() {
            return Err(IoError::new(self.last_error.clone()));
        }
        self.cache_lib(library_path, loader)?;
        Ok(self.symbol_cache.values().filter(|symbol| !power_symbols_only || symbol.power != PowerKind::Normal).cloned().collect())
    }

    pub fn check_library(&mut self, library_path: &str) -> Result<(), IoError> {
        self.ensure_settings(library_path)?;
        self.ensure_connection()
    }

    pub fn load_symbol(&mut self, library_path: &str, alias_name: &str, loader: SymbolLoader) -> Result<Option<LibSymbol>, IoError> {
        self.ensure_settings(library_path)?;
        self.ensure_connection()?;
        if self.conn.is_none() {
            return Err(IoError::new(self.last_error.clone()));
        }
        self.cache_lib(library_path, loader)?;

        if let Some(cached) = self.symbol_cache.get(alias_name) {
            return Ok(Some(cached.as_ref().clone()));
        }
        let Some((part_id, category_id)) = self.part_id_map.get(alias_name).cloned() else { return Ok(None) };
        let Some(conn) = self.conn.as_mut() else { return Ok(None) };
        let Some(category) = conn.categories().into_iter().find(|category| category.id == category_id) else { return Ok(None) };
        let Some(result) = conn.select_one(&part_id) else {
            return Err(IoError::new(format!("Error retrieving part {part_id} from HTTP library: {}", conn.last_error())));
        };
        let mut transient_fields = BTreeSet::new();
        Ok(Some(load_symbol_from_part(library_path, alias_name, &category, &result, &mut transient_fields, loader)))
    }

    pub fn get_sub_library_names(&mut self) -> Vec<String> {
        let _ = self.ensure_settings("");
        self.connect();
        let Some(conn) = &self.conn else { return Vec::new() };
        let mut names = Vec::new();
        for category in conn.categories() {
            if !names.contains(&category.name) {
                names.push(category.name);
            }
        }
        names
    }

    pub fn get_sub_library_description(&mut self, name: &str) -> String {
        let _ = self.ensure_settings("");
        self.connect();
        self.conn.as_ref().map(|conn| conn.category_description(name)).unwrap_or_default()
    }

    fn compute_signature(category_data: &CategoryData) -> u64 {
        let mut hasher = DefaultHasher::new();
        for (category_id, category) in category_data {
            category_id.hash(&mut hasher);
            category.name.hash(&mut hasher);
            for part in &category.cached_parts {
                (&part.id, &part.name, &part.symbol_id_str).hash(&mut hasher);
                (part.exclude_from_bom, part.exclude_from_board, part.exclude_from_sim).hash(&mut hasher);
                (&part.desc, &part.keywords).hash(&mut hasher);
                for (field_name, (value, visible)) in &part.fields {
                    (field_name, value, visible).hash(&mut hasher);
                }
                part.fp_filters.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    fn materialize_cache(&mut self, library_path: &str, category_data: &CategoryData, signature: u64, loader: SymbolLoader) {
        let mut new_symbol_cache = BTreeMap::new();
        let mut new_part_id_map = BTreeMap::new();
        let mut new_custom_fields = BTreeSet::new();
        for category in category_data.values() {
            for part in &category.cached_parts {
                let symbol_name = part.name.clone();
                new_part_id_map.insert(symbol_name.clone(), (part.id.clone(), category.id.clone()));
                let symbol = load_symbol_from_part(library_path, &symbol_name, category, part, &mut new_custom_fields, loader);
                new_symbol_cache.insert(symbol_name, Arc::new(symbol));
            }
        }
        self.symbol_cache = new_symbol_cache;
        self.part_id_map = new_part_id_map;
        self.custom_fields = new_custom_fields;
        self.cache_signature = signature;
        self.cache_populated = true;
        self.modify_hash += 1;
    }

    fn fetch_all(&mut self, throw_on_failure: bool) -> Result<Option<CategoryData>, IoError> {
        let Some(conn) = self.conn.as_mut() else { return Ok(None) };
        let mut category_data = CategoryData::new();
        for category in conn.categories() {
            match fetch_category_parts(conn, &category) {
                Some(found_parts) => {
                    let mut cached = category.clone();
                    cached.cached_parts = found_parts;
                    category_data.insert(category.id.clone(), cached);
                }
                None if !throw_on_failure => return Ok(None),
                None => {
                    if !conn.last_error().is_empty() {
                        return Err(IoError::new(format!("Error retrieving data from HTTP library {}: {}", category.name, conn.last_error())));
                    }
                }
            }
        }
        Ok(Some(category_data))
    }

    fn cache_lib(&mut self, library_path: &str, loader: SymbolLoader) -> Result<(), IoError> {
        if self.in_cache_lib {
            return Ok(());
        }
        let now = unix_seconds();
        if self.cache_populated {
            let max_age = self.settings.as_ref().map_or(0, |settings| i64::from(settings.source.timeout_categories.max(settings.source.timeout_parts))).max(1);
            if now - self.cache_timestamp < max_age {
                return Ok(());
            }
            self.in_cache_lib = true;
            let outcome = self.fetch_all(false);
            self.in_cache_lib = false;
            let Some(category_data) = outcome? else { return Ok(()) };
            self.cache_timestamp = now;
            let signature = Self::compute_signature(&category_data);
            if signature != self.cache_signature {
                self.in_cache_lib = true;
                self.materialize_cache(&self.library_path.clone(), &category_data, signature, loader);
                self.in_cache_lib = false;
            }
            return Ok(());
        }

        self.in_cache_lib = true;
        self.library_path = library_path.to_string();
        let outcome = self.fetch_all(true);
        let result = match outcome {
            Ok(Some(category_data)) => {
                let signature = Self::compute_signature(&category_data);
                self.materialize_cache(library_path, &category_data, signature, loader);
                self.cache_timestamp = now;
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        self.in_cache_lib = false;
        result
    }

    fn ensure_settings(&mut self, settings_path: &str) -> Result<(), IoError> {
        let source_patcher = self.source_patcher.as_ref();
        let try_load = |settings: &mut HttpLibSettings| -> Result<(), IoError> {
            settings.load_from_file().map_err(|_| IoError::new(format!("HTTP library settings file {settings_path} missing or invalid.")))?;
            if settings.source.api_version.is_empty() {
                return Err(IoError::new(format!("HTTP library settings file {settings_path} is missing the API version number.")));
            }
            if settings.supported_api_version() != settings.source.api_version {
                return Err(IoError::new(format!(
                    "HTTP library settings file {settings_path} uses API version {}, but KiCad requires version {}.",
                    settings.source.api_version,
                    settings.supported_api_version()
                )));
            }
            if settings.source.root_url.is_empty() {
                return Err(IoError::new(format!("HTTP library settings file {settings_path} is missing the root URL.")));
            }
            settings.source.source_type = settings.source_type_of();
            if settings.source.source_type == HttpLibSourceType::Invalid {
                return Err(IoError::new(format!("HTTP library settings file {settings_path} has invalid library type.")));
            }
            if !settings.source.root_url.ends_with('/') {
                settings.source.root_url.push('/');
            }
            let version = settings.source.api_version.clone();
            settings.source.root_url.push_str(&format!("{version}/"));
            if let Some(patcher) = source_patcher {
                patcher(&mut settings.source);
            }
            Ok(())
        };
        if self.settings.is_none() && !settings_path.is_empty() {
            let mut settings = HttpLibSettings::new(Path::new(settings_path));
            let loaded = try_load(&mut settings);
            self.settings = Some(settings);
            loaded
        } else if self.conn.is_none() {
            match self.settings.as_mut() {
                Some(settings) => try_load(settings),
                None => Ok(()),
            }
        } else {
            Ok(())
        }
    }

    fn ensure_connection(&mut self) -> Result<(), IoError> {
        self.connect();
        if !self.conn.as_ref().is_some_and(HttpLibConnection::is_valid_endpoint) {
            let root_url = self.settings.as_ref().map(|settings| settings.source.root_url.clone()).unwrap_or_default();
            return Err(IoError::new(format!("Could not connect to {root_url}. Errors: {}", self.last_error)));
        }
        Ok(())
    }

    fn connect(&mut self) {
        let Some(settings) = &self.settings else { return };
        if self.conn.is_some() {
            return;
        }
        let conn = match &self.connection_builder {
            Some(builder) => builder(&settings.source),
            None => HttpLibConnection::new(&settings.source, true),
        };
        if !conn.is_valid_endpoint() {
            self.last_error = conn.last_error().to_string();
            self.conn = None;
        } else {
            self.conn = Some(conn);
        }
    }
}

pub fn load_symbol_from_part(
    library_path: &str,
    symbol_name: &str,
    category: &HttpLibCategory,
    part: &HttpLibPart,
    custom_fields: &mut BTreeSet<String>,
    loader: SymbolLoader,
) -> LibSymbol {
    let nickname = library_nickname(library_path);
    let mut symbol: Option<LibSymbol> = None;

    if !part.symbol_id_str.is_empty() {
        let symbol_id = LibId::parse(&part.symbol_id_str).ok().filter(|id| !id.lib_nickname.is_empty() && !id.item_name.is_empty());
        let mut original = None;
        let mut guard_key = None;
        if let Some(id) = &symbol_id {
            let key = id.format();
            if enter_load(&key) {
                guard_key = Some(key);
                original = loader(id);
            }
        }
        if let Some(mut source) = original {
            source.source_lib_id = symbol_id.unwrap_or_default();
            source.name = symbol_name.to_string();
            source.lib_id.item_name = symbol_name.to_string();
            source.lib_id.lib_nickname = nickname.clone();
            source.sub_library_name = category.name.clone();
            symbol = Some(source);
        }
        if let Some(key) = guard_key {
            leave_load(&key);
        }
    }

    let mut symbol = symbol.unwrap_or_else(|| {
        let mut empty = LibSymbol::new(symbol_name);
        empty.lib_id.lib_nickname = nickname;
        empty.sub_library_name = category.name.clone();
        empty
    });

    symbol.excluded_from_bom = part.exclude_from_bom;
    symbol.excluded_from_board = part.exclude_from_board;
    symbol.excluded_from_sim = part.exclude_from_sim;

    let mut fp_filters: Vec<String> = Vec::new();

    for (field_name, (text, visible)) in &part.fields {
        let lower = field_name.to_lowercase();
        let mandatory = match lower.as_str() {
            "footprint" => Some(FieldId::Footprint),
            "description" => Some(FieldId::Description),
            "value" => Some(FieldId::Value),
            "datasheet" => Some(FieldId::Datasheet),
            "reference" => Some(FieldId::Reference),
            _ => None,
        };
        if lower == "footprint" {
            fp_filters.extend(text.split([';', '\t', '\r', '\n']).filter(|token| !token.is_empty()).map(String::from));
            if let Some(field) = symbol.field_mut(FieldId::Footprint) {
                if let Some(first) = fp_filters.first() {
                    field.set_text(first);
                }
                field.text.visible = *visible;
            }
        } else if let Some(id) = mandatory {
            if let Some(field) = symbol.field_mut(id) {
                field.set_text(text);
                field.text.visible = *visible;
            }
        } else if lower == "keywords" {
            symbol.keywords = text.clone();
        } else if let Some(field) = symbol.fields.iter_mut().find(|field| &field.display_name() == field_name) {
            field.set_text(text);
            field.text.visible = *visible;
        } else {
            let mut field = Field::new(FieldId::User, field_name, symbol.next_field_ordinal());
            field.set_text(text);
            field.text.visible = *visible;
            symbol.fields.push(field);
            custom_fields.insert(field_name.clone());
        }
    }

    if !part.desc.is_empty() && let Some(field) = symbol.field_mut(FieldId::Description) {
        field.set_text(&part.desc);
    }
    if !part.keywords.is_empty() {
        symbol.keywords = part.keywords.clone();
    }
    fp_filters.extend(part.fp_filters.iter().cloned());
    symbol.fp_filters = fp_filters;
    symbol
}
