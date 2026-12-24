// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_update_pcb.cpp (PerformUpdate), pcbnew/netlist_reader/netlist.cpp
// (FetchNetlistFromSchematic, the spread of new footprints in OnNetlistChanged) and eeschema/sch_edit_frame.cpp
// (ReadyToNetlist and the MAIL_SCH_GET_NETLIST request).

mod audit;
pub(in crate::core) use audit::DESIGN_AUDIT;
mod board_netlist_updater;
mod check;
pub(super) use check::pending_updates;
use crate::core::FileArg;
use crate::core::ReadScope;
pub use check::UpdateCheck;
pub(super) mod exchange;
mod exchange_footprints;
mod similarity;
mod updater_nets;
mod updater_parameters;
mod updater_variants;

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::netlist_reader::Netlist;
use crate::pcb::netlist_reader::kicad_netlist_reader::parse_netlist;
use crate::project::Project;
use crate::sch::annotate;
use crate::sch::eeschema_helpers::{LoadedSchematic, same_file};
use crate::sch::hierarchy::{Schematic, compare_page_num, project_top_level_sheets};
use crate::sch::items::LineLayer;
use crate::sch::label::LabelKind;
use crate::sch::netlist::xml::{GNL_ALL, GNL_OPT_KICAD, XmlExporter};
use crate::sch::netlist::xnode::Syntax;
use crate::sch::netlist::{new_design, refuse_unread_netlist, with_loaded};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_item::{BoardItem, move_item};
use super::pcb_pack::spread_footprints;
use super::pcb_text::text_defaults;
use super::sch_annotate::all_references;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) use exchange_footprints::EXCHANGE_FOOTPRINTS;
pub use board_netlist_updater::{ReportRow, Severity, UpdateOptions};
use board_netlist_updater::Updater;

pub(super) const UPDATE_FROM_SCHEMATIC: CommandDef = CommandDef {
    name: "board.update_from_schematic",
    effects: &[],
    title: "Update PCB from schematic",
    description: "Updates the board from the open schematic, as KiCad's Update PCB from Schematic dialog does: footprints \
                  are added, replaced, renamed and reconnected, fields and attributes follow the symbols, unused nets \
                  go, and new footprints are spread out below the board, grouped by sheet. The schematic must be fully \
                  annotated. The output holds the dialog's report: each row has its severity (info, action, warning, \
                  error), a kind, KiCad's message, and the footprint's reference and uuid with the old and new value \
                  where the row has them. With dry_run the design does not change and the rows are KiCad's dry-run \
                  rows.",
    args: &[
        ArgDef::new("relink_footprints", ArgKind::Bool, "Match footprints to symbols by reference instead of by symbol identifier.")
            .default("false"),
        ArgDef::new("replace_footprints", ArgKind::Bool, "Replace a footprint whose library footprint differs from the symbol's.")
            .default("true"),
        ArgDef::new("delete_extra_footprints", ArgKind::Bool, "Delete footprints that no symbol has.").default("false"),
        ArgDef::new("override_locks", ArgKind::Bool, "Replace and delete locked footprints too.").default("false"),
        ArgDef::new("update_fields", ArgKind::Bool, "Update footprint fields and fabrication attributes from the symbols.")
            .default("true"),
        ArgDef::new("remove_extra_fields", ArgKind::Bool, "Remove footprint fields that the symbol does not have.").default("false"),
        ArgDef::new("transfer_groups", ArgKind::Bool, "Give footprints the groups of their symbols.").default("false"),
        ArgDef::new("apply_design_block_layouts", ArgKind::Bool, "Apply the layouts of design blocks; not ported, so true is refused.")
            .default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report what the update would do and change nothing.").default("false"),
    ],
    kicad_actions: &["common.Control.updatePcbFromSchematic"],
    run: update_from_schematic,
};

