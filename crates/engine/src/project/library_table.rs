// Port of KiCad 10.0.8 common/libraries/library_table.cpp and common/libraries/library_table_parser.cpp.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use super::env_vars::Environment;
use crate::sexpr::{self, FormatMode};

const OPTIONS_SEPARATOR: char = '|';
const WRITTEN_TABLE_VERSION: i64 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LibraryTableType {
    Symbol,
    Footprint,
    DesignBlock,
}

impl LibraryTableType {
    fn keyword(self) -> &'static str {
        match self {
            LibraryTableType::Symbol => "sym_lib_table",
            LibraryTableType::Footprint => "fp_lib_table",
            LibraryTableType::DesignBlock => "design_block_lib_table",
        }
    }

    fn from_keyword(keyword: &str) -> Option<LibraryTableType> {
        [LibraryTableType::Symbol, LibraryTableType::Footprint, LibraryTableType::DesignBlock].into_iter().find(|t| t.keyword() == keyword)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryTableRow {
    pub nickname: String,
    pub library_type: String,
    pub uri: String,
    pub options: String,
    pub description: String,
    pub disabled: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryTable {
    pub table_type: LibraryTableType,
    pub version: Option<i64>,
    pub rows: Vec<LibraryTableRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryTableError {
    Syntax(sexpr::ParseError),
    UnknownTableType(String),
    UnexpectedItem { offset: usize },
    WrongTableType,
    Io(String),
}

impl fmt::Display for LibraryTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryTableError::Syntax(error) => write!(f, "syntax error: {error}"),
            LibraryTableError::UnknownTableType(name) => write!(f, "unknown library table type '{name}'"),
            LibraryTableError::UnexpectedItem { offset } => write!(f, "unexpected item at byte {offset}"),
            LibraryTableError::WrongTableType => f.write_str("the library table is of the wrong type"),
            LibraryTableError::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for LibraryTableError {}

impl LibraryTable {
    pub fn read(path: &Path, expected: LibraryTableType) -> Result<LibraryTable, LibraryTableError> {
        let text = std::fs::read_to_string(path).map_err(|error| LibraryTableError::Io(format!("{}: {error}", path.display())))?;
        if text.len() <= 1 {
            return Ok(LibraryTable { table_type: expected, version: None, rows: Vec::new() });
        }
        let table = LibraryTable::parse(&text)?;
        if table.table_type != expected {
            return Err(LibraryTableError::WrongTableType);
        }
        Ok(table)
    }

    pub fn parse(text: &str) -> Result<LibraryTable, LibraryTableError> {
        let root = sexpr::parse_without_comments(text).map_err(LibraryTableError::Syntax)?;
        let table_type =
            LibraryTableType::from_keyword(root.name()).ok_or_else(|| LibraryTableError::UnknownTableType(root.name().to_string()))?;
        let mut table = LibraryTable { table_type, version: None, rows: Vec::new() };
        for item in root.args() {
            let list = item.as_list().ok_or(LibraryTableError::UnexpectedItem { offset: item.span().start })?;
            match list.name() {
                "version" => table.version = list.atom(0).and_then(|atom| atom.raw.parse().ok()),
                "lib" => table.rows.push(parse_row(list)?),
                _ => return Err(LibraryTableError::UnexpectedItem { offset: list.span.start }),
            }
        }
        Ok(table)
    }

    pub fn write(&self) -> String {
        let mut writer = sexpr::Writer::new();
        writer.open(self.table_type.keyword());
        writer.open("version").sym(&WRITTEN_TABLE_VERSION.to_string()).close();
        for row in &self.rows {
            writer.open("lib");
            writer.open("name").string(&row.nickname).close();
            writer.open("type").string(&row.library_type).close();
            writer.open("uri").string(&row.uri.replace('\\', "/")).close();
            writer.open("options").string(&row.options).close();
            writer.open("descr").string(&row.description).close();
            if row.disabled {
                writer.open("disabled").close();
            }
            if row.hidden {
                writer.open("hidden").close();
            }
            writer.close();
        }
        writer.close();
        writer.finish(FormatMode::LibraryTable)
    }

    pub fn row(&self, nickname: &str) -> Option<&LibraryTableRow> {
        self.rows.iter().find(|row| row.nickname == nickname)
    }
}

fn parse_row(list: &sexpr::List<'_>) -> Result<LibraryTableRow, LibraryTableError> {
    let mut row = LibraryTableRow::default();
    for member in list.args() {
        let member = member.as_list().ok_or(LibraryTableError::UnexpectedItem { offset: member.span().start })?;
        let value = || member.atom(0).map(|atom| atom.raw.to_string()).unwrap_or_default();
        match member.name() {
            "name" => row.nickname = value(),
            "type" => row.library_type = value(),
            "uri" => row.uri = value(),
            "options" => row.options = value(),
            "descr" => row.description = value(),
            "hidden" => row.hidden = true,
            "disabled" => row.disabled = true,
            _ => return Err(LibraryTableError::UnexpectedItem { offset: member.span.start }),
        }
    }
    Ok(row)
}

impl LibraryTableRow {
    pub fn options_map(&self) -> BTreeMap<String, String> {
        parse_options(&self.options)
    }

    pub fn resolved_uri(&self, environment: &Environment, table_dir: &Path) -> PathBuf {
        let working_dir = environment.get("KIPRJMOD").filter(|dir| !dir.is_empty()).map_or(table_dir, Path::new);
        normalize(&working_dir.join(environment.expand(&self.uri, true)))
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if matches!(normalized.components().next_back(), Some(Component::Normal(_))) => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    normalized
}

pub fn parse_options(options: &str) -> BTreeMap<String, String> {
    let mut properties = BTreeMap::new();
    let mut chars = options.chars().peekable();
    while chars.peek().is_some() {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let mut pair = String::new();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek() == Some(&OPTIONS_SEPARATOR) {
                pair.push(chars.next().expect("a separator follows"));
            } else if c == OPTIONS_SEPARATOR {
                break;
            } else {
                pair.push(c);
            }
        }
        if pair.is_empty() {
            continue;
        }
        match pair.split_once('=') {
            Some((name, value)) => properties.insert(name.to_string(), value.to_string()),
            None => properties.insert(pair, String::new()),
        };
    }
    properties
}

pub fn format_options(properties: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (name, value) in properties {
        if !out.is_empty() {
            out.push(OPTIONS_SEPARATOR);
        }
        out.push_str(name);
        if !value.is_empty() {
            out.push('=');
            for c in value.chars() {
                if c == OPTIONS_SEPARATOR {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "(sym_lib_table\n\t(version 7)\n\t(lib (name \"A\") (type \"KiCad\") (uri \"${KIPRJMOD}/a.kicad_sym\") (options \"\") (descr \"d\"))\n\t(lib (name \"B\") (type \"KiCad\") (uri \"b.kicad_sym\") (options \"x=1|y\") (descr \"\") (disabled) (hidden))\n)\n";

    #[test]
    fn library_table_write_cases() {
        let cases: [(&str, fn()); 2] = [
            ("rows_round_trip", || {
                let table = LibraryTable::parse(TABLE).unwrap();
                assert_eq!(table.table_type, LibraryTableType::Symbol);
                assert_eq!(table.rows.len(), 2);
                assert!(table.rows[1].disabled && table.rows[1].hidden);
                assert_eq!(table.write(), TABLE);
            }),
            ("a_design_block_row_is_written_in_the_row_layout_of_the_other_tables", || {
                let layout = |keyword: &str| format!("({keyword}
	(version 7)
	(lib (name \"Blocks\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/Blocks.kicad_blocks\") (options \"\") (descr \"d\"))
	(lib (name \"Off\") (type \"KiCad\") (uri \"C:/blocks\") (options \"\") (descr \"\") (disabled) (hidden))
)
");
                for (keyword, table_type) in [("fp_lib_table", LibraryTableType::Footprint), ("sym_lib_table", LibraryTableType::Symbol), ("design_block_lib_table", LibraryTableType::DesignBlock)] {
                    let table = LibraryTable::parse(&layout(keyword)).unwrap();
                    assert_eq!(table.table_type, table_type);
                    assert_eq!(table.write(), layout(keyword));
                }
                let backslashes = LibraryTable::parse("(design_block_lib_table
	(version 7)
	(lib (name \"A\") (type \"KiCad\") (uri \"C:\\blocks\\a.kicad_blocks\") (options \"\") (descr \"\"))
)
").unwrap();
                assert!(backslashes.write().contains("(uri \"C:/blocks/a.kicad_blocks\")"), "LIBRARY_TABLE::Format writes the uri with forward slashes");
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn options_and_uris_resolve() {
        let row = LibraryTable::parse(TABLE).unwrap().rows[1].clone();
        assert_eq!(row.options_map()["x"], "1");
        assert_eq!(format_options(&row.options_map()), "x=1|y");
        let mut environment = Environment::new();
        environment.set("KIPRJMOD", "/work");
        let first = LibraryTable::parse(TABLE).unwrap().rows[0].clone();
        assert_eq!(first.resolved_uri(&environment, Path::new("/elsewhere")), Path::new("/work/a.kicad_sym"));
    }
}
