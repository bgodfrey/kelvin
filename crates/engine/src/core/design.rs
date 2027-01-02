use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::library::LibraryManager;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::shared::Shared;
use crate::pcb::connectivity::ConnectivityData;
use crate::sch::annotate::AnnotationSettings;
use crate::sch::autoplace_fields::AutoplaceOptions;
use crate::sch::bounding_box::DrawingSettings;
use crate::sch::refdes_tracker::RefDesTracker;
use crate::project::drawing_sheet::DrawingSheet;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::Sheet;
use crate::sch::lib_symbol::LibItem;
use crate::sch::{LibSymbol, Schematic, SymbolLib};

use super::pcb_item::{self, BoardItem, BoardRef};
use super::{CommandError, pcb_commit, sch_item};

mod bulk;
mod index;
mod libraries;
mod swap;
mod types;

pub(super) use index::{BoardChildren, board_children, board_connectivity};
use index::{forget_child, hold_child, BoardSlots, LiveConnectivity, SheetLink, UuidIndex, UuidSlots};
pub use types::{
    BoardOrigin, BoardSettings, DocId, DsDocument, DsState, Held, Item, LibraryDoc, LibraryFootprint, LibraryTarget, List, Slot,
    SCHEMATIC_COPY,
};

#[derive(Debug)]
pub struct Design {
    pub dir: PathBuf,
    pub schematic: Option<Schematic>,
    pub(super) distances: Vec<super::distances::Distance>,
    pub board: Option<(PathBuf, std::sync::Arc<Board>)>,
    pub drawing_sheet_doc: Option<DsDocument>,
    sheet_links: BTreeMap<SheetLink, usize>,
    pub net_settings: Option<crate::project::project_file::NetSettings>,
    connectivity: Option<LiveConnectivity>,
    pub library_footprints: Vec<LibraryFootprint>,
    pub footprint_editor: crate::pcb::footprint_editor::EditorState,
    pub(super) group_widths: BTreeMap<Kiid, (f64, i32)>,
    pub library_manager: LibraryManager,
    pub annotation: AnnotationSettings,
    pub refdes_tracker: RefDesTracker,
    pub repeat_items: Vec<(SchItem, Option<LibSymbol>)>,
    pub drawing: DrawingSettings,
    pub autoplace_options: AutoplaceOptions,
    pub text_vars: BTreeMap<String, String>,
    pub drc_rules: Option<String>,
    pub drawing_sheet: DrawingSheet,
    pub libraries: Vec<LibraryDoc>,
    pub keep_nets_on_commit: bool,
    pub(super) holds_nets: bool,
    pub ratsnest_later: bool,
    uuid_index: std::sync::Mutex<UuidIndex>,
    pad_boxes: std::sync::Mutex<Vec<PadBoxes>>,
}

type PadBoxes = (std::sync::Weak<Footprint>, i32, Arc<Vec<crate::geom::box2::Box2I>>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesSource<'a> {
    pub text: Option<&'a str>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesText {
    pub text: Option<String>,
    pub name: String,
}

fn rules_stamp(text: Option<&str>, name: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    name.hash(&mut hasher);
    hasher.finish()
}

impl RulesSource<'_> {
    pub fn stamp(&self) -> u64 {
        rules_stamp(self.text, &self.name)
    }

    pub fn to_owned(self) -> RulesText {
        RulesText { text: self.text.map(str::to_string), name: self.name }
    }
}

impl RulesText {
    pub fn stamp(&self) -> u64 {
        rules_stamp(self.text.as_deref(), &self.name)
    }

    pub fn source(&self) -> RulesSource<'_> {
        RulesSource { text: self.text.as_deref(), name: self.name.clone() }
    }
}

const PAD_BOXES_KEPT: usize = 8;

pub(super) fn no_board() -> CommandError {
    CommandError::Refused("the design has no board".to_string())
}

impl Design {
    pub fn snapshot(&self) -> Design {
        let mut copy = self.schematic_snapshot();
        copy.board = self.board.clone();
        copy
    }

    pub fn schematic_snapshot(&self) -> Design {
        Design {
            dir: self.dir.clone(),
            schematic: self.schematic.clone(),
            distances: self.distances.clone(),
            board: None,
            drawing_sheet_doc: None,
            sheet_links: self.sheet_links.clone(),
            net_settings: self.net_settings.clone(),
            connectivity: None,
            library_footprints: Vec::new(),
            footprint_editor: Default::default(),
            group_widths: self.group_widths.clone(),
            library_manager: self.library_manager.share(),
            annotation: self.annotation.clone(),
            refdes_tracker: self.refdes_tracker.clone(),
            repeat_items: Vec::new(),
            drawing: self.drawing.clone(),
            autoplace_options: self.autoplace_options.clone(),
            text_vars: self.text_vars.clone(),
            drc_rules: self.drc_rules.clone(),
            drawing_sheet: self.drawing_sheet.clone(),
            libraries: Vec::new(),
            keep_nets_on_commit: self.keep_nets_on_commit,
            holds_nets: self.holds_nets,
            ratsnest_later: self.ratsnest_later,
            uuid_index: Default::default(),
            pad_boxes: Default::default(),
        }
    }

    pub fn board_only(&self) -> Design {
        let mut snapshot = Design::new(self.dir.clone(), None, None, self.library_manager.share());
        snapshot.board = self.board.clone();
        snapshot.drc_rules = self.drc_rules.clone();
        snapshot
    }

