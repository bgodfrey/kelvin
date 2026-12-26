use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use crate::design_block::FileOp;
use crate::kiid::Kiid;
use crate::pcb::board::BoardVariant;
use crate::pcb::embedded::EmbeddedFiles;
use crate::project::Project;
use crate::project::project_file::ProjectFile;
use crate::sch::LibSymbol;
use crate::sch::screen::SchItem;
use crate::drawing_sheet::PngHeader;
use crate::sch::variants::SchematicVariants;

use crate::pcb::footprint::Footprint;

mod plan;
mod range;
pub(super) use range::{Extremes, board_item_extremes, check_extremes};

use super::design::{BoardOrigin, BoardSettings, Design, DocId, DsState, Held, Item, LibraryFootprint, LibraryTarget, Slot, ScreenSettings};
use super::job::Job;
use super::pcb_item::{BoardItem, BoardRef};
use crate::pcb::item::Drawing;
use super::{CommandError, Diff, ItemChange};

mod bulk;
mod teardrops;
pub(super) use bulk::Latest;
pub(super) use teardrops::TeardropBase;

#[derive(Debug)]
pub(super) enum Picker {
    New { doc: DocId, slot: Slot, id: Kiid, kind: &'static str },
    Deleted { doc: DocId, slot: Slot, item: Held },
    Changed { doc: DocId, slot: Slot, item: Held },
    LibSymbol { doc: DocId, name: String, other: Option<LibSymbol> },
    Nets { other: Vec<String> },
    DrawingSheet { other: DsState },
    Screen { index: usize, file: PathBuf },
    ScreenSettings { index: usize, other: ScreenSettings },
    Project { other: ProjectFile },
    BoardSettings { other: BoardSettings },
    DrcRules { other: Option<String> },
    Target { index: usize, other: LibraryTarget },
    PadMaster { index: usize, other: Box<crate::pcb::pad::Pad> },
    SchVariants { other: SchematicVariants },
    BusAliases { other: Vec<crate::sch::items::BusAlias> },
    BoardVariants { other: (Vec<BoardVariant>, String) },
    BoardEmbeddedFiles { other: (EmbeddedFiles, bool) },
    BoardMarkers { other: Vec<crate::pcb::marker::PcbMarker> },
    BoardPlan { other: std::sync::Arc<crate::pcb::plan::BoardPlan> },
    RepeatItems { other: Vec<(SchItem, Option<LibSymbol>)> },
    SchEmbeddedFiles { index: usize, other: (crate::pcb::embedded::EmbeddedFiles, bool) },
    Library { index: usize, file: PathBuf },
    Schematic { other: Option<Box<crate::sch::Schematic>> },
}

impl Picker {
    pub(super) fn doc(&self) -> Option<DocId> {
        match self {
            Picker::New { doc, .. } | Picker::Deleted { doc, .. } | Picker::Changed { doc, .. } | Picker::LibSymbol { doc, .. } => Some(*doc),
            Picker::Nets { .. } | Picker::BoardSettings { .. } | Picker::BoardVariants { .. } | Picker::BoardEmbeddedFiles { .. } | Picker::BoardMarkers { .. } | Picker::BoardPlan { .. } => Some(DocId::Board),
            Picker::DrawingSheet { .. } => Some(DocId::DrawingSheet),
            Picker::Screen { index, .. } | Picker::ScreenSettings { index, .. } | Picker::SchEmbeddedFiles { index, .. } => Some(DocId::Screen(*index)),
            Picker::Target { index, .. } | Picker::PadMaster { index, .. } => Some(DocId::Footprint(*index)),
            Picker::Library { index, .. } => Some(DocId::SymbolLib(*index)),
            Picker::Project { .. } | Picker::SchVariants { .. } | Picker::BusAliases { .. } | Picker::DrcRules { .. } | Picker::RepeatItems { .. } | Picker::Schematic { .. } => None,
        }
    }

    pub(super) fn changes_project(&self) -> bool {
        matches!(self, Picker::Project { .. } | Picker::SchVariants { .. })
    }

    pub(super) fn is_drc_rules(&self) -> bool {
        matches!(self, Picker::DrcRules { .. })
    }

    pub(super) fn target(&self) -> Option<(DocId, Kiid)> {
        match self {
            Picker::New { doc, id, .. } => Some((*doc, *id)),
            Picker::Deleted { doc, item, .. } | Picker::Changed { doc, item, .. } => Some((*doc, item.uuid())),
            _ => None,
        }
    }

    pub(super) fn kind(&self) -> Option<&'static str> {
        match self {
            Picker::New { kind, .. } => Some(kind),
            Picker::Deleted { item, .. } | Picker::Changed { item, .. } => Some(item.kind()),
            _ => None,
        }
    }