fn top_names(design: &Design, project: Option<&Project>, schematic: &Schematic) -> Vec<String> {
    let dir = &design.dir;
    let root = &schematic.screens[schematic.top_levels[0].screen].file;
    let sheets = project
        .filter(|project| project.file.get("meta.version").is_some_and(Value::is_number))
        .and_then(|project| std::fs::read_to_string(&project.path).ok().map(|text| project_top_level_sheets(&text, dir, &project.name)))
        .unwrap_or_default();
    let named = sheets.iter().find(|info| same_file(&dir.join(&info.file_name), root));
    if sheets.len() > 1 && named.is_some() {
        return sheets.iter().filter(|info| dir.join(&info.file_name).exists()).map(|info| info.name.clone()).collect();
    }
    vec![named.map(|info| info.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Root".to_string())]
}

pub(super) fn schematic_netlist(design: &Design, project: Option<&Project>) -> Result<Netlist, CommandError> {
    let Some(schematic) = design.schematic.as_ref() else {
        return Err(CommandError::Refused("the project has no schematic".to_string()));
    };
    let mut references = all_references(schematic);
    if !annotate::check_annotation(&mut references, &design.annotation).is_empty() {
        return Err(CommandError::Refused("Updating PCB requires a fully annotated schematic.".to_string()));
    }
    netlist_of_schematic(design, project)
}

pub fn annotation_errors(design: &Design) -> Vec<String> {
    let mut references = design.schematic.as_ref().map(all_references).unwrap_or_default();
    references.retain(|reference| !reference.reference.starts_with('#'));
    if references.is_empty() {
        return Vec::new();
    }
    annotate::check_annotation(&mut references, &design.annotation).into_iter().map(|error| error.message).collect()
}

pub(super) const KICAD_NETLIST: QueryDef = QueryDef {
    name: "schematic.kicad_netlist",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Netlist of the open schematic",
    description: "Returns the KiCad netlist of the open schematic as text, as the MAIL_SCH_GET_NETLIST mail of KiCad's schematic                   editor does (NETLIST_EXPORTER_KICAD with GNL_ALL and GNL_OPT_KICAD). With check_annotation the schematic must                   be fully annotated, as the mail demands when its payload is not empty.",
    args: &[ArgDef::new("check_annotation", ArgKind::Bool, "Refuse a schematic that is not fully annotated.").default("false")],
    run: kicad_netlist,
};

fn kicad_netlist(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    if args.bool("check_annotation") {
        schematic_netlist(design, engine.project.as_ref())?;
    }
    Ok(json!({ "text": netlist_text(design, engine.project.as_ref())? }))
}

pub fn loaded_schematic(design: &Design, project: Option<&Project>) -> Result<LoadedSchematic, CommandError> {
    let Some(schematic) = design.schematic.clone() else {
        return Err(CommandError::Refused("the project has no schematic".to_string()));
    };
    let top_names = top_names(design, project, &schematic);
    let mut hierarchy: Vec<usize> = (0..schematic.hierarchy.len()).collect();
    hierarchy.sort_by(|&a, &b| compare_page_num(&schematic.hierarchy[a].page_number, &schematic.hierarchy[b].page_number));
    let project_file = project.map(|project| project.file.clone());
    Ok(LoadedSchematic { schematic, top_names, hierarchy, project: project_file, project_dir: design.dir.clone(), parsed_symbols: None })
}

fn netlist_text(design: &Design, project: Option<&Project>) -> Result<String, CommandError> {
    let loaded = loaded_schematic(design, project)?;
    refuse_unread_netlist(&loaded).map_err(CommandError::Refused)?;
    with_loaded(&loaded, |netlist| Ok(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr).to_sexpr())).map_err(CommandError::Refused)
}

pub(super) const ITEM_NAME: QueryDef = QueryDef {
    name: "schematic.item_name",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Name of a schematic item",
    description: "Returns the name that the MAIL_SCH_GET_ITEM mail of KiCad's schematic editor answers for the item with the                   given identifier: the reference of a symbol (with the unit letter of a multi-unit symbol), the shown                   name of a sheet, and the friendly name of any other item. The output holds the name, or null when no                   sheet of the hierarchy has the item.",
    args: &[ArgDef::new("id", ArgKind::Id, "The identifier of the item.").required()],
    run: item_name,
};

fn friendly_name(item: &SchItem) -> &'static str {
    match item {
        SchItem::Symbol(_) | SchItem::Sheet(_) => "",
        SchItem::Bitmap(_) => "Bitmap",
        SchItem::Junction(_) => "Junction",
        SchItem::NoConnect(_) => "No-Connect Flag",
        SchItem::BusEntry(_) => "Wire Entry",
        SchItem::Line(line) => match line.layer {
            LineLayer::Wire => "Wire",
            LineLayer::Bus => "Bus",
            LineLayer::Notes => "Graphic Line",
        },
        SchItem::Shape(_) => "Graphic",
        SchItem::RuleArea(_) => "Rule Area",
        SchItem::Text(_) => "Text",
        SchItem::Label(label) => match label.kind {
            LabelKind::Local => "Label",
            LabelKind::Global => "Global Label",
            LabelKind::Hierarchical => "Hierarchical Label",
            LabelKind::Directive => "Directive Label",
        },
        SchItem::TextBox(_) => "Text Box",
        SchItem::Table(_) => "Table",
        SchItem::Group(_) => "Group",
    }
}

