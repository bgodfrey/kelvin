// Port of KiCad 10.0.8 eeschema/files-io.cpp (SCH_EDIT_FRAME::importFile) and eeschema/sch_footprint_field_reconciler.cpp
// for the schematic loaders of Eagle, CADSTAR and PADS, as a save leaves the result on disk.
// `importFile` sets the empty drawing sheet in memory only: `Engine::use_empty_drawing_sheet` does that for the session and the next save writes the file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::io_error::IoError;
use crate::import::altium::project_files::altium_project_documents;
use crate::import::altium::sch_file as altium_load;
use crate::import::altium::sch_project as altium_project;
use crate::import::cadstar::sch_load as cadstar_load;
use crate::import::common::wx_log::WxLog;
use crate::import::eagle::sch_io_eagle;
use crate::import::easyeda::sch as easyeda_load;
use crate::import::easyedapro::sch as easyedapro_load;
use crate::import::geda;
use crate::import::ltspice;
use crate::import::pads::sch_load as pads_load;
use crate::library::LibraryManager;
use crate::project::library_table::LibraryTableType;
use crate::project::project_file::{NetClass as ProjectNetClass, ProjectFile};
use crate::sch::bus_aliases::{project_bus_aliases, schematic_bus_aliases};
use crate::sch::field::FieldId;
use crate::sch::hierarchy::Schematic;
use crate::sch::items::BusAlias;
use crate::sch::screen::SchItem;
use crate::sch::{SymbolLib, write_screen, write_symbol_lib};

use super::commit::Commit;
use super::design::{Design, DocId};
use super::project_import::{kicad_row, project_table, write, write_text};
use super::{CommandError, refused, sch_wire};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SchematicFormat {
    Eagle,
    Cadstar,
    Pads,
    Altium,
    Easyeda,
    Easyedapro,
    Geda,
    Ltspice,
}

impl SchematicFormat {
    pub(super) fn parse(name: &str) -> Option<SchematicFormat> {
        match name {
            "eagle" => Some(SchematicFormat::Eagle),
            "cadstar" => Some(SchematicFormat::Cadstar),
            "pads" => Some(SchematicFormat::Pads),
            "altium" => Some(SchematicFormat::Altium),
            "easyeda" => Some(SchematicFormat::Easyeda),
            "easyedapro" => Some(SchematicFormat::Easyedapro),
            "geda" => Some(SchematicFormat::Geda),
            "ltspice" => Some(SchematicFormat::Ltspice),
            _ => None,
        }
    }

    pub(super) fn is_project_format(self) -> bool {
        self != SchematicFormat::Ltspice
    }
}

struct Loaded {
    schematic: Schematic,
    sheet_names: Vec<String>,
    library: Option<(String, SymbolLib)>,
    text_variables: Vec<(String, String)>,
    bus_aliases: Vec<(String, Vec<String>)>,
    subpart_id_separator: Option<char>,
    default_line_widths: (Option<i32>, Option<i32>),
}

impl Loaded {
    fn of(schematic: Schematic) -> Loaded {
        Loaded {
            schematic,
            sheet_names: vec![String::new()],
            library: None,
            text_variables: Vec::new(),
            bus_aliases: Vec::new(),
            subpart_id_separator: None,
            default_line_widths: (None, None),
        }
    }
}