    fn invert(self, design: &mut Design, project: Option<&mut ProjectFile>) -> Picker {
        match self {
            Picker::New { doc, slot, .. } => Picker::Deleted { doc, slot, item: design.take(doc, slot) },
            Picker::Deleted { doc, slot, item } => {
                let (id, kind) = (item.uuid(), item.kind());
                design.insert(doc, slot.index, item);
                Picker::New { doc, slot, id, kind }
            }
            Picker::Changed { doc, slot, item } => Picker::Changed { doc, slot, item: design.swap(doc, slot, item) },
            Picker::LibSymbol { doc, name, other } => {
                let other = design.swap_lib_symbol(doc, &name, other);
                Picker::LibSymbol { doc, name, other }
            }
            Picker::Nets { other } => Picker::Nets { other: design.swap_nets(other) },
            Picker::DrawingSheet { other } => Picker::DrawingSheet { other: design.swap_drawing_sheet(other) },
            Picker::Screen { index, file } => Picker::Screen { index, file: design.swap_screen_file(index, file) },
            Picker::ScreenSettings { index, other } => Picker::ScreenSettings { index, other: design.swap_screen_settings(index, other) },
            Picker::Project { other } => {
                let file = project.expect("a project picker belongs to an engine with a project");
                Picker::Project { other: std::mem::replace(file, other) }
            }
            Picker::BoardSettings { other } => Picker::BoardSettings { other: design.swap_board_settings(other) },
            Picker::DrcRules { other } => Picker::DrcRules { other: std::mem::replace(&mut design.drc_rules, other) },
            Picker::Target { index, other } => Picker::Target { index, other: design.swap_library_target(index, other) },
            Picker::PadMaster { index, other } => {
                Picker::PadMaster { index, other: Box::new(std::mem::replace(&mut design.footprint_editor.pad_master, *other)) }
            }
            Picker::SchVariants { other } => Picker::SchVariants { other: design.swap_sch_variants(other) },
            Picker::BusAliases { other } => Picker::BusAliases { other: design.swap_bus_aliases(other) },
            Picker::BoardVariants { other } => Picker::BoardVariants { other: design.swap_board_variants(other) },
            Picker::BoardEmbeddedFiles { other } => Picker::BoardEmbeddedFiles { other: design.swap_board_embedded_files(other) },
            Picker::BoardMarkers { other } => Picker::BoardMarkers { other: design.swap_board_markers(other) },
            Picker::BoardPlan { other } => Picker::BoardPlan { other: design.swap_board_plan(other) },
            Picker::RepeatItems { other } => Picker::RepeatItems { other: design.swap_repeat_items(other) },
            Picker::SchEmbeddedFiles { index, other } => Picker::SchEmbeddedFiles { index, other: design.swap_schematic_embedded_files(other) },
            Picker::Library { index, file } => Picker::Library { index, file: design.swap_library_file(index, file) },
            Picker::Schematic { other } => Picker::Schematic { other: design.swap_schematic(other) },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Seen<'a> {
    Sch(&'a SchItem),
    Board(BoardRef<'a>),
}

impl<'a> Seen<'a> {
    fn of(held: &'a Held) -> Seen<'a> {
        match held {
            Held::Item(Item::Sch(item)) => Seen::Sch(item),
            held => Seen::Board(held.board_ref().expect("a held item that is not a schematic item is a board item")),
        }
    }
}

pub struct Commit<'a> {
    design: &'a mut Design,
    project: Option<&'a Project>,
    edited: Option<ProjectFile>,
    pickers: Vec<Picker>,
    latest: Latest,
    outputs: Vec<serde_json::Value>,
    files: Vec<FileOp>,
    typed: Option<super::typed_items::Typed>,
    teardrop_base: Option<TeardropBase>,
    skip_teardrops: bool,
    teardrop_settings_changed: bool,
    records_changes_only: bool,
    autoplace_hooks: super::ar_autoplacer::AutoplaceHooks,
    current_track_width: Option<i32>,
    free_pads: bool,
    pending_fill: Option<crate::pcb::board::Board>,
    pub(super) pending_autoroute: Option<Arc<super::Autorouted>>,
    pub(super) route_stamp: Option<super::Stamp>,
    pub(super) resume_at: Option<(usize, u64)>,
    pub(super) route_resumes: super::pcb_route_contract::Resumes,
    route_tool: Option<crate::router::router_tool::RouterTool>,
    run_job: Arc<Job>,
    interrupt: Option<Arc<crate::progress_reporter::ProgressReporter>>,
    pub(super) current_call: usize,
}

pub(super) struct Finished {
    pub pickers: Vec<Picker>,
    pub edited: Option<ProjectFile>,
    pub outputs: Vec<serde_json::Value>,
    pub files: Vec<FileOp>,
}

impl<'a> Commit<'a> {
    pub(super) fn new(design: &'a mut Design, project: Option<&'a Project>) -> Commit<'a> {
        let skip_teardrops = design.keep_nets_on_commit;
        Commit { design, project, edited: None, pickers: Vec::new(), latest: Default::default(), outputs: Vec::new(), files: Vec::new(), typed: None, teardrop_base: None, skip_teardrops, teardrop_settings_changed: false, records_changes_only: false, autoplace_hooks: Default::default(), current_track_width: None, free_pads: false, pending_fill: None, pending_autoroute: None, route_stamp: None, resume_at: None, route_resumes: Default::default(), route_tool: None, run_job: Arc::new(Job::default()), interrupt: None, current_call: 0 }
    }

    pub(super) fn with_autoplace_hooks(mut self, hooks: super::ar_autoplacer::AutoplaceHooks) -> Commit<'a> {
        self.autoplace_hooks = hooks;
        self
    }

    pub(super) fn with_current_track_width(mut self, width: Option<i32>) -> Commit<'a> {
        self.current_track_width = width;
        self
    }

    pub(super) fn with_route_tool(mut self, tool: Option<crate::router::router_tool::RouterTool>) -> Commit<'a> {
        self.route_tool = tool;
        self
    }

