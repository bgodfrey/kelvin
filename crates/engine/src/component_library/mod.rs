use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod changes;
pub mod check;
pub mod edit;
pub mod fields;
pub mod kicad;
pub mod registry;
pub mod table;

const MOST_BYTES: u64 = 32 * 1024 * 1024;
const MOST_ROWS: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryError {
    Io {
        path: PathBuf,
        message: String,
    },
    Structure {
        path: PathBuf,
        line: usize,
        message: String,
    },
    AmbiguousName {
        name: String,
        paths: Vec<PathBuf>,
    },
    NotFound(String),
    Refused(String),
    Changed(PathBuf),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LibraryError::Io { path, message } => write!(f, "{}: {message}", path.display()),
            LibraryError::Structure {
                path,
                line,
                message,
            } => write!(f, "{} line {line}: {message}", path.display()),
            LibraryError::AmbiguousName { name, paths } => write!(
                f,
                "the name {name:?} is listed for {} and {}; use a folder",
                paths[0].display(),
                paths[1].display()
            ),
            LibraryError::NotFound(name) => write!(f, "no component library {name:?} is listed"),
            LibraryError::Refused(message) => write!(f, "{message}"),
            LibraryError::Changed(path) => {
                write!(f, "{} changed since it was read", path.display())
            }
        }
    }
}

impl std::error::Error for LibraryError {}

pub fn io(path: &Path, error: impl ToString) -> LibraryError {
    LibraryError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

pub fn structure(path: &Path, line: usize, message: impl Into<String>) -> LibraryError {
    LibraryError::Structure {
        path: path.to_path_buf(),
        line,
        message: message.into(),
    }
}

fn refused(message: impl Into<String>) -> LibraryError {
    LibraryError::Refused(message.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    Approved,
    Retired,
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Status::Draft => "draft",
            Status::Approved => "approved",
            Status::Retired => "retired",
        })
    }
}