fn item_name(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.id("id");
    let loaded = loaded_schematic(engine.design(), engine.project.as_ref())?;
    let design = new_design(&loaded);
    for (sheet, path) in loaded.schematic.hierarchy.iter().enumerate() {
        let screen = &loaded.schematic.screens[path.screen].screen;
        for item in &screen.items {
            let name = match item {
                SchItem::Symbol(symbol) if symbol.uuid == id => Some(design.symbol_ref(path.screen, symbol, sheet, true)),
                SchItem::Symbol(symbol) if symbol.pins.iter().any(|pin| pin.uuid == id) => Some("Pin".to_string()),
                SchItem::Sheet(item) if item.uuid == id => Some(design.field_shown_text(item.name(), sheet)),
                SchItem::Sheet(item) if item.pins.iter().any(|pin| pin.uuid == id) => Some("Sheet Pin".to_string()),
                item if item.uuid() == id => Some(friendly_name(item).to_string()),
                _ => None,
            };
            if let Some(name) = name {
                return Ok(json!({ "name": name }));
            }
        }
    }
    Ok(json!({ "name": null }))
}

pub(super) fn netlist_of_schematic(design: &Design, project: Option<&Project>) -> Result<Netlist, CommandError> {
    let text = netlist_text(design, project)?;
    let mut netlist = parse_netlist(&text).map_err(|error| CommandError::Refused(error.to_string()))?;
    netlist.sort_by_reference();
    Ok(netlist)
}

pub(super) fn push_new_links(commit: &mut Commit) -> Result<(), CommandError> {
    let netlist = netlist_of_schematic(commit.design(), commit.project())?;
    let options = UpdateOptions { lookup_by_timestamp: false, delete_unused_footprints: false, replace_footprints: false, transfer_groups: false, ..UpdateOptions::default() };
    let project = commit.project();
    let text_style = |layer| text_defaults(project, layer);
    let mut updater = Updater::new(commit.design(), options, false, &text_style);
    let added = updater.update_netlist(&netlist);
    updater.finish();
    let mut board = std::mem::take(&mut updater.board);
    spread_new_footprints(&mut board, &added)?;
    stage_board(commit, board)
}

fn options(args: &Args, lookup_by_timestamp: bool) -> UpdateOptions {
    UpdateOptions {
        lookup_by_timestamp,
        delete_unused_footprints: args.bool("delete_extra_footprints"),
        replace_footprints: args.bool("replace_footprints"),
        transfer_groups: args.bool("transfer_groups"),
        override_locks: args.bool("override_locks"),
        ..UpdateOptions::default()
    }
}