    pub(super) fn with_run_job(mut self, job: Arc<Job>) -> Commit<'a> {
        self.run_job = job;
        self
    }

    pub(super) fn with_interrupt(mut self, interrupt: Option<Arc<crate::progress_reporter::ProgressReporter>>) -> Commit<'a> {
        self.interrupt = interrupt;
        self
    }

    pub(super) fn interrupt(&self) -> Option<Arc<crate::progress_reporter::ProgressReporter>> {
        self.interrupt.clone()
    }

    pub(super) fn run_job_arc(&self) -> Arc<Job> {
        self.run_job.clone()
    }

    pub(super) fn take_route_tool(&mut self) -> Option<crate::router::router_tool::RouterTool> {
        self.route_tool.take()
    }

    pub(super) fn give_route_tool(&mut self, tool: crate::router::router_tool::RouterTool) {
        self.route_tool = Some(tool);
    }

    pub(super) fn with_free_pads(mut self, on: bool) -> Commit<'a> {
        self.free_pads = on;
        self
    }

    pub(super) fn with_pending_fill(mut self, filled: Option<crate::pcb::board::Board>) -> Commit<'a> {
        self.pending_fill = filled;
        self
    }

    pub(super) fn take_pending_fill(&mut self) -> Option<crate::pcb::board::Board> {
        self.pending_fill.take()
    }

    pub(super) fn free_pads(&self) -> bool {
        self.free_pads
    }

    pub(super) fn current_track_width(&self) -> Option<i32> {
        self.current_track_width
    }

    pub(super) fn autoplace_hooks(&self) -> &super::ar_autoplacer::AutoplaceHooks {
        &self.autoplace_hooks
    }

    pub(super) fn with_typed(mut self, typed: super::typed_items::Typed) -> Commit<'a> {
        self.typed = Some(typed);
        self
    }

    pub(super) fn record_changes_only(&mut self) {
        self.records_changes_only = true;
    }

    pub(super) fn skips_teardrops(&self) -> bool {
        self.skip_teardrops
    }

    pub(super) fn typed(&self) -> Option<&super::typed_items::Typed> {
        self.typed.as_ref()
    }

    pub fn project_file(&self) -> Result<&ProjectFile, CommandError> {
        match (&self.edited, self.project) {
            (Some(file), _) => Ok(file),
            (None, Some(project)) => Ok(&project.file),
            (None, None) => Err(no_project(damaged_project_file(self.design))),
        }
    }

    pub fn edit_project(&mut self, change: impl FnOnce(&mut ProjectFile) -> Result<(), CommandError>) -> Result<(), CommandError> {
        let current = self.project_file()?;
        let mut edited = current.clone();
        change(&mut edited)?;
        if edited != *current {
            self.edited = Some(edited);
            self.teardrop_settings_changed = true;
            self.route_tool = None;
        }
        Ok(())
    }

    pub fn output(&mut self, value: serde_json::Value) {
        self.outputs.push(value);
    }

    pub(super) fn take_output(&mut self) -> Option<serde_json::Value> {
        self.outputs.pop()
    }

    pub fn design(&self) -> &Design {
        self.design
    }

    pub(super) fn group_widths(&mut self) -> &mut std::collections::BTreeMap<Kiid, (f64, i32)> {
        &mut self.design.group_widths
    }

    pub fn edit_board_settings(&mut self, change: impl FnOnce(&mut BoardSettings) -> Result<(), CommandError>) -> Result<(), CommandError> {
        if self.design.board.is_none() {
            return Err(CommandError::Refused("the design has no board".to_string()));
        }
        let current = self.design.board_settings();
        let mut edited = current.clone();
        change(&mut edited)?;
        if edited != current {
            let other = self.design.swap_board_settings(edited);
            if !self.pickers.iter().any(|picker| matches!(picker, Picker::BoardSettings { .. })) {
                self.pickers.push(Picker::BoardSettings { other });
            }
        }
        Ok(())
    }

    pub(super) fn staged_project(&self) -> Option<std::borrow::Cow<'_, Project>> {
        let project = self.project?;
        Some(match &self.edited {
            Some(file) => std::borrow::Cow::Owned(Project { file: file.clone(), ..project.clone() }),
            None => std::borrow::Cow::Borrowed(project),
        })
    }

    pub fn project(&self) -> Option<&'a Project> {
        self.project
    }

    pub fn symbol_library(&self, nickname: &str) -> Result<std::sync::Arc<crate::library::SymbolLibrary>, CommandError> {
        self.design.symbol_library(nickname)
    }

    pub fn set_refdes_tracker(&mut self, tracker: crate::sch::refdes_tracker::RefDesTracker) {
        self.design.refdes_tracker = tracker;
    }

    pub fn find(&self, id: Kiid) -> Result<DocId, CommandError> {
        self.design.find_one(id).map(|(doc, _)| doc)
    }

    pub fn expand_groups(&self, ids: &[Kiid]) -> Result<Vec<(DocId, Kiid)>, CommandError> {
        let mut out: Vec<(DocId, Kiid)> = Vec::new();
        let mut seen = HashSet::new();
        let mut pending: Vec<(Option<DocId>, Kiid)> = ids.iter().rev().map(|&id| (None, id)).collect();
        while let Some((doc, id)) = pending.pop() {
            let doc = match doc {
                Some(doc) => doc,
                None => self.find(id)?,
            };
            if !seen.insert((doc, id)) {
                continue;
            }
            out.push((doc, id));
            if let Some(slot) = self.design.locate(doc, id) {
                pending.extend(self.design.group_members(doc, slot).into_iter().rev().map(|member| (Some(doc), member)));
            }
        }
        Ok(out)
    }

    pub fn add(&mut self, doc: DocId, item: Item) -> Result<(), CommandError> {
        self.watch_board(doc);
        let id = item.uuid();
        let new_ids = item.ids();
        let taken = self.design.reader_ids_among(doc, &new_ids);
        for (at, new_id) in new_ids.iter().enumerate() {
            if taken.contains(new_id) || new_ids[..at].contains(new_id) {
                return Err(CommandError::DuplicateItem(*new_id));
            }
        }
        if !self.design.find(id).is_empty() {
            return Err(CommandError::DuplicateItem(id));
        }
        let mut item = item;
        self.fit_format(doc, &mut item)?;
        self.append(doc, item)
    }

    fn fit_format(&self, doc: DocId, item: &mut Item) -> Result<(), CommandError> {
        let message = match item {
            Item::Board(board_item) => {
                let kicad11 = || match doc {
                    DocId::Footprint(_) => self.design.footprint(doc).kicad11.is_some(),
                    _ => self.design.pcb().kicad11.is_some(),
                };
                if let BoardItem::Drawing(Drawing::ReferenceImage(image)) = board_item {
                    image.exact_ppi = kicad11();
                }
                crate::kicad11::refuse_in_kicad10(board_item, kicad11)
            }
            Item::Sch(sch_item) => {
                let kicad11 = || self.design.schematic_is_kicad11(doc);
                if let SchItem::Bitmap(bitmap) = sch_item
                    && kicad11()
                {
                    bitmap.ppi = PngHeader::read(&bitmap.data).map_or(bitmap.ppi, |header| header.exact_ppi as i32);
                }
                crate::kicad11::refuse_in_kicad10_schematic(&[sch_item], None, kicad11)
            }
        };
        message.map_or(Ok(()), |message| Err(CommandError::Refused(message.to_owned())))
    }

    pub(super) fn append(&mut self, doc: DocId, item: Item) -> Result<(), CommandError> {
        self.watch_board(doc);
        let id = item.uuid();
        self.check_links(doc, &item)?;
        let slot = self.design.end_slot(doc, item.list());
        let kind = item.kind();
        self.design.insert(doc, slot.index, Held::Item(item));
        self.design.update_pins(doc, slot.index);
        self.pickers.push(Picker::New { doc, slot, id, kind });
        if kind == "sheet" {
            self.design.relink_sheets();
        }
        Ok(())
    }

    fn leave_group(&mut self, doc: DocId, id: Kiid) -> Result<(), CommandError> {
        let Some(group) = self.design.parent_group(doc, id) else { return Ok(()) };
        self.modify(doc, group, |item| {
            if let Some(members) = item.members_mut() {
                members.retain(|member| *member != id);
            }
        })
    }

    pub fn remove(&mut self, doc: DocId, id: Kiid) -> Result<(), CommandError> {
        self.watch_board(doc);
        self.leave_group(doc, id)?;
        let slot = self.design.locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
        self.remove_slot(doc, slot)
    }

    pub(super) fn remove_slot(&mut self, doc: DocId, slot: Slot) -> Result<(), CommandError> {
        self.watch_board(doc);
        let item = self.design.take(doc, slot);
        let old_lib = match &item {
            Held::Item(item) => lib_name(item),
            Held::Footprint(_) => None,
        };
        let kind = item.kind();
        self.pickers.push(Picker::Deleted { doc, slot, item });
        if let Some(name) = old_lib {
            self.drop_unused_lib_symbol(doc, &name);
        }
        if kind == "sheet" {
            self.design.relink_sheets();
        }
        Ok(())
    }

    pub(super) fn replace_slot(&mut self, doc: DocId, slot: Slot, item: Item) {
        self.watch_board(doc);
        let old = self.design.swap(doc, slot, Held::Item(item));
        self.pickers.push(Picker::Changed { doc, slot, item: old });
    }

    pub fn modify(&mut self, doc: DocId, id: Kiid, change: impl FnOnce(&mut Item)) -> Result<(), CommandError> {
        self.modify_with(doc, id, self.records_changes_only, change)
    }

    pub fn modify_changed(&mut self, doc: DocId, id: Kiid, change: impl FnOnce(&mut Item)) -> Result<(), CommandError> {
        self.modify_with(doc, id, true, change)
    }

    pub fn replace(&mut self, doc: DocId, id: Kiid, item: Item) -> Result<(), CommandError> {
        if self.records_changes_only {
            return self.modify_with(doc, id, true, |slot| *slot = item);
        }
        self.watch_board(doc);
        let slot = self.design.locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
        let before = Before::of(self.design.seen(doc, slot));
        self.put(doc, id, slot, before, item)
    }

    fn modify_with(&mut self, doc: DocId, id: Kiid, only_if_changed: bool, change: impl FnOnce(&mut Item)) -> Result<(), CommandError> {
        self.watch_board(doc);
        let slot = self.design.locate(doc, id).ok_or(CommandError::UnknownItem(id))?;
        let mut item = self.design.get(doc, slot);
        let before = Before::of(self.design.seen(doc, slot));
        let unchanged = only_if_changed.then(|| item.clone());
        change(&mut item);
        if unchanged.as_ref() == Some(&item) {
            return Ok(());
        }
        self.put(doc, id, slot, before, item)
    }

    fn put(&mut self, doc: DocId, id: Kiid, slot: Slot, before: Before, item: Item) -> Result<(), CommandError> {
        let Before { kind, lib: old_lib, ids: old_ids, shape: was_shape } = before;
        let is_shape = |item: &Item| matches!(item, Item::Board(BoardItem::Drawing(Drawing::Shape(_))));
        let both_shapes = was_shape && is_shape(&item);
        if item.uuid() != id || (item.kind() != kind && !both_shapes) {
            return Err(CommandError::Refused(format!("The change does not match the item {kind} {id}.")));
        }
        let mut item = item;
        self.fit_format(doc, &mut item)?;
        let new_ids = item.ids();
        if new_ids != old_ids {
            let taken = self.design.reader_ids(doc);
            for (at, new_id) in new_ids.iter().enumerate() {
                if new_ids[..at].contains(new_id) || (!old_ids.contains(new_id) && taken.contains(new_id)) {
                    return Err(CommandError::DuplicateItem(*new_id));
                }
            }
        }
        let new_lib = lib_name(&item);
        if new_lib != old_lib || kind == "sheet" {
            self.check_links(doc, &item)?;
        }
        let old = self.design.swap(doc, slot, Held::Item(item));
        self.design.update_pins(doc, slot.index);
        let captured = self.latest.picker(&self.pickers, doc, id);
        if !matches!(captured, Some(Picker::New { .. } | Picker::Changed { .. })) {
            self.pickers.push(Picker::Changed { doc, slot, item: old });
        }
        if let Some(old_lib) = old_lib
            && new_lib.as_ref() != Some(&old_lib)
        {
            self.drop_unused_lib_symbol(doc, &old_lib);
        }
        if kind == "sheet" {
            self.design.relink_sheets();
        }
        Ok(())
    }

    pub fn insert_lib_symbol(&mut self, doc: DocId, name: &str, symbol: LibSymbol) -> Result<(), CommandError> {
        match self.design.lib_symbol(doc, name) {
            Some(existing) if *existing == symbol => Ok(()),
            Some(_) => Err(CommandError::Refused(format!("the document already has a different library symbol {name}"))),
            None => self.set_lib_symbol(doc, name, Some(symbol)),
        }
    }

    pub fn edit_drawing_sheet(&mut self, change: impl FnOnce(&mut DsState) -> Result<(), CommandError>) -> Result<(), CommandError> {
        let mut state = self.design.drawing_sheet_doc().state.clone();
        change(&mut state)?;
        if state != self.design.drawing_sheet_doc().state {
            let other = self.design.swap_drawing_sheet(state);
            self.pickers.push(Picker::DrawingSheet { other });
        }
        Ok(())
    }

    pub fn replace_lib_symbol(&mut self, doc: DocId, name: &str, symbol: LibSymbol) {
        if let Some(old) = self.design.swap_lib_symbol(doc, name, Some(symbol)) {
            self.pickers.push(Picker::LibSymbol { doc, name: name.to_string(), other: Some(old) });
        }
    }

    pub fn set_nets(&mut self, nets: Vec<String>) {
        if nets.as_slice() != self.design.nets() {
            let other = self.design.swap_nets(nets);
            self.pickers.push(Picker::Nets { other });
        }
    }

    pub fn set_drc_rules(&mut self, text: Option<String>) -> Result<(), CommandError> {
        if self.design.board.is_none() {
            return Err(CommandError::Refused("the design has no board, so it has no design rules file".to_string()));
        }
        if text == self.design.drc_rules {
            return Ok(());
        }
        let other = std::mem::replace(&mut self.design.drc_rules, text);
        if !self.pickers.iter().any(Picker::is_drc_rules) {
            self.pickers.push(Picker::DrcRules { other });
        }
        Ok(())
    }

    pub fn set_sch_variants(&mut self, variants: SchematicVariants) {
        if variants != self.design.schematic().variants {
            let other = self.design.swap_sch_variants(variants);
            self.pickers.push(Picker::SchVariants { other });
        }
    }

    pub fn set_bus_aliases(&mut self, aliases: Vec<crate::sch::items::BusAlias>) {
        if aliases != self.design.schematic().bus_aliases {
            let other = self.design.swap_bus_aliases(aliases);
            self.pickers.push(Picker::BusAliases { other });
        }
    }

    pub fn set_board_variants(&mut self, variants: Vec<BoardVariant>, current: String) {
        let board = self.design.pcb();
        if variants != board.variants || current != board.current_variant {
            let other = self.design.swap_board_variants((variants, current));
            self.pickers.push(Picker::BoardVariants { other });
        }
    }

    pub fn set_repeat_items(&mut self, items: Vec<(SchItem, Option<LibSymbol>)>) {
        let other = self.design.swap_repeat_items(items);
        self.pickers.push(Picker::RepeatItems { other });
    }

    pub fn edit_board_markers(&mut self, change: impl FnOnce(&mut Vec<crate::pcb::marker::PcbMarker>)) -> Result<(), CommandError> {
        if self.design.board.is_none() {
            return Err(CommandError::Refused("the design has no board".to_string()));
        }
        let mut markers = self.design.pcb().markers.clone();
        change(&mut markers);
        let other = self.design.swap_board_markers(markers);
        self.pickers.push(Picker::BoardMarkers { other });
        Ok(())
    }

    pub fn edit_board_embedded_files(&mut self, change: impl FnOnce(&mut EmbeddedFiles, &mut bool)) {
        let board = self.design.pcb();
        let (mut files, mut embedded_fonts) = (board.embedded_files.clone(), board.embedded_fonts);
        change(&mut files, &mut embedded_fonts);
        if files != board.embedded_files || embedded_fonts != board.embedded_fonts {
            let other = self.design.swap_board_embedded_files((files, embedded_fonts));
            self.pickers.push(Picker::BoardEmbeddedFiles { other });
        }
    }

    pub fn edit_schematic_embedded_files(&mut self, change: impl FnOnce(&mut crate::pcb::embedded::EmbeddedFiles, &mut bool)) {
        let schematic = self.design.schematic();
        let (mut files, mut embedded_fonts) = (schematic.embedded_files.clone(), schematic.embedded_fonts);
        change(&mut files, &mut embedded_fonts);
        if files != schematic.embedded_files || embedded_fonts != schematic.embedded_fonts {
            let index = schematic.top_levels[0].screen;
            let other = self.design.swap_schematic_embedded_files((files, embedded_fonts));
            self.pickers.push(Picker::SchEmbeddedFiles { index, other });
        }
    }

    fn check_links(&mut self, doc: DocId, item: &Item) -> Result<(), CommandError> {
        match item {
            Item::Sch(SchItem::Symbol(symbol)) => {
                let name = symbol.sch_symbol_library_name();
                if self.design.lib_symbol(doc, &name).is_none() {
                    return Err(CommandError::Refused(format!(
                        "the document has no library symbol {name}; add it in a (lib_symbols (symbol \"{name}\" ...)) list in the same text"
                    )));
                }
                Ok(())
            }
            Item::Sch(SchItem::Sheet(sheet)) => self.design.link_sheet(doc, sheet),
            Item::Sch(_) | Item::Board(_) => Ok(()),
        }
    }

    fn drop_unused_lib_symbol(&mut self, doc: DocId, name: &str) {
        let used = self.design.screen(doc).items.iter().any(|item| match item {
            SchItem::Symbol(symbol) => symbol.sch_symbol_library_name() == name,
            _ => false,
        });
        if !used && self.design.lib_symbol(doc, name).is_some() {
            let other = self.design.swap_lib_symbol(doc, name, None);
            self.pickers.push(Picker::LibSymbol { doc, name: name.to_string(), other });
        }
    }

    pub(super) fn touched(&self, wanted: impl Fn(DocId) -> bool) -> Vec<(DocId, Option<Seen<'_>>, Option<Seen<'_>>)> {
        let now = |doc: DocId, id: Kiid, at: Slot| self.design.locate_near(doc, id, at).map(|slot| self.design.seen(doc, slot));
        self.pickers
            .iter()
            .filter(|picker| picker.doc().is_some_and(&wanted))
            .filter_map(|picker| match picker {
                Picker::New { doc, id, slot, .. } => Some((*doc, None, now(*doc, *id, *slot))),
                Picker::Deleted { doc, item, .. } => Some((*doc, Some(Seen::of(item)), None)),
                Picker::Changed { doc, item, slot } => Some((*doc, Some(Seen::of(item)), now(*doc, item.uuid(), *slot))),
                _ => None,
            })
            .collect()
    }

    pub fn open_library_footprint(
        &mut self,
        target: LibraryTarget,
        footprint: Footprint,
        on_disk: Option<(PathBuf, Footprint)>,
        board_origin: Option<BoardOrigin>,
    ) -> Result<DocId, CommandError> {
        let index = self.design.push_library_footprint(LibraryFootprint { target, footprint: None, on_disk, board_origin });
        let doc = DocId::Footprint(index);
        self.add(doc, Item::Board(BoardItem::Footprint(footprint)))?;
        Ok(doc)
    }

    pub fn set_pad_master(&mut self, doc: DocId, pad: crate::pcb::pad::Pad) {
        let DocId::Footprint(index) = doc else { panic!("{doc:?} is not a library footprint") };
        if self.design.footprint_editor.pad_master != pad {
            let other = Box::new(std::mem::replace(&mut self.design.footprint_editor.pad_master, pad));
            self.pickers.push(Picker::PadMaster { index, other });
        }
    }

    pub fn set_library_target(&mut self, doc: DocId, target: LibraryTarget) {
        let DocId::Footprint(index) = doc else { panic!("{doc:?} is not a library footprint") };
        if self.design.library_footprints[index].target != target {
            let other = self.design.swap_library_target(index, target);
            self.pickers.push(Picker::Target { index, other });
        }
    }

    pub fn open_library(&mut self, nickname: &str) -> Result<DocId, CommandError> {
        self.design.open_library(nickname)
    }

    pub fn set_library_symbol(&mut self, doc: DocId, name: &str, symbol: Option<LibSymbol>) {
        let old = self.design.swap_lib_symbol(doc, name, symbol);
        let captured = self.pickers.iter().any(|picker| matches!(picker, Picker::LibSymbol { doc: d, name: n, .. } if *d == doc && n == name));
        if !captured {
            self.pickers.push(Picker::LibSymbol { doc, name: name.to_string(), other: old });
        }
    }

    pub fn new_library(&mut self, nickname: &str, file: PathBuf, lib: crate::sch::SymbolLib, table_row: Option<PathBuf>) -> DocId {
        let index = self.design.push_library(nickname, lib, table_row);
        let other = self.design.swap_library_file(index, file);
        self.pickers.push(Picker::Library { index, file: other });
        DocId::SymbolLib(index)
    }

    pub fn edit_screen_settings(&mut self, index: usize, change: impl FnOnce(&mut ScreenSettings) -> Result<(), CommandError>) -> Result<(), CommandError> {
        let mut settings = self.design.screen_settings(index);
        change(&mut settings)?;
        if settings != self.design.screen_settings(index) {
            let other = self.design.swap_screen_settings(index, settings);
            self.pickers.push(Picker::ScreenSettings { index, other });
        }
        Ok(())
    }

    pub(super) fn new_schematic(&mut self, schematic: crate::sch::Schematic) {
        let other = self.design.swap_schematic(Some(Box::new(schematic)));
        self.pickers.push(Picker::Schematic { other });
    }

    pub fn new_screen(&mut self, file: PathBuf, screen: crate::sch::Screen) -> DocId {
        let index = self.design.push_screen(screen);
        let other = self.design.swap_screen_file(index, file);
        self.pickers.push(Picker::Screen { index, file: other });
        DocId::Screen(index)
    }

    pub fn link_screen_sheets(&mut self, doc: DocId) -> Result<(), CommandError> {
        let DocId::Screen(index) = doc else { return Ok(()) };
        let sheets: Vec<crate::sch::sheet::Sheet> = self.design.schematic().screens[index].screen.sheets().cloned().collect();
        sheets.iter().try_for_each(|sheet| self.design.link_sheet(doc, sheet))
    }

    pub fn stages_parts(&self) -> bool {
        self.files.iter().any(|op| matches!(op, FileOp::Parts(_)))
    }

    pub fn stage_files(&mut self, ops: Vec<FileOp>) {
        self.files.extend(ops);
    }

    pub(super) fn staged_files(&self) -> usize {
        self.files.len()
    }

    pub(super) fn finish(mut self) -> Finished {
        super::pcb_commit::recalculate(self.design, &mut self.pickers);
        Finished { pickers: self.pickers, edited: self.edited, outputs: self.outputs, files: self.files }
    }

    pub(super) fn trial<T, E>(&mut self, run: impl FnOnce(&mut Commit) -> Result<T, E>) -> Result<T, E> {
        let mut sub = Commit::new(self.design, self.project);
        sub.edited.clone_from(&self.edited);
        match run(&mut sub) {
            Ok(value) => {
                self.pickers.append(&mut sub.pickers);
                self.outputs.append(&mut sub.outputs);
                self.edited = sub.edited;
                Ok(value)
            }
            Err(error) => {
                sub.revert();
                Err(error)
            }
        }
    }

    pub(super) fn revert(self) {
        put_data_in_previous_state(self.design, None, self.pickers, None);
    }
}

