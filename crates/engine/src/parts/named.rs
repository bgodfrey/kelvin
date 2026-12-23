use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::check::{Verification, verify};
use super::create::{PinSpec, explicit_land, linked_symbol, number_pads_by_pins, package_land};
use super::{FileWrite, LIBRARY_NICKNAME, NAME_BYTES, PartError, PartLibrary, cleaned};
use crate::core::Design;
use crate::libeval::drc_rule::Severity;
use crate::library::tables::LibraryScopeName;
use crate::library::{LibraryKind, LibraryManager, LibraryRow};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::footprint_editor::checker::run_checks;
use crate::pcb::{parse_footprint, write_footprint};
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::symbol_editor::{dialog_symbol_name, symbol_name_in_use};
use crate::sch::{parse_symbol_lib, write_symbol_lib};

const TABLE_DESCRIPTION: &str = "Parts created in Kelvin";
const MOST_NICKNAME_BYTES: usize = 64;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedSpec {
    pub library: String,
    pub name: String,
    pub footprint_name: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub reference: String,
    pub package: Option<Value>,
    pub pads: Option<Value>,
    pub pin1_mark_mm: Option<Value>,
    pub pins: Vec<PinSpec>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NamedReport {
    pub name: String,
    pub library: String,
    pub symbol_id: String,
    pub footprint_id: String,
    pub symbol_file: String,
    pub footprint_folder: String,
    pub library_created: bool,
    pub units: i32,
    pub verification: Verification,
    pub notes: Vec<String>,
    pub written: Vec<PathBuf>,
}

pub struct PlannedNamed {
    pub report: NamedReport,
    pub writes: Vec<FileWrite>,
    pub symbol: LibSymbol,
    pub footprint: Footprint,
    pub rows: Option<[LibraryRow; 2]>,
}

impl PlannedNamed {
    pub fn stage_in(&self, manager: &mut LibraryManager) -> Result<(), PartError> {
        let text = |extension: &str| {
            let write = self.writes.iter().find(|write| write.path.extension().is_some_and(|found| found == extension));
            write.and_then(|write| std::str::from_utf8(&write.bytes).ok()).ok_or_else(|| bad(format!("the plan has no .{extension} text to stage")))
        };
        let symbols = parse_symbol_lib(text("kicad_sym")?).map_err(|error| bad(error.to_string()))?;
        let footprint = parse_footprint(text("kicad_mod")?).map_err(|error| bad(error.to_string()))?;
        manager.stage(&self.report.library, symbols, &self.footprint.fpid.item, footprint, self.rows.clone()).map_err(|error| bad(error.to_string()))
    }
}

fn staged_rows(project: &Path, library: &str, symbol_uri: &str, folder_uri: &str) -> [LibraryRow; 2] {
    let row = |kind: LibraryKind, uri: &str, path: PathBuf| LibraryRow {
        nickname: library.to_string(),
        library_type: "KiCad".to_string(),
        uri: uri.to_string(),
        path,
        options: String::new(),
        description: TABLE_DESCRIPTION.to_string(),
        disabled: false,
        hidden: false,
        scope: LibraryScopeName::Project,
        table: project.join(kind.table_file()),
    };
    [
        row(LibraryKind::Symbol, symbol_uri, project.join("libs").join(format!("{library}.kicad_sym"))),
        row(LibraryKind::Footprint, folder_uri, project.join("libs").join(format!("{library}.pretty"))),
    ]
}

fn bad(message: impl Into<String>) -> PartError {
    PartError::Spec(message.into())
}

fn check_nickname(library: &str) -> Result<(), PartError> {
    let plain = !library.is_empty() && library.len() <= MOST_NICKNAME_BYTES && library.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if !plain {
        return Err(bad(format!("library {library:?} must be 1 to {MOST_NICKNAME_BYTES} letters, digits, - or _; it names libs/<library>.kicad_sym and libs/<library>.pretty")));
    }
    if library.eq_ignore_ascii_case(LIBRARY_NICKNAME) {
        return Err(bad(format!("{LIBRARY_NICKNAME} belongs to register:true without library; name another library, or leave library out")));
    }
    Ok(())
}

fn check_file_name(what: &str, name: &str) -> Result<(), PartError> {
    if name.is_empty() || name.len() > NAME_BYTES || cleaned(name) != name {
        return Err(bad(format!("{what} {name:?} must be 1 to {NAME_BYTES} letters, digits or _ - . + , ( ), with no dot at either end and no device name such as CON")));
    }
    Ok(())
}

fn table_state(project: &Path, file: &str, kind: LibraryTableType, library: &str, uri: &str) -> Result<(LibraryTable, bool), PartError> {
    let path = project.join(file);
    let table = if path.is_file() {
        LibraryTable::read(&path, kind).map_err(|error| bad(format!("{}: {error}", path.display())))?
    } else if path.symlink_metadata().is_ok() {
        return Err(bad(format!("{} is not a file", path.display())));
    } else {
        LibraryTable { table_type: kind, version: None, rows: Vec::new() }
    };
    if let Some(row) = table.rows.iter().find(|row| row.nickname != library && row.nickname.eq_ignore_ascii_case(library)) {
        return Err(bad(format!("{file} has the library {:?}, which differs from {library:?} only in case; name another library", row.nickname)));
    }
    match table.row(library) {
        None => Ok((table, false)),
        Some(row) if row.uri == uri && row.library_type == "KiCad" && !row.disabled => Ok((table, true)),
        Some(row) => Err(bad(format!(
            "{file} already names the library {library} with the uri {} (type {}{}), not {uri}; name another library, or leave register:true out to add to the library as it is registered",
            row.uri,
            row.library_type,
            if row.disabled { ", disabled" } else { "" },
        ))),
    }
}

fn free_folder(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(meta) => meta.is_dir() && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none()),
    }
}