fn spread_new_footprints(board: &mut Board, added: &[usize]) -> Result<(), CommandError> {
    let mut items = Vec::new();
    for &index in added {
        let footprint = &board.footprints[index];
        let bbox = footprint_bbox(board, footprint, false)
            .ok_or_else(|| CommandError::Refused(format!("the box of footprint {} is not ported", footprint.reference())))?;
        let sheet = footprint.path.rfind('/').map_or("", |at| &footprint.path[..at]).to_string();
        items.push((sheet, footprint.reference().to_string(), bbox));
    }
    let offsets = spread_footprints(&items, V2::default());
    for (&index, offset) in added.iter().zip(offsets) {
        let mut item = BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(&board.footprints[index]));
        move_item(&mut item, offset);
        let BoardItem::Footprint(footprint) = item else { unreachable!("the item is a footprint") };
        board.footprints[index] = footprint.into();
    }
    Ok(())
}

fn stage_board(commit: &mut Commit, updated: Board) -> Result<(), CommandError> {
    let board = commit.design().pcb().clone();
    commit.set_nets(updated.nets.clone());
    let positions = |ids: &mut dyn Iterator<Item = Kiid>| -> HashMap<Kiid, usize> { ids.enumerate().map(|(index, id)| (id, index)).collect() };
    let new_footprints = positions(&mut updated.footprints.iter().map(|footprint| footprint.uuid));
    for footprint in &board.footprints {
        if !new_footprints.contains_key(&footprint.uuid) {
            commit.remove(DocId::Board, footprint.uuid)?;
        }
    }
    let old_footprints = positions(&mut board.footprints.iter().map(|footprint| footprint.uuid));
    for footprint in &updated.footprints {
        match old_footprints.get(&footprint.uuid) {
            Some(&index) if board.footprints[index] == *footprint => {}
            Some(_) => {
                let new = crate::pcb::footprint::Footprint::clone(footprint);
                commit.modify(DocId::Board, footprint.uuid, |item| *item = Item::Board(BoardItem::Footprint(new)))?;
            }
            None => commit.add(DocId::Board, Item::Board(BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(footprint))))?,
        }
    }
    let new_groups = positions(&mut updated.groups.iter().map(|group| group.uuid));
    for group in &board.groups {
        if !new_groups.contains_key(&group.uuid) && commit.design().locate(DocId::Board, group.uuid).is_some() {
            commit.remove(DocId::Board, group.uuid)?;
        }
    }
    let old_groups = positions(&mut board.groups.iter().map(|group| group.uuid));
    for group in &updated.groups {
        match old_groups.get(&group.uuid) {
            Some(&index) if board.groups[index] == *group => {}
            Some(_) => {
                let new = group.clone();
                commit.modify(DocId::Board, group.uuid, |item| *item = Item::Board(BoardItem::Group(new)))?;
            }
            None => commit.add(DocId::Board, Item::Board(BoardItem::Group(group.clone())))?,
        }
    }
    for (old, new) in board.tracks.iter().zip(&updated.tracks) {
        if old != new {
            let new = new.clone();
            commit.modify(DocId::Board, old.uuid(), |item| *item = Item::Board(BoardItem::Track(new)))?;
        }
    }
    for (old, new) in board.zones.iter().zip(&updated.zones) {
        if old != new {
            let new = crate::pcb::zone::Zone::clone(new);
            commit.modify(DocId::Board, old.uuid, |item| *item = Item::Board(BoardItem::Zone(new)))?;
        }
    }
    for (old, new) in board.drawings.iter().zip(&updated.drawings) {
        if old != new {
            let new = new.clone();
            commit.modify(DocId::Board, old.uuid(), |item| *item = Item::Board(BoardItem::Drawing(new)))?;
        }
    }
    commit.set_board_variants(updated.variants, updated.current_variant);
    Ok(())
}