fn damaged_project_file(design: &Design) -> Option<std::path::PathBuf> {
    let root = design.board.as_ref().map(|(path, _)| path.clone()).or_else(|| design.schematic.as_ref().map(|schematic| schematic.screens[schematic.top_levels[0].screen].file.clone()))?;
    let file = root.with_extension("kicad_pro");
    file.is_file().then_some(file)
}

fn no_project(damaged: Option<std::path::PathBuf>) -> CommandError {
    match damaged {
        Some(file) => CommandError::Refused(format!("the design's project file {} could not be read, so it has no project settings", file.display())),
        None => CommandError::Refused("the design has no project file (.kicad_pro), so it has no project settings".to_string()),
    }
}

struct Before {
    kind: &'static str,
    lib: Option<String>,
    ids: Vec<Kiid>,
    shape: bool,
}

impl Before {
    fn of(item: Seen) -> Before {
        match item {
            Seen::Sch(item) => Before {
                kind: super::sch_item::kind(item),
                lib: match item {
                    SchItem::Symbol(symbol) => Some(symbol.sch_symbol_library_name()),
                    _ => None,
                },
                ids: super::sch_item::reader_ids(item),
                shape: false,
            },
            Seen::Board(item) => Before { kind: item.kind(), lib: None, ids: super::pcb_item::ids(item), shape: matches!(item, BoardRef::Drawing(Drawing::Shape(_))) },
        }
    }
}

