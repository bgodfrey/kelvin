use crate::core::{Effect, ReadScope};
use serde_json::Value;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::{CommandError, Engine};
use crate::design_block::FileOp;
use crate::parts::{Fetcher, PartError, PartLibrary, online, partreel};

const DEFAULT_ROWS: i64 = 10;

pub const ONLINE_SEARCH: QueryDef = QueryDef {
    name: "part.search_online",
    effects: &[Effect::SearchesParts],
    scope: ReadScope::Any,
    title: "Search online part libraries",
    description: "Searches LCSC and PartReel (partreel.com, a community registry of KiCad parts) together, one row of \
                  each in turn. LCSC gets the query; the PartReel list is downloaded and searched on this machine. \
                  Each row has source, id and import_with, the command that takes the id. errors names a source \
                  that could not be searched.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "A part number or keywords, such as NE555.").required(),
        ArgDef::new("page", ArgKind::Integer, "The result page, starting at 1.").default("1"),
        ArgDef::new("limit", ArgKind::Integer, "How many rows, 2 to 50, half from each source.").default("10"),
    ],
    run: search_online,
};

pub const IMPORT: CommandDef = CommandDef {
    name: "partreel.import",
    effects: &[Effect::StagesFiles, Effect::DownloadsPart],
    title: "Import PartReel part",
    description: "Downloads the KiCad symbol, footprint and, when it has one, STEP model of one PartReel part, checks \
                  that every symbol pin has a pad, and writes them into libs/kelvin-parts of the open project; place \
                  kelvin-parts:<name>. The files are written at once and undo does not remove them. PartReel is a \
                  community registry: read the licence and notes in the output.",
    args: &[
        ArgDef::new("id", ArgKind::Text, "The PartReel part id from part.search_online, such as cern_ne555d.").required(),
        ArgDef::new("replace", ArgKind::Bool, "Draw the part again over the one in the library.").default("false"),
    ],
    kicad_actions: &[],
    run: import,
};

fn refused(error: PartError) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn json<T: serde::Serialize>(value: &T) -> Result<Value, CommandError> {
    serde_json::to_value(value).map_err(|error| CommandError::Refused(error.to_string()))
}

fn search_online(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let page = u64::try_from(args.opt_int("page").unwrap_or(1)).unwrap_or(1).max(1);
    let limit = u64::try_from(args.opt_int("limit").unwrap_or(DEFAULT_ROWS)).unwrap_or(2);
    json(&online::search_online(&Fetcher::for_user(), args.text("query"), page, limit).map_err(refused)?)
}

fn import(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.stages_parts() {
        return Err(CommandError::Refused("one import per transaction; send the next part in its own call".to_string()));
    }
    let library = PartLibrary::open(&commit.design().dir).map_err(refused)?;
    let planned = partreel::plan_import(&library, &Fetcher::for_user(), args.text("id"), args.bool("replace")).map_err(refused)?;
    commit.output(json(&planned.report)?);
    commit.stage_files(vec![FileOp::Parts(planned.writes)]);
    Ok(())
}
