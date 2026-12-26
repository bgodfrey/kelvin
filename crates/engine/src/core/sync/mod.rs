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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::netlist_reader::Netlist;
use crate::pcb::netlist_reader::kicad_netlist_reader::parse_netlist;
use crate::project::Project;
use crate::sch::annotate;
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic_texts, same_file};
use crate::sch::write_schematic;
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
        ArgDef::new("references", ArgKind::Texts, "Update only the footprints of these symbols, e.g. [\"R1\",\"C4\"]; every other footprint, net and group stays. Omitted: the whole board."),
    ],
    kicad_actions: &["common.Control.updatePcbFromSchematic"],
    run: update_from_schematic,
};

pub(super) fn top_names(design: &Design, project: Option<&Project>, schematic: &Schematic) -> Vec<String> {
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
    loaded_netlist_text(&loaded_schematic(design, project)?)
}

fn loaded_netlist_text(loaded: &LoadedSchematic) -> Result<String, CommandError> {
    refuse_unread_netlist(loaded).map_err(CommandError::from)?;
    with_loaded(loaded, |netlist| Ok(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr).to_sexpr())).map_err(CommandError::from)
}

pub fn schematic_for_netlist(engine: &crate::core::Engine) -> Result<LoadedSchematic, CommandError> {
    loaded_schematic(engine.design(), engine.project.as_ref())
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
    netlist_of_loaded(&loaded_schematic(design, project)?)
}

pub fn netlist_of_loaded(loaded: &LoadedSchematic) -> Result<Netlist, CommandError> {
    let text = loaded_netlist_text(loaded)?;
    let mut netlist = parse_netlist(&text).map_err(crate::core::refused)?;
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

fn netlist_as_reread(design: &Design) -> Result<Netlist, CommandError> {
    let schematic = design.loaded_schematic()?;
    let root = std::path::absolute(design.file(DocId::Screen(0))).map_err(|error| CommandError::Refused(error.to_string()))?;
    let text = write_schematic(&schematic.screens[schematic.top_levels[0].screen].screen);
    let loaded = load_schematic_texts(&root, None, BTreeMap::from([(root.clone(), text.into_bytes())])).map_err(|error| CommandError::Refused(error.to_string()))?;
    let text = with_loaded(&loaded, |netlist| Ok(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr).to_sexpr()))?;
    parse_netlist(&text).map_err(crate::core::refused)
}

pub(super) fn link_board(commit: &mut Commit) -> Result<(usize, usize), CommandError> {
    let mut netlist = netlist_of_schematic(commit.design(), commit.project())?;
    let reread = netlist_as_reread(commit.design())?;
    for component in netlist.components.iter_mut().filter(|component| component.kiids.len() > 1) {
        if let Some(saved) = reread.components.iter().find(|saved| saved.reference == component.reference) {
            component.kiids = saved.kiids.clone();
        }
    }
    let options = UpdateOptions { lookup_by_timestamp: false, replace_footprints: false, ..UpdateOptions::default() };
    let project = commit.project();
    let text_style = |layer| text_defaults(project, layer);
    let mut updater = Updater::new(commit.design(), options, false, &text_style);
    let added = updater.update_netlist(&netlist);
    updater.finish();
    let updated = std::mem::take(&mut updater.board);
    if !added.is_empty() {
        return Err(CommandError::Refused("the schematic holds parts that the board does not".to_string()));
    }
    let (nets, footprints, renamed) = relinked(commit.design().pcb(), &updated)?;
    commit.set_nets(nets);
    for footprint in footprints {
        replace_item(commit, footprint.uuid, BoardItem::Footprint(footprint))?;
    }
    Ok((netlist.components.len(), renamed))
}

fn relinked(board: &Board, updated: &Board) -> Result<(Vec<String>, Vec<Footprint>, usize), CommandError> {
    let mut nets = board.nets.clone();
    let mut named: BTreeMap<i32, &str> = BTreeMap::new();
    let mut footprints = Vec::new();
    let mut pins: BTreeMap<i32, BTreeSet<(Kiid, &str)>> = BTreeMap::new();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            pins.entry(pad.net).or_default().insert((footprint.uuid, pad.number.as_str()));
        }
    }
    for (old, new) in board.footprints.iter().zip(&updated.footprints) {
        let mut footprint = Footprint::clone(new);
        for (pad, was) in footprint.pads.iter_mut().zip(&old.pads) {
            let (name, wanted) = (board.net_name(was.net), updated.net_name(pad.net));
            pad.net = if name != wanted && !wanted.is_empty() && (name.is_empty() || name.starts_with("unconnected-(") && pins[&was.net].len() == 1) {
                let at = nets.iter().position(|net| net == wanted).unwrap_or_else(|| {
                    nets.push(wanted.to_string());
                    nets.len() - 1
                });
                i32::try_from(at).map_err(|_| CommandError::Refused("the board has too many nets".to_string()))?
            } else {
                if !name.is_empty() && *named.entry(was.net).or_insert(wanted) != wanted {
                    return Err(CommandError::Refused(format!("linking would split net {name}; the board and the schematic do not agree")));
                }
                was.net
            };
        }
        if footprint != **old {
            footprints.push(footprint);
        }
    }
    let mut renamed = 0;
    for (code, wanted) in named {
        let slot = usize::try_from(code).ok().and_then(|code| nets.get_mut(code));
        if let Some(slot) = slot.filter(|name| name.as_str() != wanted) {
            renamed += 1;
            *slot = wanted.to_string();
        }
    }
    let mut taken = BTreeSet::new();
    if let Some(name) = nets.iter().find(|name| !name.is_empty() && !taken.insert(name.as_str())) {
        return Err(CommandError::Refused(format!("linking would join two nets as {name}; the board and the schematic do not agree")));
    }
    Ok((nets, footprints, renamed))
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