fn lib_name(item: &Item) -> Option<String> {
    match item {
        Item::Sch(SchItem::Symbol(symbol)) => Some(symbol.sch_symbol_library_name()),
        Item::Sch(_) | Item::Board(_) => None,
    }
}

pub(super) type Place = fn(&Design, Picker) -> Option<Picker>;

pub(super) fn put_data_in_previous_state(design: &mut Design, mut project: Option<&mut ProjectFile>, pickers: Vec<Picker>, place: Option<Place>) -> Vec<Picker> {
    let mut inverted = Vec::with_capacity(pickers.len());
    let mut left = pickers.into_iter().rev().peekable();
    while let Some(picker) = left.next() {
        if let Some(place) = place {
            inverted.extend(place(design, picker).map(|picker| picker.invert(design, project.as_deref_mut())));
            continue;
        }
        let mut run = vec![picker];
        while let Some(next) = left.next_if(|next| run[0].is_undone_with(next)) {
            run.push(next);
        }
        if run.len() < bulk::MANY {
            inverted.extend(run.into_iter().map(|picker| picker.invert(design, project.as_deref_mut())));
        } else {
            inverted.extend(bulk::invert(design, run));
        }
    }
    if inverted.iter().any(|picker| picker.kind() == Some("sheet")) {
        design.relink_sheets();
    }
    if inverted.iter().any(|picker| picker.doc() == Some(DocId::Board)) {
        design.refresh_board();
    }
    inverted
}

