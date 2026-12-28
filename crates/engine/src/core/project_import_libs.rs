// Port of KiCad 10.0.8 kicad/import_proj.cpp (IMPORT_PROJ_HELPER::addLocalLibraries and joinSourceLibNicknames) with the
// MAIL_ADD_LOCAL_LIB handlers of eeschema/cross-probing.cpp and pcbnew/cross-probing.cpp.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::import::common::wx_log::WxLog;
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};

use super::project_import::{project_table, write_text};
use super::CommandError;

const SYMBOL_LIBRARY_TYPE: &str = "Altium";
const FOOTPRINT_LIBRARY_TYPE: &str = "Altium Designer";

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(super) fn source_library_nicknames(paths: &BTreeSet<String>) -> Vec<String> {
    paths.iter().map(|path| file_stem(Path::new(path))).filter(|nickname| !nickname.is_empty()).collect()
}

fn is_project_local(kind: LibraryTableType, file: &Path, source_dir: &Path) -> bool {
    if kind == LibraryTableType::Symbol {
        file.to_string_lossy().starts_with(source_dir.to_string_lossy().as_ref())
    } else {
        !source_dir.as_os_str().is_empty() && file.strip_prefix(source_dir).is_ok()
    }
}

pub(super) fn add_local_libraries(
    kind: LibraryTableType,
    names: &BTreeSet<String>,
    source_dir: &Path,
    project_dir: &Path,
    archive: Option<&Path>,
    log: &mut WxLog,
) -> Result<Vec<String>, CommandError> {
    let (table_file, mut table) = project_table(project_dir, kind)?;
    let library_type = if kind == LibraryTableType::Symbol { SYMBOL_LIBRARY_TYPE } else { FOOTPRINT_LIBRARY_TYPE };
    let mut added = false;
    let mut renamed = Vec::new();
    for name in names {
        let file = PathBuf::from(name);
        let Some(file_name) = file.file_name().map(|name| name.to_string_lossy().into_owned()) else { continue };
        let in_archive = archive.is_some_and(|root| file.starts_with(root));
        if archive.is_some() && (in_archive && !file.is_file() || !in_archive && file.starts_with(std::env::temp_dir())) {
            log.warning(&format!("The library '{file_name}' is not in the archive; it is not linked."));
            continue;
        }
        let (uri, nickname) = if in_archive || is_project_local(kind, &file, source_dir) {
            if !file.is_file() {
                continue;
            }
            let kept_name = if in_archive { free_library_name(&file, &file_name, project_dir, &table) } else { file_name.clone() };
            let target = project_dir.join(&kept_name);
            if file != target && !target.exists() {
                let copied = fs::copy(&file, &target);
                if copied.is_err() && (kind == LibraryTableType::Footprint || in_archive) {
                    log.error(&format!("Error copying library '{file_name}'."));
                    continue;
                }
            }
            let nickname = file_stem(Path::new(&kept_name));
            if nickname != file_stem(&file) {
                renamed.push(nickname.clone());
            }
            (format!("${{KIPRJMOD}}/{kept_name}"), nickname)
        } else {
            (file.display().to_string(), file_stem(&file))
        };
        if table.row(&nickname).is_none() {
            table.rows.push(LibraryTableRow { nickname, library_type: library_type.to_string(), uri, ..LibraryTableRow::default() });
            added = true;
        }
    }
    if added {
        write_text(&table_file, &table.write())?;
    }
    Ok(renamed)
}

fn free_library_name(file: &Path, file_name: &str, project_dir: &Path, table: &LibraryTable) -> String {
    let extension = file.extension().map(|extension| extension.to_string_lossy().into_owned()).unwrap_or_default();
    let mut name = file_name.to_string();
    let mut number = 1;
    loop {
        let target = project_dir.join(&name);
        let taken_file = target.exists() && fs::read(&target).ok() != fs::read(file).ok();
        let uri = format!("${{KIPRJMOD}}/{name}");
        let taken_row = table.row(&file_stem(Path::new(&name))).is_some_and(|row| row.uri != uri);
        if !taken_file && !taken_row {
            return name;
        }
        number += 1;
        name = format!("{}_{number}.{extension}", file_stem(file));
    }
}