    pub fn new(dir: PathBuf, schematic: Option<Schematic>, board: Option<(PathBuf, Arc<Board>, ConnectivityData)>, library_manager: LibraryManager) -> Design {
        let mut sheet_links = BTreeMap::new();
        if let Some(schematic) = &schematic {
            for (parent, loaded) in schematic.screens.iter().enumerate() {
                for (sheet, &child) in loaded.screen.sheets().zip(&schematic.sheet_screens[parent]) {
                    sheet_links.insert(link(parent, sheet), child);
                }
            }
        }
        let (board, connectivity) = match board {
            Some((file, board, mut data)) => {
                data.algo.net_changes.clear();
                (Some((file, board)), Some(LiveConnectivity::new(data)))
            }
            None => (None, None),
        };
        Design {
            dir,
            schematic,
            distances: Vec::new(),
            board,
            drawing_sheet_doc: None,
            sheet_links,
            connectivity,
            library_footprints: Vec::new(),
            footprint_editor: Default::default(),
            group_widths: BTreeMap::new(),
            library_manager,
            annotation: AnnotationSettings::default(),
            refdes_tracker: RefDesTracker::default(),
            repeat_items: Vec::new(),
            drawing: DrawingSettings::default(),
            autoplace_options: AutoplaceOptions::default(),
            text_vars: BTreeMap::new(),
            net_settings: None,
            drc_rules: None,
            drawing_sheet: DrawingSheet::default_sheet(),
            libraries: Vec::new(),
            keep_nets_on_commit: false,
            holds_nets: false,
            ratsnest_later: false,
            uuid_index: Default::default(),
            pad_boxes: Default::default(),
        }
    }

    pub(super) fn rebuild_ratsnest_after_open(&mut self, stale: crate::pcb::connectivity::StaleNetRefs) {
        if let (Some(live), Some((_, board))) = (self.connectivity.as_mut(), self.board.as_ref()) {
            live.rebuild_ratsnest_later(board.clone(), stale);
        }
    }

    pub fn drc_rules_file(&self) -> Option<PathBuf> {
        self.board.as_ref().map(|(path, _)| path.with_extension("kicad_dru"))
    }

    pub fn rules_source(&self) -> RulesSource<'_> {
        RulesSource {
            text: self.drc_rules.as_deref(),
            name: self.drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }


    pub fn loaded_schematic(&self) -> Result<&Schematic, CommandError> {
        self.schematic.as_ref().ok_or_else(|| CommandError::Refused("the project has no schematic".to_owned()))
    }

    pub fn loaded_board(&self) -> Result<&Board, CommandError> {
        self.board.as_ref().map(|(_, board)| &**board).ok_or_else(|| CommandError::Refused("the project has no board".to_owned()))
    }

    pub fn open_board(&self) -> Result<&Board, CommandError> {
        self.board.as_ref().map(|(_, board)| &**board).ok_or_else(no_board)
    }

    pub fn open_connectivity(&self) -> Result<&ConnectivityData, CommandError> {
        self.connectivity().ok_or_else(no_board)
    }

    pub fn schematic(&self) -> &Schematic {
        self.schematic.as_ref().expect("a screen document belongs to a loaded schematic")
    }

    pub fn pcb(&self) -> &Board {
        &self.board.as_ref().expect("the board document belongs to a loaded board").1
    }

    pub fn drawing_sheet_doc(&self) -> &DsDocument {
        self.drawing_sheet_doc.as_ref().expect("the drawing sheet document belongs to a loaded drawing sheet")
    }

    pub(super) fn pcb_mut(&mut self) -> &mut Board {
        self.uuid_index_mut().drop_board();
        if let Some(live) = self.connectivity.as_mut() {
            live.get_mut().algo.unsettle();
        }
        self.pcb_items_mut()
    }

    fn pcb_items_mut(&mut self) -> &mut Board {
        std::sync::Arc::make_mut(&mut self.board.as_mut().expect("the board document belongs to a loaded board").1)
    }

