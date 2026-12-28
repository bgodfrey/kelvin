use crate::core::{Effect, ReadScope};
use serde_json::Value;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::{CommandError, Engine};
use crate::design_block::FileOp;
use crate::parts::lceda;
use crate::parts::{Fetcher, PartError, PartLibrary};

const DEFAULT_ROWS: i64 = 10;

pub const DEVICE_SEARCH: QueryDef = QueryDef {
    name: "lceda.device_search",
    effects: &[Effect::SearchesParts],
    scope: ReadScope::Any,
    title: "Search LCEDA devices",
    description: "Searches the LCEDA / EasyEDA Pro official library at pro.lceda.cn over its HTTP API by part number, \
                  manufacturer part or keywords. Each row has uuid, title, number, mpn, manufacturer, package, \
                  description, datasheet, symbol_uuid and footprint_uuid. Import one with the command \
                  lceda.device_import.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "A part number such as C2891839, a manufacturer part such as AMS1117-3.3, or keywords.").required(),
        ArgDef::new("page", ArgKind::Integer, "The result page, starting at 1.").default("1"),
        ArgDef::new("limit", ArgKind::Integer, "How many rows, 1 to 50.").default("10"),
    ],
    run: device_search,
};

pub const FOOTPRINT_SEARCH: QueryDef = QueryDef {
    name: "lceda.footprint_search",
    effects: &[Effect::SearchesParts],
    scope: ReadScope::Any,
    title: "Search LCEDA footprints",
    description: "Searches the LCEDA / EasyEDA Pro official footprint library at pro.lceda.cn over its HTTP API. Each row \
                  has uuid, title and description. Import one with the command lceda.footprint_import.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "A footprint name such as SOT-223-3, or keywords.").required(),
        ArgDef::new("page", ArgKind::Integer, "The result page, starting at 1.").default("1"),
        ArgDef::new("limit", ArgKind::Integer, "How many rows, 1 to 50.").default("10"),
    ],
    run: footprint_search,
};

pub const BLOCK_SEARCH: QueryDef = QueryDef {
    name: "lceda.block_search",
    effects: &[Effect::SearchesParts],
    scope: ReadScope::Any,
    title: "Search LCEDA reuse blocks",
    description: "Searches the LCEDA / EasyEDA Pro official reuse block (CBB) library at pro.lceda.cn over its HTTP \
                  API. Each row has uuid, name, description, library_uuid and tags. The block comes from the shared \
                  official library, not from the user's account.",
    args: &[
        ArgDef::new("query", ArgKind::Text, "Keywords of the reuse block name or description; left out, lists first entries.").default("\"\""),
        ArgDef::new("page", ArgKind::Integer, "The result page, starting at 1.").default("1"),
        ArgDef::new("limit", ArgKind::Integer, "How many rows, 1 to 50.").default("10"),
    ],
    run: block_search,
};

pub const DEVICE_IMPORT: CommandDef = CommandDef {
    name: "lceda.device_import",
    effects: &[Effect::StagesFiles, Effect::DownloadsPart],
    title: "Import LCEDA device",
    description: "Downloads one LCEDA / EasyEDA Pro device over the HTTP API of pro.lceda.cn and writes its symbol and \
                  footprint into libs/kelvin-parts of the open project, then registers the library there; place \
                  kelvin-parts:<name>. The files are written at once and undo does not remove them. Read notes in \
                  the output: it lists what the source did not state.",
    args: &[
        ArgDef::new("id", ArgKind::Text, "The LCEDA device uuid, LCSC number (C...), manufacturer part or title.").required(),
        ArgDef::new("replace", ArgKind::Bool, "Draw the part again over the one in the library.").default("false"),
    ],
    kicad_actions: &[],
    run: device_import,
};

pub const FOOTPRINT_IMPORT: CommandDef = CommandDef {
    name: "lceda.footprint_import",
    effects: &[Effect::StagesFiles, Effect::DownloadsPart],
    title: "Import LCEDA footprint",
    description: "Downloads one LCEDA / EasyEDA Pro footprint over the HTTP API of pro.lceda.cn and writes it into \
                  libs/kelvin-parts.pretty of the open project, then registers the library there; place \
                  kelvin-parts:<name>. The files are written at once and undo does not remove them.",
    args: &[
        ArgDef::new("id", ArgKind::Text, "The LCEDA footprint uuid or title.").required(),
        ArgDef::new("replace", ArgKind::Bool, "Draw the footprint again over the one in the library.").default("false"),
    ],
    kicad_actions: &[],
    run: footprint_import,
};

fn refused(error: PartError) -> CommandError {
    CommandError::Refused(error.to_string())
}

fn json<T: serde::Serialize>(value: &T) -> Result<Value, CommandError> {
    serde_json::to_value(value).map_err(|error| CommandError::Refused(error.to_string()))
}

fn page_args(args: &Args) -> (u64, u64) {
    let page = u64::try_from(args.opt_int("page").unwrap_or(1)).unwrap_or(1).max(1);
    let limit = u64::try_from(args.opt_int("limit").unwrap_or(DEFAULT_ROWS)).unwrap_or(1).clamp(1, 50);
    (page, limit)
}

fn device_search(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let (page, limit) = page_args(args);
    json(&lceda::search_devices(&Fetcher::for_user(), args.text("query"), page, limit).map_err(refused)?)
}

fn footprint_search(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let (page, limit) = page_args(args);
    json(&lceda::search_footprints(&Fetcher::for_user(), args.text("query"), page, limit).map_err(refused)?)
}

fn block_search(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let (page, limit) = page_args(args);
    json(&lceda::search_blocks(&Fetcher::for_user(), args.opt_text("query").unwrap_or(""), page, limit).map_err(refused)?)
}

fn device_import(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.stages_parts() {
        return Err(CommandError::Refused("one import per transaction; send the next part in its own call".to_string()));
    }
    let library = PartLibrary::open(&commit.design().dir).map_err(refused)?;
    let imported = lceda::plan_device_import(&library, &Fetcher::for_user(), args.text("id"), args.bool("replace")).map_err(refused)?;
    commit.output(json(&imported.report)?);
    commit.stage_files(vec![FileOp::Parts(imported.writes)]);
    Ok(())
}

fn footprint_import(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.stages_parts() {
        return Err(CommandError::Refused("one import per transaction; send the next footprint in its own call".to_string()));
    }
    let library = PartLibrary::open(&commit.design().dir).map_err(refused)?;
    let imported = lceda::plan_footprint_import(&library, &Fetcher::for_user(), args.text("id"), args.bool("replace")).map_err(refused)?;
    commit.output(json(&imported.report)?);
    commit.stage_files(vec![FileOp::Parts(imported.writes)]);
    Ok(())
}