fn replace_item(commit: &mut Commit, id: Kiid, new: BoardItem) -> Result<(), CommandError> {
    commit.modify(DocId::Board, id, |item| *item = Item::Board(new))
}

fn stage_board(commit: &mut Commit, updated: Board) -> Result<(), CommandError> {
    let board = commit.design().pcb().clone();
    commit.set_nets(updated.nets.clone());
    let kept: HashSet<Kiid> = updated.footprints.iter().map(|footprint| footprint.uuid).collect();
    for footprint in board.footprints.iter().filter(|footprint| !kept.contains(&footprint.uuid)) {
        commit.remove(DocId::Board, footprint.uuid)?;
    }
    let old_footprints: HashMap<Kiid, _> = board.footprints.iter().map(|footprint| (footprint.uuid, footprint)).collect();
    for footprint in &updated.footprints {
        let new = || BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(footprint));
        match old_footprints.get(&footprint.uuid) {
            Some(&old) if old == footprint => {}
            Some(_) => replace_item(commit, footprint.uuid, new())?,
            None => commit.add(DocId::Board, Item::Board(new()))?,
        }
    }
    let kept: HashSet<Kiid> = updated.groups.iter().map(|group| group.uuid).collect();
    for group in board.groups.iter().filter(|group| !kept.contains(&group.uuid)) {
        if commit.design().locate(DocId::Board, group.uuid).is_some() {
            commit.remove(DocId::Board, group.uuid)?;
        }
    }
    let old_groups: HashMap<Kiid, _> = board.groups.iter().map(|group| (group.uuid, group)).collect();
    for group in &updated.groups {
        match old_groups.get(&group.uuid) {
            Some(&old) if old == group => {}
            Some(_) => replace_item(commit, group.uuid, BoardItem::Group(group.clone()))?,
            None => commit.add(DocId::Board, Item::Board(BoardItem::Group(group.clone())))?,
        }
    }
    for (old, new) in board.tracks.iter().zip(&updated.tracks).filter(|(old, new)| old != new) {
        replace_item(commit, old.uuid(), BoardItem::Track(new.clone()))?;
    }
    for (old, new) in board.zones.iter().zip(&updated.zones).filter(|(old, new)| old != new) {
        replace_item(commit, old.uuid, BoardItem::Zone(crate::pcb::zone::Zone::clone(new)))?;
    }
    for (old, new) in board.drawings.iter().zip(&updated.drawings).filter(|(old, new)| old != new) {
        replace_item(commit, old.uuid(), BoardItem::Drawing(new.clone()))?;
    }
    commit.set_board_variants(updated.variants, updated.current_variant);
    Ok(())
}

fn update_from_schematic(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if args.bool("apply_design_block_layouts") {
        return Err(CommandError::bad_argument("apply_design_block_layouts", "applying design block layouts is not ported"));
    }
    commit.design().loaded_board()?;
    let netlist = schematic_netlist(commit.design(), commit.project())?;
    let named = args.texts("references");
    if let Some(unknown) = named.iter().find(|name| netlist.component_by_reference(name).is_none()) {
        return Err(CommandError::argument("references", format!("no symbol of the schematic is {unknown}")));
    }
    let only = (!named.is_empty()).then(|| named.iter().cloned().collect());
    update_board(commit, args, update_options(args), &netlist, Vec::new(), only)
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
    commit.design().loaded_board()?;
    let file = std::path::Path::new(args.text("netlist"));
    if !file.is_file() {
        return Err(CommandError::bad_argument("netlist", "The netlist file does not exist."));
    }
    let netlist = crate::pcb::netlist_reader::netlist_reader::read_netlist_file(file).map_err(crate::core::refused)?;
    let by_timestamp = args.text("match") != "reference";
    let how = if !by_timestamp { "Using reference designators to match symbols and footprints." } else { "Using tstamps (unique IDs) to match symbols and footprints." };
    let head = vec![
        json!({ "severity": "info", "kind": "head", "message": format!("Reading netlist file '{}'.", file.display()) }),
        json!({ "severity": "info", "kind": "head", "message": how }),
    ];
    update_board(commit, args, options(args, by_timestamp), &netlist, head, None)
}

fn update_board(commit: &mut Commit, args: &Args, options: UpdateOptions, netlist: &Netlist, head: Vec<Value>, only: Option<BTreeSet<String>>) -> Result<(), CommandError> {
    let project = commit.project();
    let dry_run = args.bool("dry_run");
    let text_style = |layer| text_defaults(project, layer);
    let mut updater = Updater::new(commit.design(), options, dry_run, &text_style);
    updater.only = only;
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