    fn uuid_index_mut(&mut self) -> &mut UuidIndex {
        self.uuid_index.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn schematic_mut(&mut self) -> &mut Schematic {
        self.uuid_index_mut().drop_screens();
        self.schematic.as_mut().expect("the document belongs to a loaded schematic")
    }

    fn indexed_slots(&self, doc: DocId, id: Kiid) -> Vec<Slot> {
        let mut index = self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slots = match doc {
            DocId::Board => {
                let board = index.board.get_or_insert_with(|| {
                    let mut slots = BoardSlots::default();
                    for (slot, item) in self.board_items() {
                        slots.slots.entry(item.uuid()).or_default().push((slot, 0));
                    }
                    slots
                });
                return board.get(id);
            }
            DocId::Screen(screen) => index.screens.entry(screen).or_insert_with(|| {
                let mut slots = UuidSlots::new();
                for (index, item) in self.screen(doc).items.iter().enumerate() {
                    slots.entry(item.uuid()).or_default().push(Slot { list: List::Screen, index });
                }
                slots
            }),
            _ => unreachable!("only boards and screens are indexed"),
        };
        slots.get(&id).cloned().unwrap_or_default()
    }

    fn board_inserted(&mut self, list: List, index: usize) {
        self.count_children(Slot { list, index });
        let id = self.board_ref(Slot { list, index }).uuid();
        let last = self.end_slot(DocId::Board, list).index;
        if let Some(slots) = self.uuid_index_mut().board.as_mut() {
            if index + 1 < last {
                slots.shift(list, index, true);
            }
            slots.add(id, Slot { list, index });
        }
    }

    fn count_children(&mut self, slot: Slot) {
        let ids = self.uuid_index_mut().board_children.is_some().then(|| pcb_item::ids(self.board_ref(slot)));
        if let (Some(children), Some(ids)) = (self.uuid_index_mut().board_children.as_mut(), ids) {
            for child in &ids[1..] {
                hold_child(children, *child, ids[0]);
            }
        }
    }

    fn forget_children(&mut self, taken: &Held) {
        let ids = self.uuid_index_mut().board_children.is_some().then(|| pcb_item::ids(taken.board_ref().expect("a board slot holds a board item")));
        if let (Some(children), Some(ids)) = (self.uuid_index_mut().board_children.as_mut(), ids) {
            for child in &ids[1..] {
                forget_child(children, *child);
            }
        }
    }

    fn board_taken(&mut self, list: List, index: usize, taken: &Held) {
        self.forget_children(taken);
        let last = self.end_slot(DocId::Board, list).index;
        if let Some(slots) = self.uuid_index_mut().board.as_mut() {
            slots.drop(taken.uuid(), Slot { list, index });
            if index < last {
                slots.shift(list, index + 1, false);
            }
        }
    }

    fn board_swapped(&mut self, slot: Slot, old: &Held) {
        let new = self.board_ref(slot).uuid();
        if self.uuid_index_mut().board_children.is_some() {
            let (before, after) = (pcb_item::ids(old.board_ref().expect("a board slot holds a board item")), pcb_item::ids(self.board_ref(slot)));
            if before != after {
                let children = self.uuid_index_mut().board_children.as_mut().expect("the child index was just checked");
                for child in &before[1..] {
                    forget_child(children, *child);
                }
                for child in &after[1..] {
                    hold_child(children, *child, after[0]);
                }
            }
        }
        let Some(slots) = self.uuid_index_mut().board.as_mut() else { return };
        if new != old.uuid() {
            slots.drop(old.uuid(), slot);
            slots.add(new, slot);
        }
    }

    #[cfg(test)]
    pub(super) fn uuid_index_is_current(&self) -> bool {
        let index = self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let scanned = |doc: DocId| {
            let mut slots = UuidSlots::new();
            for (slot, id) in self.uuids(doc) {
                slots.entry(id).or_default().push(slot);
            }
            slots
        };
        let resolved = |board: &BoardSlots| board.slots.keys().map(|&id| (id, board.get(id))).collect::<UuidSlots>();
        let children_current = index.board_children.as_ref().is_none_or(|children| {
            let scanned = board_children(self.pcb());
            children.len() == scanned.len() && children.iter().all(|(id, held)| scanned[id].count == held.count && (held.only.is_none() || held.only == scanned[id].only))
        });
        children_current && index.board.as_ref().is_none_or(|slots| resolved(slots) == scanned(DocId::Board)) && index.screens.iter().all(|(&screen, slots)| *slots == scanned(DocId::Screen(screen)))
    }

    pub(super) fn holders_of(&self, child: Kiid) -> impl Iterator<Item = BoardRef<'_>> {
        let held = {
            let mut index = self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            index.board_children.get_or_insert_with(|| board_children(self.pcb())).get(&child).copied()
        };
        let only = held.and_then(|held| held.only).and_then(|parent| match self.indexed_slots(DocId::Board, parent).as_slice() {
            [slot] => Some(self.board_ref(*slot)),
            _ => None,
        });
        let holds = move |item: &BoardRef| {
            let mut found = false;
            pcb_item::each_child_id(*item, |id| found |= id == child);
            found
        };
        let searched = (held.is_some() && only.is_none()).then(|| self.board_items().map(|(_, item)| item).filter(holds));
        only.into_iter().chain(searched.into_iter().flatten())
    }

    fn screen_container(&self, id: Kiid) -> Option<Kiid> {
        let mut index = self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.documents().into_iter().find_map(|doc| {
            let DocId::Screen(screen) = doc else { return None };
            let children = index.screen_children.entry(screen).or_insert_with(|| {
                let mut children = rustc_hash::FxHashMap::default();
                for item in &self.screen(doc).items {
                    let ids = sch_item::reader_ids(item);
                    ids[1..].iter().for_each(|&child| _ = children.entry(child).or_insert(ids[0]));
                }
                children
            });
            children.get(&id).copied()
        })
    }

