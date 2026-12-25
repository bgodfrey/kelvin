use std::path::PathBuf;

use crate::drawing_sheet::{PageInfo, TitleBlock};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::LayerDescr;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::Lset;
use crate::pcb::plot::PlotParams;
use crate::pcb::setup::DesignSettings;
use crate::pcb::shared::Shared;
use crate::project::drawing_sheet::DrawingSheet;
use crate::sch::screen::SchItem;
use crate::sch::SymbolLib;

use super::super::pcb_item::{self, BoardItem, BoardRef};
use super::super::sch_item;

#[derive(Debug, Clone, PartialEq)]
pub struct BoardSettings {
    pub layers: Vec<LayerDescr>,
    pub enabled_layers: Lset,
    pub copper_layer_count: i32,
    pub design: DesignSettings,
    pub plot: PlotParams,
    pub title_block: crate::drawing_sheet::TitleBlock,
    pub page: crate::drawing_sheet::PageInfo,
    pub properties: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocId {
    Screen(usize),
    Board,
    DrawingSheet,
    Footprint(usize),
    SymbolLib(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DsState {
    pub sheet: DrawingSheet,
    pub page: PageInfo,
    pub title_block: TitleBlock,
}

#[derive(Debug)]
pub struct DsDocument {
    pub path: PathBuf,
    pub state: DsState,
}

#[derive(Debug, Clone)]
pub struct LibraryFootprint {
    pub target: LibraryTarget,
    pub footprint: Option<Footprint>,
    pub on_disk: Option<(PathBuf, Footprint)>,
    pub board_origin: Option<BoardOrigin>,
}

#[derive(Debug, Clone)]
pub struct BoardOrigin {
    pub footprint: Kiid,
    pub uuids: Vec<(Kiid, Kiid)>,
}

impl LibraryFootprint {
    pub fn file(&self) -> PathBuf {
        self.target.dir.join(format!("{}.kicad_mod", self.target.name))
    }

    pub fn lib_id(&self) -> String {
        format!("{}:{}", self.target.nickname, self.target.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryTarget {
    pub nickname: String,
    pub name: String,
    pub dir: PathBuf,
    pub in_library: bool,
}

#[derive(Debug, Clone)]
pub struct LibraryDoc {
    pub nickname: String,
    pub file: PathBuf,
    pub lib: SymbolLib,
    pub table_row: Option<PathBuf>,
    pub schematic_symbol: Option<Kiid>,
}

pub const SCHEMATIC_COPY: &str = "Schematic Copy";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Screen,
    Footprints,
    Drawings,
    Tracks,
    Zones,
    Points,
    Groups,
    Generators,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub list: List,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Sch(SchItem),
    Board(BoardItem),
}

impl Item {
    pub fn uuid(&self) -> Kiid {
        match self {
            Item::Sch(item) => item.uuid(),
            Item::Board(item) => item.as_ref().uuid(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Item::Sch(item) => sch_item::kind(item),
            Item::Board(item) => item.as_ref().kind(),
        }
    }

    pub fn list(&self) -> List {
        match self {
            Item::Sch(_) => List::Screen,
            Item::Board(BoardItem::Footprint(_)) => List::Footprints,
            Item::Board(BoardItem::Drawing(_)) => List::Drawings,
            Item::Board(BoardItem::Track(_)) => List::Tracks,
            Item::Board(BoardItem::Zone(_)) => List::Zones,
            Item::Board(BoardItem::Point(_)) => List::Points,
            Item::Board(BoardItem::Group(_)) => List::Groups,
            Item::Board(BoardItem::Generator(_)) => List::Generators,
        }
    }

    pub fn move_by(&mut self, delta: V2) {
        match self {
            Item::Sch(item) => sch_item::move_item(item, delta),
            Item::Board(item) => pcb_item::move_item(item, delta),
        }
    }

    pub fn ids(&self) -> Vec<Kiid> {
        match self {
            Item::Sch(item) => sch_item::reader_ids(item),
            Item::Board(item) => pcb_item::ids(item.as_ref()),
        }
    }

    pub fn members(&self) -> Option<&Vec<Kiid>> {
        match self {
            Item::Sch(SchItem::Group(group)) => Some(&group.members),
            Item::Sch(_) => None,
            Item::Board(item) => item.members(),
        }
    }

    pub fn members_mut(&mut self) -> Option<&mut Vec<Kiid>> {
        match self {
            Item::Sch(SchItem::Group(group)) => Some(&mut group.members),
            Item::Sch(_) => None,
            Item::Board(item) => item.members_mut(),
        }
    }
}

#[derive(Debug)]
pub enum Held {
    Item(Item),
    Footprint(Shared<Footprint>),
}

impl Held {
    pub fn uuid(&self) -> Kiid {
        match self {
            Held::Item(item) => item.uuid(),
            Held::Footprint(footprint) => footprint.uuid,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Held::Item(item) => item.kind(),
            Held::Footprint(footprint) => BoardRef::Footprint(footprint).kind(),
        }
    }

    pub fn board_ref(&self) -> Option<BoardRef<'_>> {
        match self {
            Held::Item(Item::Board(item)) => Some(item.as_ref()),
            Held::Item(Item::Sch(_)) => None,
            Held::Footprint(footprint) => Some(BoardRef::Footprint(footprint)),
        }
    }

    pub fn into_item(self) -> Item {
        match self {
            Held::Item(item) => item,
            Held::Footprint(footprint) => Item::Board(BoardItem::Footprint(footprint.into_inner())),
        }
    }

    pub(super) fn into_board(self) -> BoardItem {
        match self.into_item() {
            Item::Board(item) => item,
            Item::Sch(_) => panic!("an item goes into a document of its own format"),
        }
    }

    pub(super) fn into_footprint(self) -> Shared<Footprint> {
        match self {
            Held::Footprint(footprint) => footprint,
            Held::Item(Item::Board(BoardItem::Footprint(footprint))) => footprint.into(),
            Held::Item(_) => panic!("a footprint slot holds a footprint"),
        }
    }
}
