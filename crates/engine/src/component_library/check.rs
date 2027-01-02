use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{Component, ComponentLibrary};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub file: PathBuf,
    pub line: usize,
    pub component: String,
    pub message: String,
}

fn problem(file: &Path, line: usize, component: &str, message: impl Into<String>) -> Problem {
    Problem {
        file: file.to_path_buf(),
        line,
        component: component.to_string(),
        message: message.into(),
    }
}

fn symbol_in_file(library: &ComponentLibrary, symbol: &str) -> bool {
    let Some((nickname, name)) = symbol.split_once(':') else {
        return false;
    };
    let path = library
        .path
        .join("symbols")
        .join(format!("{nickname}.kicad_sym"));
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    crate::sch::parse_symbol_lib(&text)
        .is_ok_and(|lib| lib.symbols.iter().any(|item| item.name == name))
}

fn footprint_in_dir(library: &ComponentLibrary, footprint: &str) -> bool {
    let Some((nickname, name)) = footprint.split_once(':') else {
        return false;
    };
    library
        .path
        .join("footprints")
        .join(format!("{nickname}.pretty"))
        .join(format!("{name}.kicad_mod"))
        .is_file()
}

fn datasheet_inside(library: &ComponentLibrary, datasheet: &str) -> bool {
    if datasheet.is_empty() || datasheet.starts_with("http://") || datasheet.starts_with("https://")
    {
        return true;
    }
    let path = Path::new(datasheet);
    if path.is_absolute()
        || path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return false;
    }
    library.path.join(path).is_file()
}

pub fn check(library: &ComponentLibrary) -> Vec<Problem> {
    let mut out = Vec::new();
    for component in &library.components {
        component_problems(library, component, &mut out);
    }
    for (category, table) in &library.reference_tables {
        for row in table.rows.iter().skip(1) {
            let id = &row.cells[0].text;
            if !library
                .components
                .iter()
                .any(|component| component.category == *category && component.id == *id)
            {
                out.push(problem(
                    &table.path,
                    row.line,
                    id,
                    "the reference names no component",
                ));
            }
        }
    }
    for (category, table) in &library.supplier_tables {
        for row in table.rows.iter().skip(1) {
            let found = library
                .components
                .iter()
                .filter(|component| component.category == *category)
                .flat_map(|component| &component.references)
                .any(|reference| {
                    reference.manufacturer == row.cells[0].text
                        && reference.mpn == row.cells[1].text
                });
            if !found {
                out.push(problem(
                    &table.path,
                    row.line,
                    "",
                    "the supplier names no reference",
                ));
            }
        }
    }
    out.sort_by(|a, b| (&a.file, a.line, &a.component).cmp(&(&b.file, b.line, &b.component)));
    out
}

pub fn component_problems(
    library: &ComponentLibrary,
    component: &Component,
    out: &mut Vec<Problem>,
) {
    if component.references.is_empty() {
        out.push(problem(
            &component.file,
            component.line,
            &component.id,
            "the component has no references",
        ));
    }
    if library.owns_symbol(&component.symbol) && !symbol_in_file(library, &component.symbol) {
        out.push(problem(
            &component.file,
            component.line,
            &component.id,
            format!("the library does not hold symbol {}", component.symbol),
        ));
    }
    if library.owns_footprint(&component.footprint)
        && !footprint_in_dir(library, &component.footprint)
    {
        out.push(problem(
            &component.file,
            component.line,
            &component.id,
            format!(
                "the library does not hold footprint {}",
                component.footprint
            ),
        ));
    }
    if !datasheet_inside(library, &component.datasheet) {
        out.push(problem(
            &component.file,
            component.line,
            &component.id,
            format!(
                "datasheet {:?} is neither empty, http(s), nor a relative path inside the library",
                component.datasheet
            ),
        ));
    }
}
