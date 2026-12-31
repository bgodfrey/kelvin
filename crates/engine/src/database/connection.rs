// Port of KiCad 10.0.8 common/database/database_connection.cpp and include/database/database_cache.h.
// Forced by ODBC: the connection string names the driver. `Driver={SQLite3}` runs on an embedded SQLite, because the machine may have no ODBC SQLite driver; every other driver and every data source name goes to the ODBC manager of the platform (`odbc.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::io_error::IoError;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use super::odbc::OdbcBackend;
use crate::pcb::units::format_g;

pub type Row = BTreeMap<String, String>;

type Table = BTreeMap<String, Row>;

const SQL_VARCHAR: i32 = 12;
const SQL_NUMERIC: i32 = 2;
const SQL_DOUBLE: i32 = 8;
const SQL_INTEGER: i32 = 4;

pub(crate) fn format_double(value: f64) -> String {
    format_g(value, 6).replace('e', "E")
}

pub(super) fn is_embedded(connection_string: &str) -> bool {
    odbc_attributes(connection_string).iter().find(|(key, _)| key == "driver").is_some_and(|(_, driver)| driver.to_ascii_lowercase().starts_with("sqlite3"))
}

fn unix_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[derive(Debug)]
struct DatabaseCache {
    max_size: usize,
    max_age: i64,
    most_recent_first: Vec<(String, i64, Table)>,
}

impl DatabaseCache {
    fn new(max_size: usize, max_age: i64) -> DatabaseCache {
        DatabaseCache { max_size, max_age, most_recent_first: Vec::new() }
    }

    fn put(&mut self, query: &str, result: Table) {
        self.most_recent_first.retain(|(name, _, _)| name != query);
        self.most_recent_first.insert(0, (query.to_string(), unix_seconds(), result));
        if self.most_recent_first.len() > self.max_size {
            self.most_recent_first.pop();
        }
    }

    fn get(&mut self, query: &str) -> Option<&Table> {
        let at = self.most_recent_first.iter().position(|(name, _, _)| name == query)?;
        if unix_seconds() - self.most_recent_first[at].1 > self.max_age {
            self.most_recent_first.remove(at);
            return None;
        }
        let entry = self.most_recent_first.remove(at);
        self.most_recent_first.insert(0, entry);
        Some(&self.most_recent_first[0].2)
    }

    fn clear(&mut self, query: &str) {
        self.most_recent_first.retain(|(name, _, _)| name != query);
    }
}

#[derive(Debug)]
pub struct DatabaseConnection {
    conn: Option<Backend>,
    dsn: String,
    user: String,
    password: String,
    timeout: i32,
    connection_string: String,
    last_error: String,
    tables: BTreeMap<String, String>,
    column_cache: BTreeMap<String, BTreeMap<String, i32>>,
    quote_char: char,
    cache: DatabaseCache,
}

#[derive(Debug)]
enum Backend {
    Sqlite(Connection),
    Odbc(OdbcBackend),
}

type Catalog = (String, String, Vec<(String, i32)>);

impl Backend {
    fn quote_char(&self) -> Option<char> {
        match self {
            Backend::Sqlite(_) => None,
            Backend::Odbc(odbc) => odbc.quote_char(),
        }
    }

    fn catalog(&self, table: &str) -> Result<Option<Catalog>, IoError> {
        match self {
            Backend::Sqlite(conn) => sqlite_catalog(conn, table),
            Backend::Odbc(odbc) => match odbc.find_table(table)? {
                Some((name, kind)) => {
                    let columns = odbc.columns(&name)?;
                    Ok(Some((name, kind, columns)))
                }
                None => Ok(None),
            },
        }
    }

    fn query(&self, query: &str, parameter: Option<&str>) -> Result<Vec<Row>, IoError> {
        match self {
            Backend::Sqlite(conn) => sqlite_query(conn, query, parameter),
            Backend::Odbc(odbc) => odbc.query(query, parameter),
        }
    }
}

fn sqlite_catalog(conn: &Connection, table: &str) -> Result<Option<Catalog>, IoError> {
    let found = conn
        .query_row(
            "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name LIKE ?1 ESCAPE '\\' ORDER BY name LIMIT 1",
            [table.replace('\\', "\\\\")],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })?;
    let Some((key, kind)) = found else { return Ok(None) };
    let columns: Result<Vec<(String, String)>, rusqlite::Error> = conn
        .prepare(&format!("PRAGMA table_info(\"{}\")", key.replace('"', "\"\"")))
        .and_then(|mut statement| statement.query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?.collect());
    let columns = columns?.into_iter().map(|(name, declared)| (name, sql_type_of_declared(&declared))).collect();
    Ok(Some((key, kind.to_uppercase(), columns)))
}