impl Status {
    pub fn parse(text: &str) -> Option<Status> {
        match text {
            "draft" => Some(Status::Draft),
            "approved" => Some(Status::Approved),
            "retired" => Some(Status::Retired),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub fields: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LibraryJson {
    format: u32,
    name: String,
    categories: Vec<Category>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supplier {
    pub supplier: String,
    pub sku: String,
    pub url: String,
    pub row: usize,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub manufacturer: String,
    pub mpn: String,
    pub suppliers: Vec<Supplier>,
    pub row: usize,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub category: String,
    pub status: Status,
    pub value: String,
    pub description: String,
    pub symbol: String,
    pub footprint: String,
    pub datasheet: String,
    pub fields: BTreeMap<String, String>,
    pub references: Vec<Reference>,
    pub file: PathBuf,
    pub line: usize,
    pub row: usize,
}

impl Component {
    pub fn preferred(&self) -> Option<&Reference> {
        self.references.first()
    }

    pub fn reference_for_mpn(&self, mpn: &str) -> Option<&Reference> {
        self.references
            .iter()
            .find(|reference| reference.mpn == mpn)
            .or_else(|| self.preferred())
    }
}

#[derive(Debug, Clone)]
pub struct ComponentLibrary {
    pub path: PathBuf,
    pub name: String,
    pub categories: Vec<Category>,
    pub components: Vec<Component>,
    pub files: BTreeMap<PathBuf, Vec<u8>>,
    pub component_tables: BTreeMap<String, table::Table>,
    pub reference_tables: BTreeMap<String, table::Table>,
    pub supplier_tables: BTreeMap<String, table::Table>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn validate_name(name: &str) -> Result<(), LibraryError> {
    let bad = name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\'])
        || name.split(':').count() > 2
        || name.split('.').next().is_some_and(|stem| {
            matches!(
                stem.to_ascii_uppercase().as_str(),
                "CON"
                    | "PRN"
                    | "AUX"
                    | "NUL"
                    | "COM1"
                    | "COM2"
                    | "COM3"
                    | "COM4"
                    | "COM5"
                    | "COM6"
                    | "COM7"
                    | "COM8"
                    | "COM9"
                    | "LPT1"
                    | "LPT2"
                    | "LPT3"
                    | "LPT4"
                    | "LPT5"
                    | "LPT6"
                    | "LPT7"
                    | "LPT8"
                    | "LPT9"
            )
        });
    if bad {
        return Err(refused(format!(
            "{name:?} cannot name a file or library item"
        )));
    }
    Ok(())
}

fn valid_lib_id(text: &str) -> bool {
    let Some((nickname, name)) = text.split_once(':') else {
        return false;
    };
    !nickname.is_empty()
        && !name.is_empty()
        && !nickname.contains(['/', '\\'])
        && !name.contains(['/', '\\'])
        && validate_name(nickname).is_ok()
        && validate_name(name).is_ok()
}

fn category_path(root: &Path, category: &str, file: &str) -> PathBuf {
    root.join("parts").join(category).join(file)
}

fn not_symlink(path: &Path) -> Result<(), LibraryError> {
    if path
        .symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Err(refused(format!("{} is a symbolic link", path.display())));
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Vec<u8>, LibraryError> {
    not_symlink(path)?;
    let meta = std::fs::metadata(path).map_err(|error| io(path, error))?;
    if !meta.is_file() { return Err(refused(format!("{} is not a file", path.display()))); }
    if meta.len() > MOST_BYTES {
        return Err(refused(format!("{} is larger than 32 MiB", path.display())));
    }
    std::fs::read(path).map_err(|error| io(path, error))
}

fn optional_file(path: &Path) -> Result<Option<Vec<u8>>, LibraryError> {
    not_symlink(path)?;
    if !path.exists() {
        return Ok(None);
    }
    read_file(path).map(Some)
}

fn below_root(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok()
}

fn scan_no_symlinks(path: &Path) -> Result<(), LibraryError> {
    not_symlink(path)?;
    if path.is_dir() {
        for entry in std::fs::read_dir(path).map_err(|error| io(path, error))? {
            let entry = entry.map_err(|error| io(path, error))?;
            scan_no_symlinks(&entry.path())?;
        }
    }
    Ok(())
}

fn csv(path: &Path, bytes: Vec<u8>) -> Result<table::Table, LibraryError> {
    let parsed = table::parse(path, bytes)
        .map_err(|error| structure(&error.path, error.line, error.message))?;
    if parsed.rows.len() > MOST_ROWS {
        return Err(refused(format!(
            "{} has more than 200,000 rows",
            path.display()
        )));
    }
    Ok(parsed)
}

fn header(
    path: &Path,
    table: &table::Table,
    wanted: &[&str],
    required: &[&str],
    extra: &[String],
) -> Result<Vec<String>, LibraryError> {
    let names: Vec<String> = table
        .rows
        .first()
        .map(|row| row.cells.iter().map(|cell| cell.text.clone()).collect())
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    for name in &names {
        if !seen.insert(name.clone()) {
            return Err(structure(path, 1, format!("repeated column {name:?}")));
        }
    }
    for required in required {
        if !names.iter().any(|name| name == required) {
            return Err(structure(path, 1, format!("missing column {required:?}")));
        }
    }
    for name in &names {
        if !wanted.contains(&name.as_str()) && !extra.iter().any(|extra| extra == name) {
            return Err(structure(path, 1, format!("unknown column {name:?}")));
        }
    }
    Ok(names)
}

fn check_own_path(path: &Path) -> Result<(), LibraryError> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_none_or(|name| validate_name(name).is_err())
    {
        return Err(refused(format!(
            "{} has a name that is not safe",
            path.display()
        )));
    }
    Ok(())
}

fn validate_header(json_path: &Path, name: &str, categories: &[Category]) -> Result<(), LibraryError> {
    if name.trim().is_empty() {
        return Err(structure(json_path, 1, "name is empty"));
    }
    let mut category_ids = BTreeSet::new();
    for category in categories {
        if !valid_id(&category.id) || category.id.ends_with('.') || validate_name(&category.id).is_err() {
            return Err(structure(
                json_path,
                1,
                format!(
                    "invalid category id {:?}. Use a portable folder name of at most 64 letters, digits, dots, underscores or dashes",
                    category.id
                ),
            ));
        }
        if !category_ids.insert(category.id.to_ascii_lowercase()) {
            return Err(structure(
                json_path,
                1,
                format!("repeated category {:?}", category.id),
            ));
        }
        let mut fields = BTreeSet::new();
        for field in &category.fields {
            fields::validate_category_field(field)
                .map_err(|message| structure(json_path, 1, message))?;
            if !fields.insert(field.to_ascii_lowercase()) {
                return Err(structure(
                    json_path,
                    1,
                    format!("repeated category field {field:?}"),
                ));
            }
        }
    }
    Ok(())
}

impl ComponentLibrary {
    pub fn open(path: &Path) -> Result<ComponentLibrary, LibraryError> {
        let root = std::path::absolute(path).map_err(|error| io(path, error))?;
        let json_path = root.join("library.json");
        let json_bytes = read_file(&json_path)?;
        let text = String::from_utf8(json_bytes.clone())
            .map_err(|_| structure(&json_path, 1, "the file is not valid UTF-8"))?;
        let parsed: LibraryJson = serde_json::from_str(&text)
            .map_err(|error| structure(&json_path, error.line(), error.to_string()))?;
        if parsed.format != 1 {
            return Err(structure(
                &json_path,
                1,
                format!("format {} needs a newer Kelvin", parsed.format),
            ));
        }
        validate_header(&json_path, &parsed.name, &parsed.categories)?;
        let categories = parsed.categories;
        not_symlink(&root.join("parts"))?;
        if root.join("symbols").exists() {
            scan_no_symlinks(&root.join("symbols"))?;
        }
        if root.join("footprints").exists() {
            scan_no_symlinks(&root.join("footprints"))?;
        }
        let mut files = BTreeMap::new();
        files.insert(json_path.clone(), json_bytes);
        let mut components = Vec::new();
        let mut ids = BTreeMap::new();
        let mut component_tables = BTreeMap::new();
        let mut reference_tables = BTreeMap::new();
        let mut supplier_tables = BTreeMap::new();
        for category in &categories {
            let folder = root.join("parts").join(&category.id);
            not_symlink(&folder)?;
            let components_path = folder.join("components.csv");
            let components_bytes = read_file(&components_path)?;
            files.insert(components_path.clone(), components_bytes.clone());
            let table = csv(&components_path, components_bytes)?;
            let category_fields = category.fields.clone();
            let wanted = [
                "id",
                "status",
                "value",
                "description",
                "symbol",
                "footprint",
                "datasheet",
            ];
            let names = header(
                &components_path,
                &table,
                &[
                    "id",
                    "status",
                    "value",
                    "description",
                    "symbol",
                    "footprint",
                    "datasheet",
                ],
                &["id", "status", "value", "symbol"],
                &category_fields,
            )?;
            let mandatory: BTreeSet<&str> = wanted.into_iter().collect();
            if names.len() != 7 + category.fields.len() {
                return Err(structure(
                    &components_path,
                    1,
                    "the columns are not exactly the standard columns and the category fields",
                ));
            }
            for (row_index, row) in table.rows.iter().enumerate().skip(1) {
                if row.cells.len() != names.len() {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!("the row has {} cells, not {}", row.cells.len(), names.len()),
                    ));
                }
                let get = |name: &str| {
                    names
                        .iter()
                        .position(|found| found == name)
                        .map_or("", |index| row.cells[index].text.as_str())
                };
                let id = get("id");
                if !valid_id(id) {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!("id {id:?} must match [A-Za-z0-9._-] and be at most 64 characters"),
                    ));
                }
                if let Some(other) =
                    ids.insert(id.to_ascii_lowercase(), (components_path.clone(), row.line))
                {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!(
                            "id {id:?} is already used at {} line {}",
                            other.0.display(),
                            other.1
                        ),
                    ));
                }
                let status = Status::parse(get("status")).ok_or_else(|| {
                    structure(
                        &components_path,
                        row.line,
                        format!(
                            "status {:?} is not draft, approved or retired",
                            get("status")
                        ),
                    )
                })?;
                if get("value").is_empty() {
                    return Err(structure(&components_path, row.line, "value is empty"));
                }
                let symbol = get("symbol");
                if !valid_lib_id(symbol) {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!("symbol {symbol:?} is not NICKNAME:NAME"),
                    ));
                }
                let footprint = get("footprint");
                if !footprint.is_empty() && !valid_lib_id(footprint) {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!("footprint {footprint:?} is not NICKNAME:NAME"),
                    ));
                }
                let mut component_fields = BTreeMap::new();
                for field in &category.fields {
                    component_fields.insert(field.clone(), get(field).to_string());
                }
                for extra in names.iter().filter(|name| {
                    !mandatory.contains(name.as_str()) && !category.fields.contains(name)
                }) {
                    return Err(structure(
                        &components_path,
                        row.line,
                        format!("unknown column {extra:?}"),
                    ));
                }
                components.push(Component {
                    id: id.to_string(),
                    category: category.id.clone(),
                    status,
                    value: get("value").to_string(),
                    description: get("description").to_string(),
                    symbol: symbol.to_string(),
                    footprint: footprint.to_string(),
                    datasheet: get("datasheet").to_string(),
                    fields: component_fields,
                    references: Vec::new(),
                    file: components_path.clone(),
                    line: row.line,
                    row: row_index,
                });
            }
            component_tables.insert(category.id.clone(), table);
            for (file, tables) in [
                ("references.csv", &mut reference_tables),
                ("suppliers.csv", &mut supplier_tables),
            ] {
                let path = category_path(&root, &category.id, file);
                if let Some(bytes) = optional_file(&path)? {
                    files.insert(path.clone(), bytes.clone());
                    tables.insert(category.id.clone(), csv(&path, bytes)?);
                }
            }
        }
        let mut library = ComponentLibrary {
            path: root,
            name: parsed.name,
            categories,
            components,
            files,
            component_tables,
            reference_tables,
            supplier_tables,
        };
        library.read_references()?;
        Ok(library)
    }

    fn read_references(&mut self) -> Result<(), LibraryError> {
        for category in self.categories.clone() {
            if let Some(table) = self.reference_tables.get(&category.id) {
                let path = table.path.clone();
                header(
                    &path,
                    table,
                    &["component", "manufacturer", "mpn"],
                    &["component", "manufacturer", "mpn"],
                    &[],
                )?;
                let names: Vec<String> = table.rows[0]
                    .cells
                    .iter()
                    .map(|cell| cell.text.clone())
                    .collect();
                if names != ["component", "manufacturer", "mpn"] {
                    return Err(structure(
                        &path,
                        1,
                        "the columns must be component,manufacturer,mpn in that order",
                    ));
                }
                for (row_index, row) in table.rows.iter().enumerate().skip(1) {
                    if row.cells.len() != 3 {
                        return Err(structure(
                            &path,
                            row.line,
                            format!("the row has {} cells, not 3", row.cells.len()),
                        ));
                    }
                    let id = row.cells[0].text.clone();
                    let Some(component) = self
                        .components
                        .iter_mut()
                        .find(|component| component.category == category.id && component.id == id)
                    else {
                        continue;
                    };
                    component.references.push(Reference {
                        manufacturer: row.cells[1].text.clone(),
                        mpn: row.cells[2].text.clone(),
                        suppliers: Vec::new(),
                        row: row_index,
                        line: row.line,
                    });
                }
            }
            if let Some(table) = self.supplier_tables.get(&category.id) {
                let path = table.path.clone();
                header(
                    &path,
                    table,
                    &["manufacturer", "mpn", "supplier", "sku", "url"],
                    &["manufacturer", "mpn", "supplier", "sku", "url"],
                    &[],
                )?;
                let names: Vec<String> = table.rows[0]
                    .cells
                    .iter()
                    .map(|cell| cell.text.clone())
                    .collect();
                if names != ["manufacturer", "mpn", "supplier", "sku", "url"] {
                    return Err(structure(
                        &path,
                        1,
                        "the columns must be manufacturer,mpn,supplier,sku,url in that order",
                    ));
                }
                for (row_index, row) in table.rows.iter().enumerate().skip(1) {
                    if row.cells.len() != 5 {
                        return Err(structure(
                            &path,
                            row.line,
                            format!("the row has {} cells, not 5", row.cells.len()),
                        ));
                    }
                    for component in self
                        .components
                        .iter_mut()
                        .filter(|component| component.category == category.id)
                    {
                        if let Some(reference) = component.references.iter_mut().find(|reference| {
                            reference.manufacturer == row.cells[0].text
                                && reference.mpn == row.cells[1].text
                        }) {
                            reference.suppliers.push(Supplier {
                                supplier: row.cells[2].text.clone(),
                                sku: row.cells[3].text.clone(),
                                url: row.cells[4].text.clone(),
                                row: row_index,
                                line: row.line,
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components
            .iter()
            .find(|component| component.id.eq_ignore_ascii_case(id))
    }

    pub fn category(&self, id: &str) -> Option<&Category> {
        self.categories.iter().find(|category| category.id == id)
    }

    pub fn owns_symbol(&self, lib_id: &str) -> bool {
        lib_id.split_once(':').is_some_and(|(nickname, _)| {
            self.path
                .join("symbols")
                .join(format!("{nickname}.kicad_sym"))
                .is_file()
        })
    }

    pub fn owns_footprint(&self, lib_id: &str) -> bool {
        lib_id.split_once(':').is_some_and(|(nickname, _)| {
            self.path
                .join("footprints")
                .join(format!("{nickname}.pretty"))
                .is_dir()
        })
    }

    pub fn validate_inside(&self, path: &Path) -> Result<(), LibraryError> {
        let path = std::path::absolute(path).map_err(|error| io(path, error))?;
        if !below_root(&self.path, &path) {
            return Err(refused(format!(
                "{} is outside the library folder",
                path.display()
            )));
        }
        check_own_path(&path)
    }
    pub fn revision(&self) -> String {
        let mut data = Vec::new();
        for (path, bytes) in &self.files {
            data.extend_from_slice(path.to_string_lossy().as_bytes());
            data.push(0);
            data.extend_from_slice(bytes);
            data.push(0);
        }
        crate::project::backup::sha256_hex(&data)
    }

}
