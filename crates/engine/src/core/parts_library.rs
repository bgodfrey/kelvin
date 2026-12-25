use crate::core::{Effect, ReadScope};
use serde_json::Value;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::read_library;
use super::queries::QueryDef;
use super::{CommandError, DocId, Engine};
use crate::design_block::FileOp;
use crate::parts::{Fetcher, ImportOptions, LIBRARY_NICKNAME, OwnParts, PartError, PartLibrary, PartNumber, PlannedNamed, plan_import, prepare_import, search};

const DEFAULT_ROWS: i64 = 10;

pub const PART_SEARCH: QueryDef = QueryDef {
    name: "part.search",
    effects: &[Effect::SearchesParts],
    scope: ReadScope::Any,
    title: "Search LCSC parts",
    description: "Finds LCSC parts by part number or keywords, exact part numbers first. Each row has number, mpn, \
                  manufacturer, package, stock, basic and the unit price in USD. exact is true when the first row \
                  is the part asked for; import it with the command part.import.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "A part number such as AMS1117-3.3 or C6186, or keywords.").required(),
        ArgDef::new("limit", ArgKind::Integer, "How many rows, 1 to 50.").default("10"),
    ],
    run: part_search,
};

pub const PART_IMPORT: CommandDef = CommandDef {
    name: "part.import",
    effects: &[Effect::StagesFiles, Effect::DownloadsPart],
    title: "Import LCSC part",
    description: "Writes the symbol, footprint and 3D model of one LCSC part into libs/kelvin-parts of the open \
                  project and registers the library there; then place kelvin-parts:<name>. The files are written \
                  at once and undo does not remove them. Read notes in the output: it lists what the source did \
                  not state.",
    args: &[
        ArgDef::new("number", ArgKind::Text, "The LCSC number, such as C6186, or its product page URL.").required(),
        ArgDef::new("replace", ArgKind::Bool, "Draw the part again over the one in the library.").default("false"),
    ],
    kicad_actions: &[],
    run: part_import,
};

fn refused(error: PartError) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn json<T: serde::Serialize>(value: &T) -> Result<Value, CommandError> {
    serde_json::to_value(value).map_err(|error| CommandError::Refused(error.to_string()))
}

fn part_search(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let limit = usize::try_from(args.opt_int("limit").unwrap_or(DEFAULT_ROWS)).unwrap_or(1);
    json(&search(&Fetcher::for_user(), args.text("query"), limit).map_err(refused)?)
}

fn part_import(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.stages_parts() {
        return Err(CommandError::Refused("one part.import per transaction; send the next number in its own call".to_string()));
    }
    let library = PartLibrary::open(&commit.design().dir).map_err(refused)?;
    let number = PartNumber::parse(args.text("number")).map_err(refused)?;
    library.check_tables().map_err(refused)?;
    let prepared = prepare_import(&Fetcher::for_user(), &number).map_err(refused)?;
    let planned = plan_import(&library, prepared, ImportOptions { replace: args.bool("replace") }).map_err(refused)?;
    commit.output(json(&planned.report)?);
    commit.stage_files(vec![FileOp::Parts(planned.writes)]);
    Ok(())
}

impl Engine {
    pub fn parts_library_has_unsaved_edits(&self) -> bool {
        self.design.libraries.iter().enumerate().any(|(index, doc)| doc.nickname == LIBRARY_NICKNAME && self.modified.contains(&DocId::SymbolLib(index)))
    }

    pub fn reread_parts_library(&mut self) {
        self.reread_library(LIBRARY_NICKNAME);
    }

    pub fn library_has_unsaved_edits(&self, nickname: &str) -> bool {
        let symbols = self.design.libraries.iter().enumerate().any(|(index, doc)| doc.nickname == nickname && self.modified.contains(&DocId::SymbolLib(index)));
        symbols || self.design.library_footprints.iter().enumerate().any(|(index, doc)| doc.target.in_library && doc.target.nickname == nickname && self.modified.contains(&DocId::Footprint(index)))
    }

    pub fn stage_planned_library(&mut self, planned: &PlannedNamed) -> Result<(), PartError> {
        planned.stage_in(&mut self.design.library_manager)
    }

    pub fn own_parts(&self) -> &OwnParts {
        &self.own_parts
    }

    pub fn note_own_part(&mut self, planned: &PlannedNamed) {
        self.own_parts.extend(planned.own_part());
    }

    pub fn unstage_libraries(&mut self) {
        self.design.library_manager.unstage_all();
    }

    pub fn reread_library(&mut self, nickname: &str) {
        self.design.library_manager.reload_tables();
        self.design.library_manager.forget(nickname);
        for doc in self.design.libraries.iter_mut().filter(|doc| doc.nickname == nickname) {
            if let Ok(lib) = read_library(&doc.file) {
                doc.lib = lib;
            }
        }
    }
}