fn sqlite_query(conn: &Connection, query: &str, parameter: Option<&str>) -> Result<Vec<Row>, IoError> {
    let mut statement = conn.prepare(query)?;
    let names: Vec<String> = statement.column_names().map(String::from).collect();
    let declared: Vec<i32> = statement.columns().map(|column| column.decl_type().map_or(SQL_VARCHAR, sql_type_of_declared)).collect();
    let mut rows = match parameter {
        Some(value) => statement.query([value]),
        None => statement.query([]),
    }?;
    let mut results = Vec::new();
    while let Some(row) = rows.next()? {
        let mut result = Row::new();
        for (index, name) in names.iter().enumerate() {
            let value = row.get_ref(index)?;
            result.insert(name.clone(), value_text(value, declared[index]));
        }
        results.push(result);
    }
    Ok(results)
}

fn odbc_attributes(connection_string: &str) -> Vec<(String, String)> {
    let mut attributes = Vec::new();
    let mut rest = connection_string;
    while !rest.trim().is_empty() {
        let Some((key, after)) = rest.split_once('=') else { break };
        let after = after.trim_start();
        let (value, remainder) = if let Some(braced) = after.strip_prefix('{') {
            match braced.split_once('}') {
                Some((value, remainder)) => (value.to_string(), remainder.trim_start_matches(';')),
                None => (braced.to_string(), ""),
            }
        } else {
            match after.split_once(';') {
                Some((value, remainder)) => (value.trim().to_string(), remainder),
                None => (after.trim().to_string(), ""),
            }
        };
        attributes.push((key.trim().to_ascii_lowercase(), value));
        rest = remainder;
    }
    attributes
}

fn sql_type_of_declared(declared: &str) -> i32 {
    let declared = declared.to_ascii_lowercase();
    if declared.contains("int") {
        SQL_INTEGER
    } else if declared.contains("real") || declared.contains("floa") || declared.contains("doub") {
        SQL_DOUBLE
    } else if declared.contains("numeric") || declared.contains("decimal") {
        SQL_NUMERIC
    } else {
        SQL_VARCHAR
    }
}

fn is_floating_type(sql_type: i32) -> bool {
    matches!(sql_type, SQL_DOUBLE | SQL_NUMERIC | 3 | 6 | 7)
}

fn sqlite_text_of_real(value: f64) -> String {
    let text = format_g(value, 15);
    if text.contains(['.', 'e', 'n', 'i']) { text } else { format!("{text}.0") }
}

