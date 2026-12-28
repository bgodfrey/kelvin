use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use kelvin_engine::core::{Engine, checks::CheckSettings};
use kelvin_engine::jobs::RPT_SEVERITY_WARNING;
use kelvin_engine::libeval::drc_rule::Severity;
use kelvin_engine::library::{LibraryKind, split_lib_id};
use kelvin_engine::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::sch::erc::item::RPT_SEVERITY_IGNORE;
use kelvin_engine::sch::screen::SchItem;

pub(super) fn write(project: &Path, root: &Path, engine: &Engine) -> Result<(), String> {
    let design = engine.design();
    let schematic = design.schematic.as_ref().ok_or("Missing schematic")?;
    let (_, board) = design.board.as_ref().ok_or("Missing board")?;
    let symbols = schematic.screens.iter().flat_map(|held| {
        held.screen.items.iter().filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.lib_id.format()),
            _ => None,
        })
    });
    let footprints = board.footprints.iter().map(|fp| fp.fpid.format());
    let manager = engine.libraries();
    let stock = kelvin_engine::project::env_vars::stock_data_dir().ok_or("KiCad stock libraries unavailable")?;
    for (kind, table_type, file, ids) in [
        (
            LibraryKind::Symbol,
            LibraryTableType::Symbol,
            "sym-lib-table",
            symbols.collect::<BTreeSet<_>>(),
        ),
        (
            LibraryKind::Footprint,
            LibraryTableType::Footprint,
            "fp-lib-table",
            footprints.collect(),
        ),
    ] {
        let mut rows = BTreeMap::new();
        for id in ids {
            let (nickname, _) = split_lib_id(&id).map_err(|e| e.to_string())?;
            match kind {
                LibraryKind::Symbol => manager.symbol(&id).map(|_| ()),
                LibraryKind::Footprint => manager.footprint(&id).map(|_| ()),
            }
            .map_err(|e| format!("Cannot resolve {id}: {e}"))?;
            if rows.contains_key(nickname) {
                continue;
            }
            let row = manager.row(kind, nickname).map_err(|e| e.to_string())?;
            let (directory, variable) = match kind {
                LibraryKind::Symbol => ("symbols", "KICAD10_SYMBOL_DIR"),
                LibraryKind::Footprint => ("footprints", "KICAD10_FOOTPRINT_DIR"),
            };
            let folder = stock.join(directory).canonicalize().map_err(|e| e.to_string())?;
            let library = row.path.canonicalize().map_err(|e| e.to_string())?;
            let name = library.strip_prefix(folder).map_err(|_| format!("{nickname} does not resolve to its stock library."))?;
            let name = name.to_str().ok_or("Invalid library filename")?.replace('\\', "/");
            rows.insert(
                nickname.to_owned(),
                LibraryTableRow {
                    nickname: row.nickname.clone(),
                    library_type: row.library_type.clone(),
                    uri: format!("${{{variable}}}/{name}"),
                    options: row.options.clone(),
                    ..Default::default()
                },
            );
        }
        let table = LibraryTable {
            table_type,
            version: None,
            rows: rows.into_values().collect(),
        };
        fs::write(root.join(file), table.write()).map_err(|e| format!("{file}: {e}"))?;
    }

    let text = fs::read_to_string(project).map_err(|e| e.to_string())?;
    let mut file = ProjectFile::load(&text).map_err(|e| e.to_string())?;
    let mut settings = CheckSettings::load(&file);
    for severity in settings.erc_severities.values_mut() {
        if *severity == RPT_SEVERITY_IGNORE {
            *severity = RPT_SEVERITY_WARNING;
        }
    }
    for severity in settings.drc_severities.values_mut() {
        if *severity == Severity::Ignore {
            *severity = Severity::Warning;
        }
    }
    settings.write(&mut file);
    fs::write(project, file.write()).map_err(|e| e.to_string())
}