    pub(super) fn knows_board_children(&self) -> bool {
        self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner).board_children.is_some()
    }

    pub(super) fn adopt_board_children(&mut self, children: BoardChildren) {
        self.uuid_index_mut().board_children.get_or_insert(children);
    }

    pub fn board_snapshot(&self) -> Option<std::sync::Arc<Board>> {
        self.board.as_ref().map(|(_, board)| board.clone())
    }

    pub fn screen(&self, doc: DocId) -> &Screen {
        match doc {
            DocId::Screen(index) => &self.schematic().screens[index].screen,
            DocId::Board | DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => panic!("{doc:?} is not a screen"),
        }
    }

    pub(super) fn screen_mut(&mut self, doc: DocId) -> &mut Screen {
        if let DocId::Screen(index) = doc {
            let uuid_index = self.uuid_index_mut();
            uuid_index.screens.remove(&index);
            uuid_index.screen_children.remove(&index);
        }
        match doc {
            DocId::Screen(index) => &mut self.schematic.as_mut().expect("a screen document belongs to a loaded schematic").screens[index].screen,
            DocId::Board | DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => panic!("{doc:?} is not a screen"),
        }
    }

    pub fn board_items(&self) -> impl Iterator<Item = (Slot, BoardRef<'_>)> {
        let board = self.pcb();
        let slots = |list, len| (0..len).map(move |index| Slot { list, index });
        let footprints = slots(List::Footprints, board.footprints.len()).zip(board.footprints.iter().map(|footprint| BoardRef::Footprint(footprint)));
        let drawings = slots(List::Drawings, board.drawings.len()).zip(board.drawings.iter().map(BoardRef::Drawing));
        let tracks = slots(List::Tracks, board.tracks.len()).zip(board.tracks.iter().map(BoardRef::Track));
        let zones = slots(List::Zones, board.zones.len()).zip(board.zones.iter().map(|zone| BoardRef::Zone(zone)));
        let points = slots(List::Points, board.points.len()).zip(board.points.iter().map(BoardRef::Point));
        let groups = slots(List::Groups, board.groups.len()).zip(board.groups.iter().map(BoardRef::Group));
        let generators = slots(List::Generators, board.generators.len()).zip(board.generators.iter().map(BoardRef::Generator));
        footprints.chain(drawings).chain(tracks).chain(zones).chain(points).chain(groups).chain(generators)
    }

    pub fn entries(&self, doc: DocId) -> Vec<(Slot, Kiid, &'static str)> {
        match doc {
            DocId::Screen(_) => self
                .screen(doc)
                .items
                .iter()
                .enumerate()
                .map(|(index, item)| (Slot { list: List::Screen, index }, item.uuid(), sch_item::kind(item)))
                .collect(),
            DocId::Board => self.board_items().map(|(slot, item)| (slot, item.uuid(), item.kind())).collect(),
            DocId::DrawingSheet => Vec::new(),
            DocId::Footprint(_) => vec![(FOOTPRINT_SLOT, self.footprint(doc).uuid, "footprint")],
            DocId::SymbolLib(_) => Vec::new(),
        }
    }

    pub fn find(&self, id: Kiid) -> Vec<(DocId, Slot)> {
        let mut found = Vec::new();
        for doc in self.documents() {
            found.extend(self.slots_of(doc, id).into_iter().map(|slot| (doc, slot)));
        }
        found
    }

    pub(super) fn slots_of(&self, doc: DocId, id: Kiid) -> Vec<Slot> {
        match doc {
            DocId::Screen(_) | DocId::Board => self.indexed_slots(doc, id),
            _ => self.uuids(doc).filter(|(_, uuid)| *uuid == id).map(|(slot, _)| slot).collect(),
        }
    }

    fn uuids(&self, doc: DocId) -> Box<dyn Iterator<Item = (Slot, Kiid)> + '_> {
        match doc {
            DocId::Screen(_) => {
                Box::new(self.screen(doc).items.iter().enumerate().map(|(index, item)| (Slot { list: List::Screen, index }, item.uuid())))
            }
            DocId::Board => Box::new(self.board_items().map(|(slot, item)| (slot, item.uuid()))),
            DocId::DrawingSheet => Box::new(std::iter::empty()),
            DocId::Footprint(_) => Box::new(self.library_footprint(doc).footprint.iter().map(|footprint| (FOOTPRINT_SLOT, footprint.uuid))),
            DocId::SymbolLib(_) => Box::new(std::iter::empty()),
        }
    }

    pub fn find_one(&self, id: Kiid) -> Result<(DocId, Slot), CommandError> {
        match self.find(id).as_slice() {
            [] => Err(match self.container(id) {
                Some(parent) => CommandError::InsideItem { id, parent },
                None => CommandError::UnknownItem(id),
            }),
            [found] => Ok(*found),
            _ => Err(CommandError::AmbiguousItem(id)),
        }
    }

    pub(super) fn container(&self, id: Kiid) -> Option<Kiid> {
        let holder = |ids: Vec<Kiid>| ids[1..].contains(&id).then_some(ids[0]);
        self.screen_container(id).or_else(|| {
            self.documents().into_iter().find_map(|doc| match doc {
                DocId::Board => self.holders_of(id).next().map(|item| item.uuid()),
                DocId::Footprint(_) => holder(pcb_item::ids(BoardRef::Footprint(self.footprint(doc)))),
                DocId::Screen(_) | DocId::DrawingSheet | DocId::SymbolLib(_) => None,
            })
        })
    }

    pub(super) fn top_item(&self, id: Kiid) -> Option<BoardRef<'_>> {
        self.indexed_slots(DocId::Board, id).last().map(|&slot| self.board_ref(slot))
    }

    pub fn locate(&self, doc: DocId, id: Kiid) -> Option<Slot> {
        if matches!(doc, DocId::Board | DocId::Screen(_)) {
            return self.indexed_slots(doc, id).first().copied();
        }
        self.uuids(doc).find(|(_, uuid)| *uuid == id).map(|(slot, _)| slot)
    }

    pub fn locate_near(&self, doc: DocId, id: Kiid, slot: Slot) -> Option<Slot> {
        let found = self.slots_of(doc, id);
        found.iter().find(|candidate| **candidate == slot).or_else(|| found.iter().find(|candidate| candidate.list == slot.list)).or_else(|| found.first()).copied()
    }

    pub fn get(&self, doc: DocId, slot: Slot) -> Item {
        match doc {
            DocId::Screen(_) => Item::Sch(self.screen(doc).items[slot.index].clone()),
            DocId::DrawingSheet => panic!("a drawing sheet has no item slots"),
            DocId::Board => {
                let board = self.pcb();
                let index = slot.index;
                Item::Board(match slot.list {
                    List::Footprints => BoardItem::Footprint(Footprint::clone(&board.footprints[index])),
                    List::Drawings => BoardItem::Drawing(board.drawings[index].clone()),
                    List::Tracks => BoardItem::Track(board.tracks[index].clone()),
                    List::Zones => BoardItem::Zone(crate::pcb::zone::Zone::clone(&board.zones[index])),
                    List::Points => BoardItem::Point(board.points[index].clone()),
                    List::Groups => BoardItem::Group(board.groups[index].clone()),
                    List::Generators => BoardItem::Generator(board.generators[index].clone()),
                    List::Screen => panic!("a board has no screen list"),
                })
            }
            DocId::Footprint(_) => Item::Board(BoardItem::Footprint(self.footprint(doc).clone())),
            DocId::SymbolLib(_) => panic!("{}", NO_DESIGN_ITEMS),
        }
    }

    pub(super) fn seen(&self, doc: DocId, slot: Slot) -> super::commit::Seen<'_> {
        match doc {
            DocId::Screen(_) => super::commit::Seen::Sch(&self.screen(doc).items[slot.index]),
            DocId::Board => super::commit::Seen::Board(self.board_ref(slot)),
            DocId::Footprint(_) => super::commit::Seen::Board(BoardRef::Footprint(self.footprint(doc))),
            DocId::DrawingSheet | DocId::SymbolLib(_) => panic!("{doc:?} has no item slots"),
        }
    }

    pub(super) fn pad_boxes(&self, footprint: &Footprint, max_error: i32) -> Arc<Vec<crate::geom::box2::Box2I>> {
        let on_board = || self.board.as_ref().and_then(|(_, board)| board.footprints.iter().find(|shared| std::ptr::eq(&***shared, footprint)));
        self.pad_boxes_with(footprint, max_error, on_board)
    }

    pub(super) fn held_pad_boxes(&self, footprint: &Shared<Footprint>, max_error: i32) -> Arc<Vec<crate::geom::box2::Box2I>> {
        self.pad_boxes_with(footprint, max_error, || Some(footprint))
    }

    fn pad_boxes_with<'a>(&self, footprint: &Footprint, max_error: i32, shared: impl FnOnce() -> Option<&'a Shared<Footprint>>) -> Arc<Vec<crate::geom::box2::Box2I>> {
        let held = |boxes: &&PadBoxes| std::ptr::eq(boxes.0.as_ptr(), footprint) && boxes.1 == max_error;
        if let Some((_, _, boxes)) = self.pad_boxes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(held) {
            return boxes.clone();
        }
        let boxes = Arc::new(footprint.pads.iter().map(|pad| crate::pcb::item_bbox::pad_bbox(pad, max_error)).collect::<Vec<_>>());
        if let Some(shared) = shared() {
            self.keep_pad_boxes(shared, max_error, boxes.clone());
        }
        boxes
    }

    fn keep_pad_boxes(&self, footprint: &Shared<Footprint>, max_error: i32, boxes: Arc<Vec<crate::geom::box2::Box2I>>) {
        let footprint = Shared::downgrade(footprint);
        let mut kept = self.pad_boxes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.retain(|(held, error, _)| held.strong_count() > 0 && !(held.ptr_eq(&footprint) && *error == max_error));
        if kept.len() >= PAD_BOXES_KEPT {
            kept.remove(0);
        }
        kept.push((footprint, max_error, boxes));
    }

    fn keep_built_pad_boxes(&self, slot: Slot, built: Option<Vec<Option<crate::geom::box2::Box2I>>>) {
        let Some(built) = built else { return };
        let board = self.pcb();
        let footprint = &board.footprints[slot.index];
        let max_error = board.design.max_error;
        let boxes = footprint.pads.iter().zip(built).map(|(pad, bbox)| bbox.unwrap_or_else(|| crate::pcb::item_bbox::pad_bbox(pad, max_error))).collect();
        self.keep_pad_boxes(footprint, max_error, Arc::new(boxes));
    }

    pub(super) fn board_ref(&self, slot: Slot) -> BoardRef<'_> {
        let board = self.pcb();
        let index = slot.index;
        match slot.list {
            List::Footprints => BoardRef::Footprint(&board.footprints[index]),
            List::Drawings => BoardRef::Drawing(&board.drawings[index]),
            List::Tracks => BoardRef::Track(&board.tracks[index]),
            List::Zones => BoardRef::Zone(&board.zones[index]),
            List::Points => BoardRef::Point(&board.points[index]),
            List::Groups => BoardRef::Group(&board.groups[index]),
            List::Generators => BoardRef::Generator(&board.generators[index]),
            List::Screen => panic!("a board has no screen list"),
        }
    }

    pub fn end_slot(&self, doc: DocId, list: List) -> Slot {
        let index = match (doc, list) {
            (DocId::Screen(_), List::Screen) => self.screen(doc).items.len(),
            (DocId::Board, list) => {
                let board = self.pcb();
                match list {
                    List::Footprints => board.footprints.len(),
                    List::Drawings => board.drawings.len(),
                    List::Tracks => board.tracks.len(),
                    List::Zones => board.zones.len(),
                    List::Points => board.points.len(),
                    List::Groups => board.groups.len(),
                    List::Generators => board.generators.len(),
                    List::Screen => panic!("a board has no screen list"),
                }
            }
            (DocId::Screen(_), _) => panic!("a screen holds only schematic items"),
            (DocId::DrawingSheet, _) => panic!("a drawing sheet has no item slots"),
            (DocId::Footprint(index), List::Footprints) => usize::from(self.library_footprints[index].footprint.is_some()),
            (DocId::Footprint(_), _) => panic!("a library footprint document holds only its footprint"),
            (DocId::SymbolLib(_), _) => panic!("{}", NO_DESIGN_ITEMS),
        };
        Slot { list, index }
    }

    pub(super) fn live(&mut self) -> Option<(&mut ConnectivityData, &Board)> {
        self.connectivity.as_mut().map(LiveConnectivity::get_mut).zip(self.board.as_ref().map(|(_, board)| &**board))
    }

    pub fn connectivity(&self) -> Option<&ConnectivityData> {
        self.connectivity.as_ref().map(LiveConnectivity::get)
    }

    pub fn connectivity_within(&self, budget: std::time::Duration) -> Option<&ConnectivityData> {
        self.connectivity.as_ref().and_then(|connectivity| connectivity.within(budget))
    }

    pub(super) fn board_and_connectivity_mut(&mut self) -> Option<(&mut Board, &mut ConnectivityData)> {
        self.uuid_index_mut().drop_board();
        let connectivity = self.connectivity.as_mut().map(LiveConnectivity::get_mut);
        if let Some(data) = connectivity {
            data.algo.unsettle();
        }
        self.board.as_mut().map(|(_, board)| std::sync::Arc::make_mut(board)).zip(self.connectivity.as_mut().map(LiveConnectivity::get_mut))
    }

    pub(super) fn recalculate_board(&mut self) -> Option<Vec<(ItemRef, i32)>> {
        self.recalculate_ratsnest(self.keep_nets_on_commit || self.holds_nets)
    }

    pub(super) fn recalculate_every_net(&mut self) -> Option<Vec<(ItemRef, i32)>> {
        self.connectivity.as_mut()?.get_mut().algo.unsettle_every_net();
        self.recalculate_board()
    }

    pub(super) fn refresh_board(&mut self) {
        self.recalculate_ratsnest(true);
    }

    fn recalculate_ratsnest(&mut self, keep_nets: bool) -> Option<Vec<(ItemRef, i32)>> {
        let later = self.ratsnest_later;
        let (live, (_, board)) = self.connectivity.as_mut().zip(self.board.as_mut())?;
        let data = live.get_mut();
        data.algo.keep_nets = keep_nets;
        let stale = if later {
            Some(data.propagate_nets_before_ratsnest(Arc::make_mut(board)))
        } else {
            data.recalculate_ratsnest(Arc::make_mut(board));
            None
        };
        data.algo.keep_nets = false;
        let changes = std::mem::take(&mut data.algo.net_changes);
        if let Some(stale) = stale {
            live.rebuild_ratsnest_later(board.clone(), stale);
        }
        Some(changes)
    }

    pub(super) fn insert(&mut self, doc: DocId, index: usize, item: Held) {
        match (doc, item) {
            (DocId::Board, Held::Footprint(footprint)) => {
                self.pcb_items_mut().footprints.insert(index, footprint);
                self.board_listed(Slot { list: List::Footprints, index });
            }
            (doc, held) => self.insert_item(doc, index, held.into_item()),
        }
    }

    fn insert_item(&mut self, doc: DocId, index: usize, item: Item) {
        let list = item.list();
        match (doc, item) {
            (DocId::Screen(_), Item::Sch(item)) => self.screen_mut(doc).items.insert(index, item),
            (DocId::Board, Item::Board(item)) => {
                let board = self.pcb_items_mut();
                match item {
                    BoardItem::Footprint(item) => board.footprints.insert(index, item.into()),
                    BoardItem::Drawing(item) => board.drawings.insert(index, item),
                    BoardItem::Track(item) => board.tracks.insert(index, item),
                    BoardItem::Zone(item) => board.zones.insert(index, item.into()),
                    BoardItem::Point(item) => board.points.insert(index, item),
                    BoardItem::Group(item) => board.groups.insert(index, item),
                    BoardItem::Generator(item) => board.generators.insert(index, item),
                }
                self.board_listed(Slot { list, index });
            }
            (DocId::Footprint(index), Item::Board(BoardItem::Footprint(footprint))) => {
                let entry = &mut self.library_footprints[index];
                assert!(entry.footprint.is_none(), "a library footprint document holds one footprint");
                entry.footprint = Some(footprint);
            }
            _ => panic!("an item goes into a document of its own format"),
        }
    }

    fn board_listed(&mut self, slot: Slot) {
        self.board_inserted(slot.list, slot.index);
        let len = self.end_slot(DocId::Board, slot.list).index;
        let built = self.live().and_then(|(data, board)| pcb_commit::inserted(data, board, slot, len));
        self.keep_built_pad_boxes(slot, built);
    }

    pub(super) fn take(&mut self, doc: DocId, slot: Slot) -> Held {
        let index = slot.index;
        match doc {
            DocId::Screen(_) => Held::Item(Item::Sch(self.screen_mut(doc).items.remove(index))),
            DocId::DrawingSheet => panic!("a drawing sheet has no item slots"),
            DocId::Board => {
                let len = self.end_slot(doc, slot.list).index;
                if let Some((data, board)) = self.live() {
                    pcb_commit::removing(data, board, slot, len);
                }
                let board = self.pcb_items_mut();
                let taken = match slot.list {
                    List::Footprints => Held::Footprint(board.footprints.remove(index)),
                    List::Drawings => Held::Item(Item::Board(BoardItem::Drawing(board.drawings.remove(index)))),
                    List::Tracks => Held::Item(Item::Board(BoardItem::Track(board.tracks.remove(index)))),
                    List::Zones => Held::Item(Item::Board(BoardItem::Zone(board.zones.remove(index).into_inner()))),
                    List::Points => Held::Item(Item::Board(BoardItem::Point(board.points.remove(index)))),
                    List::Groups => Held::Item(Item::Board(BoardItem::Group(board.groups.remove(index)))),
                    List::Generators => Held::Item(Item::Board(BoardItem::Generator(board.generators.remove(index)))),
                    List::Screen => panic!("a board has no screen list"),
                };
                self.board_taken(slot.list, index, &taken);
                taken
            }
            DocId::Footprint(index) => Held::Item(Item::Board(BoardItem::Footprint(
                self.library_footprints[index].footprint.take().expect("a library footprint document holds its footprint"),
            ))),
            DocId::SymbolLib(_) => panic!("{}", NO_DESIGN_ITEMS),
        }
    }

    pub fn item_count(&self, doc: DocId) -> usize {
        match doc {
            DocId::Screen(_) => self.screen(doc).items.len(),
            DocId::Board => self.board_items().count(),
            DocId::DrawingSheet => self.drawing_sheet_doc().state.sheet.items.len(),
            DocId::Footprint(_) => 1,
            DocId::SymbolLib(_) => 0,
        }
    }

    pub fn group_members(&self, doc: DocId, slot: Slot) -> Vec<Kiid> {
        self.get(doc, slot).members().cloned().unwrap_or_default()
    }

    pub fn parent_group(&self, doc: DocId, id: Kiid) -> Option<Kiid> {
        match doc {
            DocId::Screen(_) => self.screen(doc).items.iter().find_map(|item| match item {
                SchItem::Group(group) if group.members.contains(&id) => Some(group.uuid),
                _ => None,
            }),
            DocId::DrawingSheet => None,
            DocId::Board => {
                let board = self.pcb();
                let groups = board.groups.iter().map(|group| (group.uuid, &group.members));
                let generators = board.generators.iter().map(|generator| (generator.uuid, &generator.members));
                groups.chain(generators).find(|(_, members)| members.contains(&id)).map(|(uuid, _)| uuid)
            }
            DocId::Footprint(_) | DocId::SymbolLib(_) => None,
        }
    }

    pub fn offset(&self, doc: DocId, dx: i64, dy: i64) -> Result<V2, CommandError> {
        let unit = match doc {
            DocId::Screen(_) | DocId::SymbolLib(_) => 100,
            DocId::Board | DocId::Footprint(_) => 1,
            DocId::DrawingSheet => panic!("a drawing sheet offset is in millimetres"),
        };
        let convert = |value: i64, name: &str| {
            if value % unit != 0 {
                return Err(CommandError::argument(name, format!("a schematic offset is a multiple of {unit} nm")));
            }
            let converted = i32::try_from(value / unit).map_err(|_| CommandError::bad_argument(name, "the offset is too large"))?;
            if i64::from(converted).abs() > 2 * i64::from(crate::geom::COORD_LIMIT) {
                return Err(CommandError::bad_argument(name, "the offset is too large"));
            }
            Ok(converted)
        };
        Ok(V2::new(convert(dx, "dx")?, convert(dy, "dy")?))
    }

    pub fn reader_ids(&self, doc: DocId) -> BTreeSet<Kiid> {
        self.reader_ids_where(doc, |_| true)
    }

    pub(super) fn reader_ids_among(&self, doc: DocId, wanted: &[Kiid]) -> BTreeSet<Kiid> {
        if doc == DocId::Board {
            let top: Vec<bool> = wanted.iter().map(|&id| !self.indexed_slots(doc, id).is_empty()).collect();
            let mut index = self.uuid_index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let children = index.board_children.get_or_insert_with(|| board_children(self.pcb()));
            return wanted.iter().zip(top).filter(|(id, top)| *top || children.contains_key(id)).map(|(id, _)| *id).collect();
        }
        let wanted: std::collections::HashSet<Kiid> = wanted.iter().copied().collect();
        self.reader_ids_where(doc, |id| wanted.contains(id))
    }

    fn reader_ids_where(&self, doc: DocId, keep: impl Fn(&Kiid) -> bool) -> BTreeSet<Kiid> {
        match doc {
            DocId::Screen(_) => self.screen(doc).items.iter().flat_map(sch_item::reader_ids).filter(keep).collect(),
            DocId::Board => self.board_items().flat_map(|(_, item)| pcb_item::ids(item)).filter(keep).collect(),
            DocId::DrawingSheet => BTreeSet::new(),
            DocId::Footprint(index) => {
                self.library_footprints[index].footprint.iter().flat_map(|footprint| pcb_item::ids(BoardRef::Footprint(footprint))).filter(keep).collect()
            }
            DocId::SymbolLib(_) => self.lib(doc).symbols.iter().flat_map(|symbol| symbol.items.iter().map(LibItem::uuid)).filter(keep).collect(),
        }
    }

    pub fn net_class_names(&self) -> Vec<String> {
        match (&self.net_settings, &self.board) {
            (Some(settings), Some((_, board))) => crate::properties::net_class_names(&board.nets, settings),
            _ => Vec::new(),
        }
    }

    pub(super) fn push_screen(&mut self, screen: Screen) -> usize {
        let schematic = self.schematic_mut();
        schematic.screens.push(crate::sch::hierarchy::LoadedScreen { file: PathBuf::new(), screen: screen.into() });
        schematic.sheet_screens.push(Vec::new());
        schematic.screens.len() - 1
    }

    pub fn screen_settings(&self, index: usize) -> ScreenSettings {
        let screen = &self.schematic().screens[index].screen;
        ScreenSettings { page: screen.page.clone(), title_block: screen.title_block.clone(), root_page: screen.root_page.clone() }
    }

    pub fn nets(&self) -> &[String] {
        &self.pcb().nets
    }

    pub fn board_settings(&self) -> BoardSettings {
        BoardSettings::from(self.pcb())
    }

    pub(super) fn link_sheet(&mut self, doc: DocId, sheet: &Sheet) -> Result<(), CommandError> {
        let DocId::Screen(parent) = doc else { panic!("a sheet belongs to a screen") };
        let key = link(parent, sheet);
        if self.sheet_links.contains_key(&key) {
            return Ok(());
        }
        let schematic = self.schematic();
        let file = schematic.sheet_file(parent, sheet);
        let Some(child) = schematic.screens.iter().position(|loaded| loaded.file == file) else {
            return Err(CommandError::Refused(format!(
                "sheet file {} is not loaded; a sheet may only use a file of this schematic",
                file.display()
            )));
        };
        if child == parent || self.reachable(child, parent) {
            return Err(CommandError::Refused(format!("sheet file {} would make the hierarchy recursive", file.display())));
        }
        self.sheet_links.insert(key, child);
        Ok(())
    }

    fn reachable(&self, from: usize, to: usize) -> bool {
        let schematic = self.schematic();
        let mut pending = vec![from];
        let mut seen = BTreeSet::new();
        while let Some(screen) = pending.pop() {
            if screen == to {
                return true;
            }
            if seen.insert(screen) {
                pending.extend(schematic.sheet_screens[screen].iter().copied());
            }
        }
        false
    }

    pub(super) fn relink_sheets(&mut self) {
        if self.schematic.is_none() {
            return;
        }
        self.uuid_index_mut().drop_screens();
        let Some(schematic) = &mut self.schematic else { return };
        for (parent, loaded) in schematic.screens.iter().enumerate() {
            schematic.sheet_screens[parent] = loaded
                .screen
                .sheets()
                .map(|sheet| *self.sheet_links.get(&link(parent, sheet)).expect("every sheet in the design has a link"))
                .collect();
        }
        schematic.refresh_hierarchy();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenSettings {
    pub page: crate::drawing_sheet::PageInfo,
    pub title_block: crate::drawing_sheet::TitleBlock,
    pub root_page: Option<String>,
}

const FOOTPRINT_SLOT: Slot = Slot { list: List::Footprints, index: 0 };

fn link(parent: usize, sheet: &Sheet) -> SheetLink {
    SheetLink { parent, uuid: sheet.uuid, file_name: sheet.file_name().to_string() }
}

const NO_DESIGN_ITEMS: &str = "a symbol library holds library symbols, which commit through their own pickers";

pub(crate) fn read_library(path: &Path) -> Result<SymbolLib, CommandError> {
    let refused = |message: String| CommandError::Refused(format!("symbol library {}: {message}", path.display()));
    if path.extension().and_then(|extension| extension.to_str()) != Some("kicad_sym") {
        return Err(refused("only a .kicad_sym library can be edited; save a legacy library as a new one".to_string()));
    }
    let source = std::fs::read_to_string(path).map_err(|error| refused(error.to_string()))?;
    let mut lib = crate::sch::parse_symbol_lib(&source).map_err(|error| refused(error.to_string()))?;
    lib.symbols.iter_mut().for_each(identify_items);
    Ok(lib)
}

pub(crate) fn identify_items(symbol: &mut LibSymbol) {
    for (index, item) in symbol.items.iter_mut().enumerate() {
        item.set_uuid(stable_id(&symbol.name, index));
    }
}

fn stable_id(name: &str, index: usize) -> Kiid {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let half = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (name, index, salt).hash(&mut hasher);
        hasher.finish().to_be_bytes()
    };
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&half(0));
    bytes[8..].copy_from_slice(&half(1));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Kiid(bytes)
}

#[cfg(test)]
#[path = "design_tests.rs"]
mod tests;


impl From<&Board> for BoardSettings {
    fn from(board: &Board) -> Self {
        BoardSettings {
            layers: board.layers.clone(),
            enabled_layers: board.enabled_layers,
            copper_layer_count: board.copper_layer_count,
            design: board.design.clone(),
            plot: board.plot_params.clone(),
            title_block: board.title_block.clone(),
            page: board.page.clone(),
            properties: board.properties.clone(),
        }
    }
}