fn value_text(value: ValueRef<'_>, declared: i32) -> String {
    match value {
        ValueRef::Null | ValueRef::Blob(_) => String::new(),
        ValueRef::Integer(number) if is_floating_type(declared) => format_double(number as f64),
        ValueRef::Real(number) if is_floating_type(declared) => format_double(number),
        ValueRef::Integer(number) => number.to_string(),
        ValueRef::Real(number) => sqlite_text_of_real(number),
        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

impl DatabaseConnection {
    pub fn new(connection_string: &str, timeout: i32, connect_now: bool) -> DatabaseConnection {
        let mut connection = DatabaseConnection::empty();
        connection.connection_string = connection_string.to_string();
        connection.timeout = timeout;
        if connect_now {
            connection.connect();
        }
        connection
    }

    pub fn with_dsn(data_source_name: &str, user: &str, password: &str, timeout: i32, connect_now: bool) -> DatabaseConnection {
        let mut connection = DatabaseConnection::empty();
        connection.dsn = data_source_name.to_string();
        connection.user = user.to_string();
        connection.password = password.to_string();
        connection.timeout = timeout;
        if connect_now {
            connection.connect();
        }
        connection
    }

    fn empty() -> DatabaseConnection {
        DatabaseConnection {
            conn: None,
            dsn: String::new(),
            user: String::new(),
            password: String::new(),
            timeout: 0,
            connection_string: String::new(),
            last_error: String::new(),
            tables: BTreeMap::new(),
            column_cache: BTreeMap::new(),
            quote_char: '"',
            cache: DatabaseCache::new(10, 1),
        }
    }

    pub fn set_cache_params(&mut self, max_size: i32, max_age: i32) {
        self.cache.max_size = max_size.max(0) as usize;
        self.cache.max_age = i64::from(max_age.max(0));
    }

    pub fn connect(&mut self) -> bool {
        match self.open() {
            Ok(connection) => self.conn = Some(connection),
            Err(message) => {
                self.last_error = message.into();
                return false;
            }
        }
        if let Some(quote) = self.conn.as_ref().and_then(Backend::quote_char) {
            self.quote_char = quote;
        }
        self.tables.clear();
        true
    }

    fn open(&self) -> Result<Backend, IoError> {
        if self.connection_string.is_empty() {
            return OdbcBackend::connect("", &self.dsn, &self.user, &self.password, self.timeout).map(Backend::Odbc);
        }
        let attributes = odbc_attributes(&self.connection_string);
        let find = |names: &[&str]| attributes.iter().find(|(key, _)| names.contains(&key.as_str())).map(|(_, value)| value.as_str());
        if !is_embedded(&self.connection_string) {
            return OdbcBackend::connect(&self.connection_string, "", "", "", self.timeout).map(Backend::Odbc);
        }
        let path = find(&["database", "dbq"]).ok_or(IoError::new("The connection string has no Database"))?;
        Connection::open_with_flags(Path::new(path), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map(Backend::Sqlite)
            .map_err(IoError::from)
    }

    pub fn disconnect(&mut self) -> bool {
        self.conn.take().is_none()
    }

    pub fn is_connected(&self) -> bool {
        self.conn.is_some()
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    pub fn clear_cache(&mut self, table: &str) {
        self.cache.clear(table);
    }

    pub fn cache_table_info(&mut self, table: &str, required_columns: &BTreeSet<String>, optional_columns: &BTreeSet<String>) -> bool {
        let Some(conn) = &self.conn else { return false };
        let required_lower: BTreeSet<String> = required_columns.iter().map(|column| column.to_lowercase()).collect();
        let optional_lower: BTreeSet<String> = optional_columns.iter().map(|column| column.to_lowercase()).collect();

        let (key, kind, columns) = match conn.catalog(table) {
            Ok(Some(found)) => found,
            Ok(None) => return false,
            Err(error) => {
                self.last_error = error.into();
                return false;
            }
        };

        self.tables.insert(key.clone(), kind);
        let mut columns_in_catalog = BTreeSet::new();
        for (name, data_type) in columns {
            let lower = name.to_lowercase();
            if required_lower.contains(&lower) || optional_lower.contains(&lower) {
                self.column_cache.entry(key.clone()).or_default().insert(name, data_type);
                columns_in_catalog.insert(lower);
            }
        }
        for requested in required_columns {
            if !columns_in_catalog.contains(&requested.to_lowercase()) && !requested.is_empty() {
                self.column_cache.entry(key.clone()).or_default().insert(requested.clone(), SQL_VARCHAR);
            }
        }
        true
    }

    fn columns_for(&self, table: &str) -> String {
        match self.column_cache.get(table) {
            Some(columns) if !columns.is_empty() => {
                columns.keys().map(|column| format!("{0}{1}{0}", self.quote_char, column)).collect::<Vec<_>>().join(", ")
            }
            _ => "*".to_string(),
        }
    }

    fn run_query(&self, query: &str, parameter: Option<&str>) -> Result<Vec<Row>, IoError> {
        let conn = self.conn.as_ref().ok_or(IoError::new("Called a query without a valid connection"))?;
        conn.query(query, parameter)
    }

    pub fn select_one(&mut self, table: &str, where_clause: (&str, &str)) -> Option<Row> {
        self.conn.as_ref()?;
        let table_name = self.tables.get_key_value(table)?.0.clone();
        let (where_column, where_value) = where_clause;

        match self.cache.get(&table_name) {
            Some(entry) => {
                if let Some(row) = entry.get(where_value) {
                    return Some(row.clone());
                }
            }
            None => {
                self.select_all_and_cache(&table_name, where_column);
                if let Some(row) = self.cache.get(&table_name).and_then(|entry| entry.get(where_value).cloned()) {
                    return Some(row);
                }
            }
        }

        let column_name = self.column_cache.get(&table_name)?.get_key_value(where_column)?.0.clone();
        let query = format!(
            "SELECT {} FROM {q}{}{q} WHERE {q}{}{q} = ?",
            self.columns_for(&table_name),
            table_name,
            column_name,
            q = self.quote_char
        );
        match self.run_query(&query, Some(where_value)) {
            Ok(rows) => rows.into_iter().next(),
            Err(message) => {
                self.last_error = message.into();
                self.disconnect();
                None
            }
        }
    }

    fn select_all_and_cache(&mut self, table: &str, key: &str) -> bool {
        let query = format!("SELECT {} FROM {q}{}{q}", self.columns_for(table), table, q = self.quote_char);
        let rows = match self.run_query(&query, None) {
            Ok(rows) => rows,
            Err(message) => {
                self.last_error = message.into();
                self.disconnect();
                return false;
            }
        };
        let mut entry = Table::new();
        for row in rows {
            if let Some(key_value) = row.get(key).cloned() {
                entry.insert(key_value, row);
            }
        }
        self.cache.put(table, entry);
        true
    }

    pub fn select_all(&mut self, table: &str, key: &str) -> Option<Vec<Row>> {
        self.conn.as_ref()?;
        self.tables.get(table)?;
        let mut entry = self.cache.get(table);
        if entry.is_none() {
            if !self.select_all_and_cache(table, key) {
                return None;
            }
            entry = self.cache.get(table);
        }
        Some(entry?.values().cloned().collect())
    }
}
