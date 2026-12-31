// Port of KiCad 10.0.8 eeschema/sch_io/database/sch_io_database.cpp.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::io_error::IoError;
use crate::sch::common::LibId;
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibSymbol, PowerKind};

use super::connection::{DatabaseConnection, Row};
use super::lib_settings::{DatabaseLibSettings, DatabaseLibTable};
use super::permission;
use crate::library::tables::LibraryScopeName;
use crate::project::user_settings_dir;

pub type SymbolLoader<'a> = &'a dyn Fn(&LibId) -> Option<LibSymbol>;

thread_local! {
    static IN_PROGRESS_LOADS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

pub fn enter_load(key: &str) -> bool {
    IN_PROGRESS_LOADS.with(|loads| loads.borrow_mut().insert(key.to_string()))
}

pub fn leave_load(key: &str) {
    IN_PROGRESS_LOADS.with(|loads| loads.borrow_mut().remove(key));
}

pub fn in_progress_loads_len() -> usize {
    IN_PROGRESS_LOADS.with(|loads| loads.borrow().len())
}

pub fn in_progress_loads_insert(key: &str) {
    IN_PROGRESS_LOADS.with(|loads| loads.borrow_mut().insert(key.to_string()));
}

pub fn in_progress_loads_clear() {
    IN_PROGRESS_LOADS.with(|loads| loads.borrow_mut().clear());
}

fn unix_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn parse_lib_id(text: &str) -> Option<LibId> {
    let id = LibId::parse(text).ok()?;
    (!id.lib_nickname.is_empty() && !id.item_name.is_empty()).then_some(id)
}

pub fn can_read_library(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_dbl"))
}

pub fn bool_from_any(value: &str) -> Option<bool> {
    if value.is_empty() {
        return None;
    }
    let lower = value.to_lowercase();
    match lower.as_str() {
        "true" | "yes" | "y" | "1" => Some(true),
        "false" | "no" | "n" | "0" => Some(false),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct SchIoDatabase {
    pub settings: Option<DatabaseLibSettings>,
    conn: Option<DatabaseConnection>,
    last_error: String,
    cache_populated: bool,
    cache_timestamp: i64,
    cache_signature: u64,
    name_to_symbol_cache: BTreeMap<String, Arc<LibSymbol>>,
    sanitized_name_map: BTreeMap<String, (String, String)>,
    custom_fields: BTreeSet<String>,
    default_shown_fields: BTreeSet<String>,
    modify_hash: i32,
    in_cache_lib: bool,
    from_project: bool,
}

type TableResults = Vec<(DatabaseLibTable, Vec<Row>)>;

impl SchIoDatabase {
    pub fn new() -> SchIoDatabase {
        SchIoDatabase::default()
    }

    pub fn of_table(scope: LibraryScopeName) -> SchIoDatabase {
        SchIoDatabase { from_project: scope == LibraryScopeName::Project, ..SchIoDatabase::default() }
    }

    pub fn enumerate_symbol_lib(&mut self, library_path: &str, power_symbols_only: bool, loader: SymbolLoader) -> Result<Vec<Arc<LibSymbol>>, IoError> {
        self.ensure_settings(library_path)?;
        self.ensure_connection()?;
        self.cache_lib(false, loader)?;
        if self.conn.is_none() {
            return Err(IoError::new(self.last_error.clone()));
        }
        Ok(self
            .name_to_symbol_cache
            .values()
            .filter(|symbol| !power_symbols_only || symbol.power != PowerKind::Normal)
            .cloned()
            .collect())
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
        self.cache_lib(false, loader)?;

        let mut table_name = String::new();
        let mut symbol_name = alias_name.to_string();

        if let Some(cached) = self.name_to_symbol_cache.get(alias_name) {
            return Ok(Some(cached.as_ref().clone()));
        }
        if let Some((table, symbol)) = self.sanitized_name_map.get(alias_name) {
            table_name = table.clone();
            symbol_name = symbol.clone();
        }

        if table_name.is_empty() && let Some((table, symbol)) = alias_name.split_once('/') {
            table_name = table.to_string();
            symbol_name = symbol.to_string();
        }

        let Some(settings) = &self.settings else { return Ok(None) };
        let tables_to_try: Vec<DatabaseLibTable> =
            settings.tables.iter().filter(|table| table_name.is_empty() || table.name == table_name).cloned().collect();
        if tables_to_try.is_empty() {
            return Ok(None);
        }

        let mut found: Option<(DatabaseLibTable, Row)> = None;
        for table in tables_to_try {
            let Some(conn) = self.conn.as_mut() else { break };
            if let Some(result) = conn.select_one(&table.table, (&table.key_col, &symbol_name)) {
                found = Some((table, result));
            }
        }
        let Some((table, row)) = found else { return Ok(None) };
        let mut custom_fields = std::mem::take(&mut self.custom_fields);
        let mut shown = std::mem::take(&mut self.default_shown_fields);
        let symbol = load_symbol_from_row(alias_name, &table, &row, loader, &mut custom_fields, &mut shown);
        self.custom_fields = custom_fields;
        self.default_shown_fields = shown;
        Ok(Some(symbol))
    }

    pub fn get_sub_library_names(&mut self) -> Result<Vec<String>, IoError> {
        self.ensure_settings("")?;
        let mut names = Vec::new();
        if let Some(settings) = &self.settings {
            for table in &settings.tables {
                if !names.contains(&table.name) {
                    names.push(table.name.clone());
                }
            }
        }
        Ok(names)
    }

    pub fn get_default_symbol_fields(&self) -> Vec<String> {
        self.default_shown_fields.iter().cloned().collect()
    }

    pub fn test_connection(&mut self) -> Result<(), IoError> {
        if self.conn.as_ref().is_some_and(DatabaseConnection::is_connected) {
            return Ok(());
        }
        self.connect();
        match &self.conn {
            Some(conn) if conn.is_connected() => Ok(()),
            _ => Err(IoError::new(self.last_error.clone())),
        }
    }

    pub fn modify_hash(&self) -> i32 {
        self.modify_hash
    }

    fn compute_signature(table_results: &TableResults) -> u64 {
        let mut hasher = DefaultHasher::new();
        for (table, results) in table_results {
            for result in results {
                let mut row_hasher = DefaultHasher::new();
                for (column, value) in result {
                    column.hash(&mut hasher);
                    value.hash(&mut row_hasher);
                }
                row_hasher.finish().hash(&mut hasher);
                if let Some(text) = result.get(&table.symbols_col) && let Some(id) = parse_lib_id(text) {
                    id.lib_nickname.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    fn materialize_cache(
        &mut self,
        table_results: &TableResults,
        loader: SymbolLoader,
    ) -> (BTreeMap<String, Arc<LibSymbol>>, BTreeMap<String, (String, String)>) {
        let globally_unique = self.settings.as_ref().is_some_and(|settings| settings.globally_unique_keys);
        let mut symbol_cache = BTreeMap::new();
        let mut sanitized_name_map = BTreeMap::new();
        for (table, results) in table_results {
            for result in results {
                let Some(raw_name) = result.get(&table.key_col) else { continue };
                let sanitized_key = LibId::fix_illegal_chars(raw_name);
                let prefix = if globally_unique || table.name.is_empty() { String::new() } else { format!("{}/", table.name) };
                let name = format!("{prefix}{sanitized_key}");
                sanitized_name_map.insert(name.clone(), (table.name.clone(), raw_name.clone()));
                let symbol =
                    load_symbol_from_row(&name, table, result, loader, &mut self.custom_fields, &mut self.default_shown_fields);
                symbol_cache.insert(symbol.name.clone(), Arc::new(symbol));
            }
        }
        (symbol_cache, sanitized_name_map)
    }

    fn query_tables(&mut self, refreshing: bool) -> Result<Option<TableResults>, IoError> {
        let tables: Vec<DatabaseLibTable> = self.settings.as_ref().map(|settings| settings.tables.clone()).unwrap_or_default();
        let Some(conn) = self.conn.as_mut() else { return Ok(None) };
        let mut table_results = Vec::new();
        for table in tables {
            if refreshing {
                conn.clear_cache(&table.table);
            }
            match conn.select_all(&table.table, &table.key_col) {
                Some(results) => table_results.push((table, results)),
                None if refreshing => return Ok(None),
                None => {
                    if !conn.last_error().is_empty() {
                        return Err(IoError::new(format!("Error reading database table {}: {}", table.table, conn.last_error())));
                    }
                }
            }
        }
        Ok(Some(table_results))
    }

    fn cache_lib(&mut self, force: bool, loader: SymbolLoader) -> Result<(), IoError> {
        if self.in_cache_lib {
            return Ok(());
        }
        let now = unix_seconds();
        let refreshing = self.cache_populated && !force;
        if refreshing {
            let max_age = self.settings.as_ref().map_or(0, |settings| i64::from(settings.cache.max_age)).max(1);
            if now - self.cache_timestamp < max_age {
                return Ok(());
            }
        }

        self.in_cache_lib = true;
        let outcome = self.rebuild_cache(force, refreshing, now, loader);
        self.in_cache_lib = false;
        outcome
    }

    fn rebuild_cache(&mut self, force: bool, refreshing: bool, now: i64, loader: SymbolLoader) -> Result<(), IoError> {
        let Some(table_results) = self.query_tables(refreshing)? else { return Ok(()) };
        let signature = Self::compute_signature(&table_results);
        if self.cache_populated && signature == self.cache_signature && !force {
            self.cache_timestamp = now;
            return Ok(());
        }
        let (symbol_cache, sanitized_name_map) = self.materialize_cache(&table_results, loader);
        self.name_to_symbol_cache = symbol_cache;
        self.sanitized_name_map = sanitized_name_map;
        self.cache_timestamp = now;
        self.cache_signature = signature;
        self.cache_populated = true;
        self.modify_hash += 1;
        Ok(())
    }

    fn ensure_settings(&mut self, settings_path: &str) -> Result<(), IoError> {
        let try_load = |settings: &mut DatabaseLibSettings| {
            settings.load_from_file().map_err(|_| {
                IoError::new(format!("Could not load database library: settings file {settings_path} missing or invalid"))
            })
        };
        if self.settings.is_none() && !settings_path.is_empty() {
            let mut settings = DatabaseLibSettings::new(Path::new(settings_path));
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
        if !self.conn.as_ref().is_some_and(DatabaseConnection::is_connected) {
            let dsn = self.settings.as_ref().map(|settings| settings.source.dsn.clone()).unwrap_or_default();
            return Err(IoError::new(format!("Could not load database library: could not connect to database {dsn} ({})", self.last_error)));
        }
        Ok(())
    }

    fn connect(&mut self) {
        let Some(settings) = &self.settings else { return };
        if self.conn.as_ref().is_some_and(|conn| !conn.is_connected()) {
            self.conn = None;
        }
        if self.conn.is_some() {
            return;
        }
        if self.from_project && !permission::is_allowed(user_settings_dir().as_deref(), Path::new(&settings.filename()), &settings.source) {
            self.last_error = permission::REFUSAL.to_string();
            return;
        }
        let mut conn = if settings.source.connection_string.is_empty() {
            DatabaseConnection::with_dsn(&settings.source.dsn, &settings.source.username, &settings.source.password, settings.source.timeout, true)
        } else {
            let connection_string = permission::expanded_connection_string(Path::new(&settings.filename()), &settings.source);
            DatabaseConnection::new(&connection_string, settings.source.timeout, true)
        };
        if !conn.is_connected() {
            self.last_error = conn.last_error().to_string();
            return;
        }
        for table in &settings.tables {
            let mut required: BTreeSet<String> = BTreeSet::from([table.key_col.clone(), table.footprints_col.clone(), table.symbols_col.clone()]);
            required.extend(table.fields.iter().map(|field| field.column.clone()));
            let optional: BTreeSet<String> = BTreeSet::from([
                table.properties.description.clone(),
                table.properties.footprint_filters.clone(),
                table.properties.keywords.clone(),
                table.properties.exclude_from_sim.clone(),
                table.properties.exclude_from_bom.clone(),
                table.properties.exclude_from_board.clone(),
            ]);
            conn.cache_table_info(&table.table, &required, &optional);
        }
        conn.set_cache_params(settings.cache.max_size, settings.cache.max_age);
        self.conn = Some(conn);
    }
}

pub fn load_symbol_from_row(
    symbol_name: &str,
    table: &DatabaseLibTable,
    row: &Row,
    loader: SymbolLoader,
    custom_fields: &mut BTreeSet<String>,
    default_shown_fields: &mut BTreeSet<String>,
) -> LibSymbol {
    let mut symbol: Option<LibSymbol> = None;

    if let Some(symbol_id_text) = row.get(&table.symbols_col) {
        let symbol_id = parse_lib_id(symbol_id_text);
        let mut original: Option<LibSymbol> = None;
        let mut guard_key: Option<String> = None;

        if let Some(id) = &symbol_id {
            let key = id.format();
            if enter_load(&key) {
                guard_key = Some(key);
                original = loader(id);
            }
        }

        if let Some(mut source) = original {
            source.source_lib_id = symbol_id.unwrap_or_default();
            symbol = Some(source);
        }
        if let Some(key) = guard_key {
            leave_load(&key);
        }
    }

    let mut symbol = match symbol {
        Some(mut symbol) => {
            symbol.name = symbol_name.to_string();
            symbol.lib_id.item_name = symbol_name.to_string();
            symbol
        }
        None => LibSymbol::new(symbol_name),
    };
    symbol.sub_library_name = table.name.clone();

    let mut footprints_list: Vec<String> = Vec::new();
    if let Some(footprints) = row.get(&table.footprints_col) {
        footprints_list = footprints.split([';', '\t', '\r', '\n']).filter(|token| !token.is_empty()).map(String::from).collect();
        if let Some(first) = footprints_list.first() && let Some(field) = symbol.field_mut(FieldId::Footprint) {
            field.set_text(first);
        }
    }

    let property = |column: &str| if column.is_empty() { None } else { row.get(column) };

    if let Some(value) = property(&table.properties.description) && let Some(field) = symbol.field_mut(FieldId::Description) {
        field.set_text(value);
    }
    if let Some(value) = property(&table.properties.keywords) {
        symbol.keywords = value.clone();
    }
    if let Some(value) = property(&table.properties.footprint_filters) {
        footprints_list.push(value.clone());
    }
    symbol.fp_filters = footprints_list;

    if let Some(value) = property(&table.properties.exclude_from_sim).and_then(|text| bool_from_any(text)) {
        symbol.excluded_from_sim = value;
    }
    if let Some(value) = property(&table.properties.exclude_from_board).and_then(|text| bool_from_any(text)) {
        symbol.excluded_from_board = value;
    }
    if let Some(value) = property(&table.properties.exclude_from_bom).and_then(|text| bool_from_any(text)) {
        symbol.excluded_from_bom = value;
    }

    let mut db_field_ordinal = symbol.next_field_ordinal();

    for mapping in &table.fields {
        let Some(value) = row.get(&mapping.column) else { continue };
        if mapping.name == "Footprint" && mapping.column == table.footprints_col {
            continue;
        }

        if mapping.name == "Value" {
            if let Some(field) = symbol.field_mut(FieldId::Value) {
                field.set_text(value);
                if !mapping.inherit_properties {
                    field.text.visible = mapping.visible_on_add;
                    field.show_name = mapping.show_name;
                }
            }
            continue;
        }
        if mapping.name == "Datasheet" {
            if let Some(field) = symbol.field_mut(FieldId::Datasheet) {
                field.set_text(value);
                if !mapping.inherit_properties {
                    field.text.visible = mapping.visible_on_add;
                    field.show_name = mapping.show_name;
                }
            }
            continue;
        }

        let existing = symbol.fields.iter().position(|field| field.display_name() == mapping.name);
        let is_new = existing.is_none();
        let at = match existing {
            Some(at) => at,
            None => {
                let mut field = Field::new(FieldId::User, &mapping.name, 0);
                field.set_name(&mapping.name);
                symbol.fields.push(field);
                symbol.fields.len() - 1
            }
        };
        let field = &mut symbol.fields[at];
        if !field.id.is_mandatory() {
            field.ordinal = db_field_ordinal;
            db_field_ordinal += 1;
        }
        if !mapping.inherit_properties || is_new {
            field.text.visible = mapping.visible_on_add;
            field.show_name = mapping.show_name;
        }
        field.set_text(value);

        custom_fields.insert(mapping.name.clone());
        if mapping.visible_in_chooser {
            default_shown_fields.insert(mapping.name.clone());
        }
    }

    symbol.fields.sort_by_key(Field::ordinal);
    symbol
}
