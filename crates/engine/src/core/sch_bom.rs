// Port of KiCad 10.0.8 eeschema/dialogs/dialog_bom.cpp (pluginInit, OnRunGenerator) and SCH_EDIT_FRAME::ReadyToNetlist of eeschema/netlist_exporters/netlist_generator.cpp: the generator of a bill of materials and the intermediate netlist that it reads.

use crate::core::FileArg;
use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::sch::annotate::{SymbolFilter, check_annotation, sheet_symbols};
use crate::sch::erc::annotation::has_duplicate_sheet_names;
use crate::sch::bom_plugins::{BomGenerator, stock_plugins_path, user_plugins_path};
use crate::sch::netlist::{python_bom, with_loaded};

use super::args::{ArgDef, ArgKind, Args};
use super::queries::QueryDef;
use super::sch_cvpcb::loaded_schematic;
use super::{CommandError, DocId, Engine};

pub(super) const BOM_GENERATOR: QueryDef = QueryDef {
    name: "sch.bom_generator",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Bill of materials generator",
    description: "What the Bill of Materials dialog shows for a generator script: its nickname, the command line that runs it \
                  (%I is the intermediate netlist, %O the output file without extension), the header of the script, the \
                  file that was found, and the folders searched when the path is not absolute. A name or a command that \
                  the arguments give replace the derived ones.",
    args: &[
        ArgDef::new("path", ArgKind::Text, "The script (.py, .pyw, .xsl or any program); a relative name is searched in the user and stock plugin folders.").file(FileArg::Path).required(),
        ArgDef::new("name", ArgKind::Text, "Nickname of the generator. Omitted or empty: derived from the script."),
        ArgDef::new("command", ArgKind::Text, "Command line that runs the script, with %I and %O placeholders. Omitted or empty: derived from the script."),
    ],
    run: bom_generator,
};

pub(super) const BOM_NETLIST: QueryDef = QueryDef {
    name: "sch.bom_netlist",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Intermediate netlist for a bill of materials",
    description: "The XML netlist that a bill of materials generator reads, made from the schematic as it is open, with the \
                  paths that the command line uses, and whether two sheets of one schematic share a name (KiCad then asks whether to continue). It refuses when a symbol is not annotated.",
    args: &[],
    run: bom_netlist,
};

fn bom_generator(_: &Engine, args: &Args) -> Result<Value, CommandError> {
    let mut generator = BomGenerator::new(args.text("path"));
    if let Some(name) = args.opt_text("name").filter(|name| !name.is_empty()) {
        generator.name = name.to_owned();
    }
    if let Some(command) = args.opt_text("command").filter(|command| !command.is_empty()) {
        generator.command = command.to_owned();
    }
    let searched: Vec<String> = [user_plugins_path(), stock_plugins_path()].into_iter().flatten().map(|folder| folder.to_string_lossy().into_owned()).collect();
    Ok(json!({
        "ok": generator.is_ok,
        "name": generator.name,
        "command": generator.command,
        "info": generator.info,
        "file": generator.file.to_string_lossy(),
        "searched": searched,
    }))
}

fn bom_netlist(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let schematic = design.loaded_schematic()?;
    let mut references = Vec::new();
    for path in &schematic.hierarchy {
        sheet_symbols(&mut references, schematic, path, SymbolFilter::NonPower, false);
    }
    if !references.is_empty() && !check_annotation(&mut references, &design.annotation).is_empty() {
        return Err(CommandError::Refused("Generating BOM requires a fully annotated schematic.".to_owned()));
    }
    let loaded = loaded_schematic(design, engine.project.as_ref())?;
    let (xml, duplicate_sheet_names) = with_loaded(&loaded, |netlist| {
        let duplicates = has_duplicate_sheet_names(netlist);
        python_bom(netlist).map(|xml| (xml, duplicates))
    })?;
    let root = design.file(DocId::Screen(0));
    Ok(json!({
        "xml": xml,
        "duplicate_sheet_names": duplicate_sheet_names,
        "base": root.with_extension("").to_string_lossy(),
        "project_dir": design.dir.to_string_lossy(),
    }))
}
