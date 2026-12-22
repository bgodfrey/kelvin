// Port of KiCad 10.0.8 common/libraries/library_manager.cpp (loadTables, loadNestedTables, Rows) and common/libraries/library_table.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::project::env_vars::Environment;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::project::LibraryScope;

use super::LibraryKind;

pub const TABLE_ROW_TYPE: &str = "Table";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryRow {
    pub nickname: String,
    pub library_type: String,
    pub uri: String,
    pub path: PathBuf,
    pub options: String,
    pub description: String,
    pub disabled: bool,
    pub hidden: bool,
    pub scope: LibraryScopeName,
    pub table: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryScopeName {
    Global,
    Project,
}

impl From<LibraryScope> for LibraryScopeName {
    fn from(scope: LibraryScope) -> LibraryScopeName {
        match scope {
            LibraryScope::Global => LibraryScopeName::Global,
            LibraryScope::Project => LibraryScopeName::Project,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TableProblem {
    pub table: PathBuf,
    pub message: String,
}

pub struct TableFiles {
    pub global: Option<PathBuf>,
    pub project: Option<PathBuf>,
}

impl TableFiles {
    pub fn find(kind: LibraryKind, settings_dir: Option<&Path>, stock_dir: Option<&Path>, project_dir: Option<&Path>) -> TableFiles {
        let file = kind.table_file();
        let user = settings_dir.map(|dir| dir.join(file));
        let stock = stock_dir.map(|dir| dir.join("template").join(file));
        TableFiles {
            global: [user, stock].into_iter().flatten().find(|path| path.is_file()),
            project: project_dir.map(|dir| dir.join(file)).filter(|path| path.is_file()),
        }
    }
}

fn table_type(kind: LibraryKind) -> LibraryTableType {
    match kind {
        LibraryKind::Symbol => LibraryTableType::Symbol,
        LibraryKind::Footprint => LibraryTableType::Footprint,
    }
}

pub fn merged_rows(kind: LibraryKind, files: &TableFiles, environment: &Environment) -> (Vec<LibraryRow>, Vec<TableProblem>) {
    let mut order: Vec<String> = Vec::new();
    let mut rows: BTreeMap<String, LibraryRow> = BTreeMap::new();
    let mut problems = Vec::new();
    for (path, scope) in [(&files.global, LibraryScope::Global), (&files.project, LibraryScope::Project)] {
        let Some(path) = path else { continue };
        let mut seen = vec![path.clone()];
        match LibraryTable::read(path, table_type(kind)) {
            Ok(table) => collect(&table, path, scope, false, environment, &mut seen, &mut order, &mut rows, &mut problems),
            Err(error) => problems.push(TableProblem { table: path.clone(), message: error.to_string() }),
        }
    }
    (order.into_iter().filter_map(|nickname| rows.remove(&nickname)).collect(), problems)
}

pub fn configured_rows(kind: LibraryKind, settings_dir: Option<&Path>, project_dir: Option<&Path>, environment: &Environment) -> Vec<LibraryRow> {
    merged_rows(kind, &TableFiles::find(kind, settings_dir, None, project_dir), environment).0
}

#[allow(clippy::too_many_arguments)]
fn collect(
    table: &LibraryTable,
    path: &Path,
    scope: LibraryScope,
    parent_hidden: bool,
    environment: &Environment,
    seen: &mut Vec<PathBuf>,
    order: &mut Vec<String>,
    rows: &mut BTreeMap<String, LibraryRow>,
    problems: &mut Vec<TableProblem>,
) {
    let base_dir = path.parent().unwrap_or(Path::new(""));
    for row in &table.rows {
        let hidden = row.hidden || parent_hidden;
        let resolved = row.resolved_uri(environment, base_dir);
        if row.library_type == TABLE_ROW_TYPE {
            if row.disabled {
                continue;
            }
            if seen.contains(&resolved) {
                problems.push(TableProblem { table: resolved, message: "A reference to this library table already exists".to_string() });
                continue;
            }
            seen.push(resolved.clone());
            match LibraryTable::read(&resolved, table.table_type) {
                Ok(child) => collect(&child, &resolved, scope, hidden, environment, seen, order, rows, problems),
                Err(error) => problems.push(TableProblem { table: resolved, message: error.to_string() }),
            }
            continue;
        }
        if !rows.contains_key(&row.nickname) {
            order.push(row.nickname.clone());
        }
        rows.insert(row.nickname.clone(), library_row(row, resolved, hidden, scope, path));
    }
}

fn library_row(row: &LibraryTableRow, path: PathBuf, hidden: bool, scope: LibraryScope, table: &Path) -> LibraryRow {
    LibraryRow {
        nickname: row.nickname.clone(),
        library_type: row.library_type.clone(),
        uri: row.uri.clone(),
        path,
        options: row.options.clone(),
        description: row.description.clone(),
        disabled: row.disabled,
        hidden,
        scope: scope.into(),
        table: table.to_path_buf(),
    }
}

pub fn add_common_settings(environment: &mut Environment, settings_dir: Option<&Path>) {
    let Some(text) = settings_dir.and_then(|dir| std::fs::read_to_string(dir.join("kicad_common.json")).ok()) else { return };
    let Ok(serde_json::Value::Object(root)) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let Some(serde_json::Value::Object(vars)) = root.get("environment").and_then(|env| env.get("vars")) else { return };
    for (name, value) in vars {
        let defined_externally = std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if let (false, Some(value)) = (defined_externally, value.as_str()) {
            environment.set(name, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = crate::test_ref::scratch(&format!("library-{name}"));
            TempDir(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn table(rows: &[(&str, &str, &str, &str)]) -> String {
        let mut text = String::from("(sym_lib_table\n\t(version 7)\n");
        for (name, library_type, uri, flags) in rows {
            text.push_str(&format!("\t(lib (name \"{name}\") (type \"{library_type}\") (uri \"{uri}\") (options \"\") (descr \"{name} d\"){flags})\n"));
        }
        text.push_str(")\n");
        text
    }

    fn nicknames(rows: &[LibraryRow]) -> Vec<(&str, &str, bool)> {
        rows.iter().map(|row| (row.nickname.as_str(), row.uri.as_str(), row.hidden)).collect()
    }

    #[test]
    fn a_project_row_replaces_the_global_row_and_keeps_its_place() {
        let dir = TempDir::new("precedence");
        let global = dir.write("global", &table(&[("A", "KiCad", "a.kicad_sym", ""), ("B", "KiCad", "global_b.kicad_sym", "")]));
        let project = dir.write("project", &table(&[("C", "KiCad", "c.kicad_sym", ""), ("B", "KiCad", "project_b.kicad_sym", "")]));
        let files = TableFiles { global: Some(global), project: Some(project.clone()) };
        let (rows, problems) = merged_rows(LibraryKind::Symbol, &files, &Environment::new());
        assert!(problems.is_empty());
        assert_eq!(nicknames(&rows), [("A", "a.kicad_sym", false), ("B", "project_b.kicad_sym", false), ("C", "c.kicad_sym", false)]);
        assert_eq!(rows[1].scope, LibraryScopeName::Project);
        assert_eq!(rows[1].table, project);
        assert_eq!(rows[0].scope, LibraryScopeName::Global);
    }

    #[test]
    fn nested_tables_expand_in_place_with_disabled_and_hidden_rows() {
        let dir = TempDir::new("nested");
        dir.write("inner", &table(&[("X", "KiCad", "x.kicad_sym", ""), ("Y", "KiCad", "y.kicad_sym", " (disabled)")]));
        dir.write("off", &table(&[("Z", "KiCad", "z.kicad_sym", "")]));
        let global = dir.write(
            "global",
            &table(&[
                ("First", "KiCad", "f.kicad_sym", ""),
                ("Inner", "Table", "inner", " (hidden)"),
                ("Off", "Table", "off", " (disabled)"),
                ("Last", "KiCad", "l.kicad_sym", ""),
            ]),
        );
        let files = TableFiles { global: Some(global), project: None };
        let (rows, problems) = merged_rows(LibraryKind::Symbol, &files, &Environment::new());
        assert!(problems.is_empty());
        assert_eq!(nicknames(&rows), [("First", "f.kicad_sym", false), ("X", "x.kicad_sym", true), ("Y", "y.kicad_sym", true), ("Last", "l.kicad_sym", false)]);
        assert!(rows[2].disabled);
        assert_eq!(rows[1].path, dir.0.join("x.kicad_sym"));
    }

    #[test]
    fn a_relative_uri_of_a_global_or_nested_table_starts_at_the_project_folder() {
        let dir = TempDir::new("cwd");
        for folder in ["settings", "project"] {
            std::fs::create_dir_all(dir.0.join(folder)).unwrap();
        }
        std::fs::write(dir.0.join("project/inner"), table(&[("Inner", "KiCad", "libs/i.kicad_sym", "")])).unwrap();
        let global = dir.0.join("settings/sym-lib-table");
        std::fs::write(&global, table(&[("Own", "KiCad", "libs/o.kicad_sym", ""), ("More", "Table", "inner", "")])).unwrap();
        let mut environment = Environment::new();
        environment.set("KIPRJMOD", &dir.0.join("project").to_string_lossy());
        let files = TableFiles { global: Some(global), project: None };
        let (rows, problems) = merged_rows(LibraryKind::Symbol, &files, &environment);
        assert_eq!(problems, []);
        assert_eq!(rows.iter().map(|row| row.path.clone()).collect::<Vec<_>>(), [dir.0.join("project/libs/o.kicad_sym"), dir.0.join("project/libs/i.kicad_sym")]);
    }

    #[test]
    fn a_table_that_names_itself_is_reported_and_skipped() {
        let dir = TempDir::new("loop");
        let global = dir.write("global", &table(&[("Self", "Table", "global", ""), ("A", "KiCad", "a.kicad_sym", ""), ("Gone", "Table", "missing", "")]));
        let files = TableFiles { global: Some(global), project: None };
        let (rows, problems) = merged_rows(LibraryKind::Symbol, &files, &Environment::new());
        assert_eq!(nicknames(&rows), [("A", "a.kicad_sym", false)]);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].message.contains("already exists"));
    }

    #[test]
    fn the_user_table_wins_over_the_stock_table_and_variables_expand() {
        let dir = TempDir::new("stock");
        std::fs::create_dir_all(dir.0.join("user")).unwrap();
        std::fs::create_dir_all(dir.0.join("stock/template")).unwrap();
        std::fs::write(dir.0.join("stock/template/sym-lib-table"), table(&[("Stock", "KiCad", "${SYMS}/s.kicad_sym", "")])).unwrap();
        let mut environment = Environment::new();
        let symbols = dir.0.join("symbols");
        environment.set("SYMS", &symbols.to_string_lossy());
        let user_dir = dir.0.join("user");
        let stock_dir = dir.0.join("stock");
        let files = TableFiles::find(LibraryKind::Symbol, Some(&user_dir), Some(&stock_dir), None);
        let (rows, _) = merged_rows(LibraryKind::Symbol, &files, &environment);
        assert_eq!(rows[0].path, symbols.join("s.kicad_sym"));
        std::fs::write(user_dir.join("sym-lib-table"), table(&[("Mine", "KiCad", "m.kicad_sym", "")])).unwrap();
        let files = TableFiles::find(LibraryKind::Symbol, Some(&user_dir), Some(&stock_dir), None);
        let (rows, _) = merged_rows(LibraryKind::Symbol, &files, &environment);
        assert_eq!(nicknames(&rows), [("Mine", "m.kicad_sym", false)]);
    }

    #[test]
    fn a_settings_folder_without_library_tables_gives_the_checks_no_libraries_whatever_the_stock_template_lists() {
        let stock = crate::project::env_vars::stock_data_dir().expect("KICAD_CLI is set");
        assert!(stock.join("template/fp-lib-table").is_file() && stock.join("template/sym-lib-table").is_file());
        let dir = TempDir::new("no-tables");
        let environment = Environment::from_process();
        for kind in [LibraryKind::Symbol, LibraryKind::Footprint] {
            assert_eq!(configured_rows(kind, Some(&dir.0), None, &environment), Vec::new());
        }
    }

    #[test]
    fn common_settings_variables_fill_in_what_the_process_lacks() {
        let dir = TempDir::new("common");
        dir.write("kicad_common.json", "{\"environment\":{\"vars\":{\"KELVIN_TEST_ONLY_IN_FILE\":\"/from/file\",\"PATH\":\"/never\"}}}");
        let mut environment = Environment::new();
        add_common_settings(&mut environment, Some(&dir.0));
        assert_eq!(environment.get("KELVIN_TEST_ONLY_IN_FILE"), Some("/from/file"));
        assert_eq!(environment.get("PATH"), None);
    }
}