fn load(format: SchematicFormat, input: &Path, dir: &Path, project_name: &str, sch_id: Option<&str>, properties: &BTreeMap<String, String>, log: &mut WxLog) -> Result<Loaded, IoError> {
    match format {
        SchematicFormat::Eagle => {
            let imported = sch_io_eagle::load_schematic_file(input, dir, project_name, log)?;
            Ok(Loaded {
                sheet_names: imported.sheet_names,
                library: Some((imported.library_name, imported.library)),
                ..Loaded::of(imported.schematic)
            })
        }
        SchematicFormat::Cadstar => {
            let imported = cadstar_load::load_schematic_file(input, dir, project_name, log)?;
            Ok(Loaded {
                library: Some((imported.library_name, imported.library)),
                text_variables: imported.text_vars.into_iter().collect(),
                bus_aliases: imported.bus_aliases.into_iter().collect(),
                ..Loaded::of(imported.schematic)
            })
        }
        SchematicFormat::Altium => {
            let imported = if is_altium_project(input) {
                let documents = altium_project_documents(input);
                let mut properties: BTreeMap<String, String> = documents.schematics.iter().enumerate().map(|(index, file)| (format!("sch{index}"), file.clone())).collect();
                properties.insert("project_file".to_string(), input.display().to_string());
                altium_project::load_schematic_project(&properties, dir, project_name, log)?
            } else {
                altium_load::load_schematic_file(input, dir, project_name, log)?
            };
            let sheet_names = if imported.top_level_sheets.is_empty() {
                vec![String::new()]
            } else {
                imported.top_level_sheets.iter().map(|sheet| sheet.name.clone()).collect()
            };
            Ok(Loaded {
                sheet_names,
                default_line_widths: (imported.min_wire_width, imported.min_bus_width),
                text_variables: imported.text_vars.into_iter().collect(),
                ..Loaded::of(imported.schematic)
            })
        }
        SchematicFormat::Easyeda => {
            let imported = easyeda_load::load_schematic_file(input, dir, project_name)?;
            Ok(Loaded::of(imported.schematic))
        }
        SchematicFormat::Easyedapro => {
            let imported = easyedapro_load::load_schematic_file(input, dir, project_name, sch_id, log)?;
            Ok(Loaded {
                sheet_names: vec![imported.root_name],
                library: Some((imported.library_name, imported.library)),
                ..Loaded::of(imported.schematic)
            })
        }
        SchematicFormat::Geda => {
            let imported = geda::load_schematic_file(input, project_name, properties.clone())?;
            for report in &imported.reports {
                log.message(report);
            }
            let mut schematic = imported.schematic;
            super::project_import_geda::relocate_pages(&mut schematic, dir, project_name);
            Ok(Loaded::of(schematic))
        }
        SchematicFormat::Ltspice => {
            let imported = ltspice::load_schematic_file(input, dir, project_name);
            for report in &imported.reports {
                log.message(report);
            }
            Ok(Loaded::of(imported.schematic))
        }
        SchematicFormat::Pads => {
            let imported = pads_load::load_schematic_file(input, dir, project_name, log)?;
            Ok(Loaded {
                subpart_id_separator: imported.subpart_id_separator,
                ..Loaded::of(imported.schematic)
            })
        }
    }
}

pub(super) fn is_altium_project(input: &Path) -> bool {
    input.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("prjpcb"))
}

fn relink_footprint_fields(schematic: &mut Schematic, cache: &str, source_libs: &[String]) -> (usize, usize) {
    let (mut relinked, mut kept_source) = (0, 0);
    for loaded in &mut schematic.screens {
        for item in &mut loaded.screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let field = symbol.field_mut(FieldId::Footprint);
            if field.text.text.is_empty() {
                continue;
            }
            let Ok(mut id) = crate::sch::common::LibId::parse(&field.text.text) else { continue };
            if id.item_name.is_empty() {
                continue;
            }
            if !id.lib_nickname.is_empty() && source_libs.contains(&id.lib_nickname) {
                kept_source += 1;
                continue;
            }
            id.lib_nickname = cache.to_string();
            let text = id.format();
            field.set_text(&text);
            relinked += 1;
        }
    }
    (relinked, kept_source)
}

fn clean_up_hierarchy(schematic: Schematic, dir: &Path) -> Result<Schematic, CommandError> {
    let screens: BTreeSet<usize> = schematic.hierarchy.iter().map(|path| path.screen).collect();
    let mut design = Design::new(dir.to_path_buf(), Some(schematic), None, LibraryManager::for_directory(Some(dir)));
    let mut commit = Commit::new(&mut design, None);
    for screen in screens {
        if let Err(error) = sch_wire::clean_up(&mut commit, DocId::Screen(screen)) {
            commit.revert();
            return Err(error);
        }
    }
    commit.finish();
    Ok(design.schematic.take().expect("the design holds the schematic that it was made with"))
}

const SCH_IU_PER_MIL: f64 = 254.0;


pub(super) struct SchematicResult {
    pub files: Vec<PathBuf>,
    pub library_file: Option<PathBuf>,
    pub relinked: usize,
    pub kept_source: usize,
    pub log: Vec<String>,
}