fn library_diff(design: &Design, pickers: &[Picker], diff: &mut Diff) {
    let mut seen: Vec<(DocId, &str)> = Vec::new();
    for picker in pickers {
        let Picker::LibSymbol { doc: doc @ DocId::SymbolLib(_), name, other } = picker else { continue };
        if seen.contains(&(*doc, name.as_str())) {
            continue;
        }
        seen.push((*doc, name));
        let document = design.name(*doc);
        let now = design.lib(*doc).symbol(name);
        let change = |id: String, kind: &'static str| ItemChange { document: document.clone(), id, kind };
        match (other, now) {
            (None, Some(_)) => diff.added.push(change(name.clone(), "lib_symbol")),
            (Some(_), None) => diff.removed.push(change(name.clone(), "lib_symbol")),
            (Some(before), Some(after)) if before != after => {
                diff.modified.push(change(name.clone(), "lib_symbol"));
                for item in &after.items {
                    match before.items.iter().find(|old| old.uuid() == item.uuid()) {
                        None => diff.added.push(change(item.uuid().to_string(), item.kind())),
                        Some(old) if old != item => diff.modified.push(change(item.uuid().to_string(), item.kind())),
                        Some(_) => {}
                    }
                }
                for old in before.items.iter().filter(|old| !after.items.iter().any(|item| item.uuid() == old.uuid())) {
                    diff.removed.push(change(old.uuid().to_string(), old.kind()));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn diff(design: &Design, project: Option<(&str, &ProjectFile)>, pickers: &[Picker]) -> Diff {
    let mut states: BTreeMap<(String, Kiid), (bool, bool, &'static str)> = BTreeMap::new();
    for picker in pickers {
        let (Some((doc, id)), Some(kind)) = (picker.target(), picker.kind()) else { continue };
        if !design.holds_document(doc) {
            continue;
        }
        let (before, after) = match picker {
            Picker::New { .. } => (false, true),
            Picker::Deleted { .. } => (true, false),
            _ => (true, true),
        };
        states
            .entry((design.name(doc), id))
            .and_modify(|state| {
                state.1 = after;
                state.2 = kind;
            })
            .or_insert((before, after, kind));
    }
    let mut diff = Diff::default();
    let before = pickers.iter().find_map(|picker| match picker {
        Picker::Project { other } => Some(other),
        _ => None,
    });
    if let (Some(before), Some((document, file))) = (before, project) {
        for section in file.changed_sections(before) {
            diff.modified.push(ItemChange { document: document.to_string(), id: section, kind: "settings" });
        }
    }
    if pickers.iter().any(|picker| matches!(picker, Picker::BoardSettings { .. })) {
        diff.modified.push(ItemChange { document: design.name(DocId::Board), id: "setup".to_string(), kind: "settings" });
    }
    let first_nets = pickers.iter().find_map(|picker| match picker {
        Picker::Nets { other } => Some(other),
        _ => None,
    });
    if first_nets.is_some_and(|before| before.iter().zip(design.nets()).any(|(before, now)| before != now)) {
        diff.modified.push(ItemChange { document: design.name(DocId::Board), id: "nets".to_string(), kind: "settings" });
    }
    for picker in pickers {
        let (doc, id) = match picker {
            Picker::BoardVariants { .. } => (DocId::Board, "variants"),
            Picker::BoardPlan { .. } => (DocId::Board, "plan"),
            Picker::BoardEmbeddedFiles { .. } => (DocId::Board, "embedded_files"),
            Picker::SchVariants { .. } => (DocId::Screen(0), "variants"),
            Picker::BusAliases { .. } => (DocId::Screen(0), "bus_aliases"),
            Picker::ScreenSettings { index, .. } => (DocId::Screen(*index), "page"),
            Picker::SchEmbeddedFiles { index, .. } => (DocId::Screen(*index), "embedded_files"),
            _ => continue,
        };
        if !design.holds_document(doc) {
            continue;
        }
        let change = ItemChange { document: design.name(doc), id: id.to_string(), kind: "settings" };
        if !diff.modified.contains(&change) {
            diff.modified.push(change);
        }
    }
    if pickers.iter().any(|picker| matches!(picker, Picker::DrawingSheet { .. })) {
        let document = design.name(DocId::DrawingSheet);
        diff.modified.push(ItemChange { document, id: "drawing_sheet".to_string(), kind: "drawing_sheet" });
    }
    if let (true, Some(file)) = (pickers.iter().any(Picker::is_drc_rules), design.drc_rules_file()) {
        let document = file.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        diff.modified.push(ItemChange { document, id: "rules".to_string(), kind: "drc_rules" });
    }
    super::footprint_edit::child_changes(design, pickers, &mut diff);
    library_diff(design, pickers, &mut diff);
    for ((document, id), (before, after, kind)) in states {
        let change = ItemChange { document, id: id.to_string(), kind };
        match (before, after) {
            (true, true) => diff.modified.push(change),
            (false, true) => diff.added.push(change),
            (true, false) => diff.removed.push(change),
            (false, false) => {}
        }
    }
    diff
}

impl Commit<'_> {
    pub fn set_lib_symbol(&mut self, doc: DocId, name: &str, symbol: Option<LibSymbol>) -> Result<(), CommandError> {
        if self.design.lib_symbol(doc, name) != symbol.as_ref() {
            let lost = symbol.as_ref().and_then(|symbol| crate::kicad11::refuse_lost_pad_maps(symbol, self.design.lib_symbol(doc, name)));
            if let Some(message) = lost.or_else(|| crate::kicad11::refuse_in_kicad10_schematic(&[], symbol.as_ref(), || self.design.schematic_is_kicad11(doc))) {
                return Err(CommandError::Refused(message.to_owned()));
            }
            let other = self.design.swap_lib_symbol(doc, name, symbol);
            self.pickers.push(Picker::LibSymbol { doc, name: name.to_string(), other });
        }
        Ok(())
    }
}