fn update_from_schematic(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if args.bool("apply_design_block_layouts") {
        return Err(CommandError::argument("apply_design_block_layouts", "applying design block layouts is not ported".to_string()));
    }
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("the project has no board".to_string()));
    }
    let netlist = schematic_netlist(commit.design(), commit.project())?;
    update_board(commit, args, update_options(args), &netlist, Vec::new())
}

fn update_options(args: &Args) -> UpdateOptions {
    let mut options = options(args, args.opt_bool("relink_footprints") != Some(true));
    options.update_fields = args.opt_bool("update_fields").unwrap_or(true);
    options.remove_extra_fields = args.opt_bool("remove_extra_fields") == Some(true);
    options
}

pub(super) const IMPORT_NETLIST: CommandDef = CommandDef {
    name: "board.import_netlist",
    effects: &[],
    title: "Import netlist",
    description: "Updates the board from a netlist file, as KiCad's Import Netlist dialog does: the file is read in the                   KiCad or the legacy format and the board follows it as with board.update_from_schematic, with the                   fields of the footprints updated and the extra fields kept. The output holds the report as that                   command's output does, led by the lines that name the file and the way footprints match symbols. With                   dry_run the design does not change.",
    args: &[
        ArgDef::new("netlist", ArgKind::Text, "The path of the netlist file.").file(FileArg::Reads).required(),
        ArgDef::new("match", ArgKind::Text, "How footprints match symbols: by the unique ids of the symbols or by reference designators.")
            .values(&["timestamp", "reference"])
            .default("\"timestamp\""),
        ArgDef::new("replace_footprints", ArgKind::Bool, "Replace a footprint whose library footprint differs from the netlist's.").default("true"),
        ArgDef::new("delete_extra_footprints", ArgKind::Bool, "Delete footprints that the netlist does not have.").default("false"),
        ArgDef::new("transfer_groups", ArgKind::Bool, "Give footprints the groups of their symbols.").default("false"),
        ArgDef::new("override_locks", ArgKind::Bool, "Replace and delete locked footprints too.").default("false"),
        ArgDef::new("dry_run", ArgKind::Bool, "Report what the import would do and change nothing.").default("false"),
    ],
    kicad_actions: &["pcbnew.EditorControl.importNetlist"],
    run: import_netlist,
};

fn import_netlist(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if commit.design().board.is_none() {
        return Err(CommandError::Refused("the project has no board".to_string()));
    }
    let file = std::path::Path::new(args.text("netlist"));
    if !file.is_file() {
        return Err(CommandError::argument("netlist", "The netlist file does not exist.".to_string()));
    }
    let netlist = crate::pcb::netlist_reader::netlist_reader::read_netlist_file(file).map_err(|error| CommandError::Refused(error.to_string()))?;
    let by_timestamp = args.text("match") != "reference";
    let how = if !by_timestamp { "Using reference designators to match symbols and footprints." } else { "Using tstamps (unique IDs) to match symbols and footprints." };
    let head = vec![
        json!({ "severity": "info", "kind": "head", "message": format!("Reading netlist file '{}'.", file.display()) }),
        json!({ "severity": "info", "kind": "head", "message": how }),
    ];
    update_board(commit, args, options(args, by_timestamp), &netlist, head)
}

fn update_board(commit: &mut Commit, args: &Args, options: UpdateOptions, netlist: &Netlist, head: Vec<Value>) -> Result<(), CommandError> {
    let project = commit.project();
    let dry_run = args.bool("dry_run");
    let text_style = |layer| text_defaults(project, layer);
    let mut updater = Updater::new(commit.design(), options, dry_run, &text_style);
    let added = updater.update_netlist(netlist);
    updater.finish();
    let rows = std::mem::take(&mut updater.rows);
    let mut board = std::mem::take(&mut updater.board);
    if !dry_run {
        spread_new_footprints(&mut board, &added)?;
        stage_board(commit, board)?;
    }
    let mut report = head;
    report.extend(rows.iter().map(|row| json!(row)));
    commit.output(json!({ "report": report }));
    Ok(())
}