fn table_write(project: &Path, file: &str, mut table: LibraryTable, library: &str, uri: String) -> FileWrite {
    table.rows.push(LibraryTableRow { nickname: library.to_string(), library_type: "KiCad".to_string(), uri, description: TABLE_DESCRIPTION.to_string(), ..LibraryTableRow::default() });
    FileWrite { path: project.join(file), bytes: table.write().into_bytes() }
}

fn footprint_errors(design: &Design, footprint: &Footprint) -> Vec<String> {
    let issues = run_checks(footprint, None, &design.footprint_editor.settings);
    if issues.is_empty() {
        return Vec::new();
    }
    let settings = BoardDesignSettings::load(None, &Board::default());
    issues
        .iter()
        .filter(|issue| settings.severity(issue.code) == Severity::Error)
        .take(8)
        .map(|issue| format!("{}: {} {}", issue.code.settings_key(), issue.detail, issue.descriptions.join(", ")))
        .collect()
}

fn existing_symbols(file: &Path) -> Result<SymbolLib, PartError> {
    if file.is_file() {
        let failed = |error: &dyn std::fmt::Display| bad(format!("{}: {error}", file.display()));
        let text = std::fs::read_to_string(file).map_err(|error| failed(&error))?;
        let parsed = parse_symbol_lib(&text).map_err(|error| failed(&error))?;
        if write_symbol_lib(&parsed) != text {
            return Err(bad(format!("{} is not in the layout that Kelvin writes, so adding a symbol would reformat the symbols that are in it; open and save the library in the symbol editor first, or name another library", file.display())));
        }
        return Ok(parsed);
    }
    if file.symlink_metadata().is_ok() {
        return Err(bad(format!("{} is not a file", file.display())));
    }
    Ok(SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None })
}