pub(super) fn import_schematic(
    format: SchematicFormat,
    input: &Path,
    project_file: &Path,
    project_name: &str,
    cache: &str,
    source_libs: &[String],
    sch_id: Option<&str>,
    properties: &BTreeMap<String, String>,
    log: WxLog,
) -> Result<SchematicResult, CommandError> {
    let dir = project_file.parent().unwrap_or(Path::new(""));
    let mut log = log;
    let imported = load(format, input, dir, project_name, sch_id, properties, &mut log)
        .map_err(|error| CommandError::Refused(format!("Error loading schematic '{}'.\n{error}", input.display())))?;
    let mut schematic = imported.schematic;
    let (relinked, kept_source) = if cache.is_empty() { (0, 0) } else { relink_footprint_fields(&mut schematic, cache, source_libs) };
    if relinked > 0 {
        log.message(&format!("Re-linked {relinked} imported footprint assignment(s) to library '{cache}'."));
    }
    let top = schematic.top_levels[0].screen;
    let root = dir.join(format!("{project_name}.kicad_sch"));
    let has_root_name = |file: &Path| file.to_string_lossy().to_lowercase() == root.to_string_lossy().to_lowercase();
    if !schematic.screens.iter().enumerate().any(|(index, loaded)| index != top && has_root_name(&loaded.file)) {
        schematic.screens[top].file = root;
    } else if let (true, Some(stem)) = (has_root_name(&schematic.screens[top].file), input.file_stem()) {
        schematic.screens[top].file = dir.join(format!("{}.kicad_sch", stem.to_string_lossy()));
    }
    let schematic = clean_up_hierarchy(schematic, dir)?;

    let library_file = match &imported.library {
        Some((name, library)) => {
            let file = dir.join(format!("{name}.kicad_sym"));
            write_text(&file, &write_symbol_lib(library))?;
            let (table_file, mut table) = project_table(dir, LibraryTableType::Symbol)?;
            if table.row(name).is_none() {
                table.rows.push(kicad_row(name, &format!("{name}.kicad_sym"), ""));
            }
            write_text(&table_file, &table.write())?;
            Some(file)
        }
        None => None,
    };

    let mut files = Vec::new();
    for (index, loaded) in schematic.screens.iter().enumerate() {
        if loaded.file.as_os_str().is_empty() {
            continue;
        }
        write_text(&loaded.file, &write_screen(&loaded.screen, &schematic.save_context(index)))?;
        files.push(loaded.file.clone());
    }
    let top_levels: Vec<Value> = schematic
        .top_levels
        .iter()
        .zip(&imported.sheet_names)
        .map(|(top, name)| {
            let file = schematic.screens[top.screen].file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            json!({ "filename": file, "name": name, "uuid": top.uuid })
        })
        .collect();
    let mut project = ProjectFile::parse(&fs::read_to_string(project_file).map_err(refused)?).map_err(refused)?;
    project.set("schematic.top_level_sheets", Value::Array(top_levels));
    if !imported.text_variables.is_empty() {
        let mut variables = project.text_variables();
        variables.extend(imported.text_variables);
        project.set_text_variables(&variables);
    }
    let loaded_aliases: Vec<BusAlias> = imported
        .bus_aliases
        .into_iter()
        .map(|(name, members)| BusAlias { name, members })
        .chain(schematic.bus_aliases.iter().cloned())
        .chain(schematic.screens.iter().flat_map(|loaded| loaded.screen.bus_aliases.iter().cloned()))
        .collect();
    if !loaded_aliases.is_empty() {
        let aliases = schematic_bus_aliases(&project.bus_aliases(), loaded_aliases);
        project.set("schematic.bus_aliases", json!(project_bus_aliases(&aliases)));
    }
    if imported.default_line_widths != (None, None) {
        let mut settings = project.net_settings();
        if !settings.classes.iter().any(|class| class.is_default()) {
            settings.classes.insert(0, ProjectNetClass { name: ProjectNetClass::DEFAULT_NAME.to_string(), ..ProjectNetClass::default() });
        }
        let default = settings.classes.iter_mut().find(|class| class.is_default()).expect("the default class was added");
        let to_mils = |width: i32| f64::from(width) / SCH_IU_PER_MIL;
        if let Some(width) = imported.default_line_widths.0 {
            default.wire_width = Some(to_mils(width));
        }
        if let Some(width) = imported.default_line_widths.1 {
            default.bus_width = Some(to_mils(width));
        }
        project.set_net_settings(&settings);
    }
    if let Some(separator) = imported.subpart_id_separator {
        project.set("schematic.subpart_id_separator", json!(u32::from(separator)));
    }
    write(project_file, &project.write())?;
    Ok(SchematicResult { files, library_file, relinked, kept_source, log: log.lines })
}

pub(super) fn import_into_project(format: SchematicFormat, input: &Path, project_file: &Path, sch_id: Option<&str>) -> Result<Value, CommandError> {
    if !input.is_file() {
        return Err(CommandError::Refused(format!("No loader can read the specified file: '{}'.", input.display())));
    }
    if !project_file.is_file() {
        return Err(CommandError::Refused(format!("The project '{}' does not exist.", project_file.display())));
    }
    let project_name = project_file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let result = import_schematic(format, input, project_file, &project_name, "", &[], sch_id, &BTreeMap::new(), WxLog::untimed())?;
    Ok(json!({
        "project": project_file,
        "schematics": result.files,
        "symbol_library": result.library_file,
        "log": result.log,
        "log_text": result.log.join("\n"),
    }))
}