pub fn plan_named(design: &Design, spec: &NamedSpec) -> Result<PlannedNamed, PartError> {
    let library = spec.library.as_str();
    check_nickname(library)?;
    let project = PartLibrary::open(&design.dir)?.project_dir;
    let name = spec.name.as_str();
    if name.is_empty() || dialog_symbol_name(name) != name {
        return Err(bad(format!("name {name:?} must not be empty or hold spaces or library separators")));
    }
    let footprint_name = spec.footprint_name.as_deref().unwrap_or(name);
    check_file_name("footprint name", footprint_name)?;
    let reference = if spec.reference.trim().is_empty() { "U" } else { spec.reference.trim() };

    let mut footprint = match (&spec.package, &spec.pads) {
        (Some(_), Some(_)) => return Err(bad("give package or pads, not both")),
        (Some(_), None) if spec.pin1_mark_mm.is_some() => return Err(bad("pin1_mark_mm goes with pads; a package draws its own pin 1 mark")),
        (Some(package), None) => package_land(footprint_name, package, &spec.description)?,
        (None, Some(pads)) => explicit_land(footprint_name, pads, &spec.description, spec.pin1_mark_mm.as_ref())?,
        (None, None) => return Err(bad("give pads, each placed in mm, or a package of datasheet sizes")),
    };
    if spec.package.is_some() {
        let pin_numbers: Vec<String> = spec.pins.iter().map(|pin| pin.number.clone()).collect();
        number_pads_by_pins(&mut footprint, &pin_numbers)?;
    }
    footprint.fpid = LibId { library: library.to_string(), item: footprint_name.to_string() };
    let errors = footprint_errors(design, &footprint);
    if !errors.is_empty() {
        return Err(bad(format!("the footprint fails the footprint checker: {}", errors.join("; "))));
    }
    let symbol = linked_symbol(library, name, reference, &spec.description, &spec.pins, &footprint)?;

    let libs = project.join("libs");
    let symbol_file = libs.join(format!("{library}.kicad_sym"));
    let folder = libs.join(format!("{library}.pretty"));
    let symbol_uri = format!("${{KIPRJMOD}}/libs/{library}.kicad_sym");
    let folder_uri = format!("${{KIPRJMOD}}/libs/{library}.pretty");
    let (symbol_table, symbol_registered) = table_state(&project, "sym-lib-table", LibraryTableType::Symbol, library, &symbol_uri)?;
    let (folder_table, folder_registered) = table_state(&project, "fp-lib-table", LibraryTableType::Footprint, library, &folder_uri)?;
    if symbol_registered != folder_registered {
        let (names, lacks) = if symbol_registered { ("sym-lib-table", "fp-lib-table") } else { ("fp-lib-table", "sym-lib-table") };
        return Err(bad(format!("{names} registers the library {library} and {lacks} does not; complete or remove that registration first, or name another library")));
    }
    let staged = design.library_manager.staged(library);
    let registered = symbol_registered || staged.is_some();
    if !registered {
        for kind in [LibraryKind::Symbol, LibraryKind::Footprint] {
            if design.library_manager.row(kind, library).is_ok() {
                return Err(bad(format!("another library table, such as the user's, already names a library {library}; name another library")));
            }
        }
        if symbol_file.symlink_metadata().is_ok() || !free_folder(&folder) {
            return Err(bad(format!("{} or {} exists but the project does not register {library}; Kelvin does not adopt files it did not register. Name another library, or register that one first", symbol_file.display(), folder.display())));
        }
    }

    let mut symbols = match staged {
        Some((held, _)) => held.clone(),
        None => existing_symbols(&symbol_file)?,
    };
    if symbol_name_in_use(&symbols, name) {
        return Err(bad(format!("{library}:{name} already exists, and this call never replaces a symbol; choose another name")));
    }
    let footprint_file = format!("{footprint_name}.kicad_mod");
    let staged_taken = staged.is_some_and(|(_, held)| held.holds(footprint_name));
    let taken = staged_taken || std::fs::read_dir(&folder).is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name().to_string_lossy().to_lowercase() == footprint_file.to_lowercase()));
    if taken {
        return Err(bad(format!("{library}:{footprint_name} already exists, and this call never replaces a footprint; choose another footprint_name")));
    }

    symbols.symbols.push(symbol.clone());
    let mut named = footprint.clone();
    named.fpid = LibId { library: String::new(), item: footprint_name.to_string() };
    let mut writes = vec![
        FileWrite { path: folder.join(&footprint_file), bytes: write_footprint(&named).into_bytes() },
        FileWrite { path: symbol_file, bytes: write_symbol_lib(&symbols).into_bytes() },
    ];
    let rows = (!registered).then(|| staged_rows(&project, library, &symbol_uri, &folder_uri));
    if !registered {
        writes.push(table_write(&project, "sym-lib-table", symbol_table, library, symbol_uri));
        writes.push(table_write(&project, "fp-lib-table", folder_table, library, folder_uri));
    }
    let report = NamedReport {
        name: name.to_string(),
        library: library.to_string(),
        symbol_id: format!("{library}:{name}"),
        footprint_id: format!("{library}:{footprint_name}"),
        symbol_file: format!("libs/{library}.kicad_sym"),
        footprint_folder: format!("libs/{library}.pretty"),
        library_created: !registered,
        units: symbol.unit_count,
        verification: verify(Some(&symbol), Some(&footprint)),
        notes: vec![if registered {
            format!("added to the library {library}, which the project already registers; nothing else in it changed")
        } else {
            format!("created the library {library} and registered it in sym-lib-table and fp-lib-table")
        }],
        written: Vec::new(),
    };
    Ok(PlannedNamed { report, writes, symbol, footprint, rows })
}

#[cfg(test)]
mod tests;
