use std::panic::AssertUnwindSafe;
use std::sync::{Arc, PoisonError};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;

use super::super::pcb_item::{self, BoardRef};
use super::types::{List, Slot};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SheetLink {
    pub(super) parent: usize,
    pub(super) uuid: Kiid,
    pub(super) file_name: String,
}

#[derive(Debug)]
pub(super) struct LiveConnectivity {
    ready: std::sync::OnceLock<ConnectivityData>,
    pub(super) computing: std::sync::Mutex<Option<std::thread::JoinHandle<ConnectivityData>>>,
}

impl LiveConnectivity {
    pub(super) fn new(data: ConnectivityData) -> LiveConnectivity {
        LiveConnectivity { ready: std::sync::OnceLock::from(data), computing: std::sync::Mutex::new(None) }
    }

    pub(super) fn get(&self) -> &ConnectivityData {
        self.ready.get_or_init(|| {
            let computing = self.computing.lock().unwrap_or_else(PoisonError::into_inner).take();
            computing.expect("connectivity is ready or computing").join().expect("a connectivity builds from its board")
        })
    }

    pub(super) fn within(&self, budget: std::time::Duration) -> Option<&ConnectivityData> {
        let until = std::time::Instant::now() + budget;
        let finished = || self.computing.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(std::thread::JoinHandle::is_finished);
        while self.ready.get().is_none() && !finished() {
            if std::time::Instant::now() >= until {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        Some(self.get())
    }

    pub(super) fn get_mut(&mut self) -> &mut ConnectivityData {
        self.get();
        self.ready.get_mut().expect("connectivity is ready")
    }

    pub(super) fn rebuild_ratsnest_later(&mut self, board: Arc<Board>, stale: crate::pcb::connectivity::StaleNetRefs) {
        self.compute_later(board, move |mut data, board| {
            let mut shared = crate::pcb::connectivity::algo::ReadOnly { board, wrote: false };
            data.rebuild_ratsnest_after(stale, &mut shared);
            assert!(!shared.wrote, "the ratsnest rebuild after the net propagation writes no net");
            data
        });
    }

    pub(super) fn compute_later(&mut self, board: Arc<Board>, rebuild: impl FnOnce(ConnectivityData, &Board) -> ConnectivityData + Send + 'static) {
        self.get();
        let data = self.ready.take().expect("connectivity is ready");
        let source = board.clone();
        let computing = std::thread::Builder::new().name("kelvin-ratsnest".into()).spawn(move || {
            crate::trace::mark("ratsnest thread: start");
            let done = ratsnest_pool().install(|| {
                std::panic::catch_unwind(AssertUnwindSafe(|| rebuild(data, &source))).unwrap_or_else(|_| {
                    eprintln!("kelvin: the ratsnest rebuild panicked; building the connectivity again from the board");
                    connectivity_from_board(&source)
                })
            });
            crate::trace::mark("ratsnest thread: done");
            done
        });
        match computing {
            Ok(computing) => *self.computing.get_mut().unwrap_or_else(PoisonError::into_inner) = Some(computing),
            Err(error) => {
                eprintln!("kelvin: the ratsnest thread did not start ({error}); building the connectivity now");
                self.ready = std::sync::OnceLock::from(ratsnest_pool().install(|| connectivity_from_board(&board)));
            }
        }
    }
}

fn connectivity_from_board(board: &Board) -> ConnectivityData {
    let mut shared = crate::pcb::connectivity::algo::ReadOnly { board, wrote: false };
    let (mut data, stale) = ConnectivityData::build_before_ratsnest(&mut shared);
    data.rebuild_ratsnest_after(stale, &mut shared);
    data.algo.net_changes.clear();
    data
}

fn ratsnest_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().thread_name(|index| format!("kelvin-ratsnest-{index}")).build().expect("the ratsnest thread pool starts"))
}

pub(crate) fn board_connectivity(board: &mut Arc<Board>) -> (ConnectivityData, crate::pcb::connectivity::StaleNetRefs) {
    if let Some(board) = Arc::get_mut(board) {
        return ConnectivityData::build_before_ratsnest(board);
    }
    let mut shared = crate::pcb::connectivity::algo::ReadOnly { board: &**board, wrote: false };
    let built = ConnectivityData::build_before_ratsnest(&mut shared);
    crate::trace::mark("board_connectivity: built read-only");
    match shared.wrote {
        false => built,
        true => ConnectivityData::build_before_ratsnest(Arc::make_mut(board)),
    }
}

pub(super) type UuidSlots = std::collections::HashMap<Kiid, Vec<Slot>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Holders {
    pub(super) count: u32,
    pub(super) only: Option<Kiid>,
}

pub(crate) type BoardChildren = rustc_hash::FxHashMap<Kiid, Holders>;

pub(crate) fn board_children(board: &Board) -> BoardChildren {
    let mut children = BoardChildren::default();
    let parents = board.footprints.iter().map(|footprint| BoardRef::Footprint(footprint)).chain(board.drawings.iter().map(BoardRef::Drawing));
    for parent in parents {
        pcb_item::each_child_id(parent, |child| hold_child(&mut children, child, parent.uuid()));
    }
    children
}

pub(super) fn hold_child(children: &mut BoardChildren, child: Kiid, parent: Kiid) {
    let holders = children.entry(child).or_default();
    holders.count += 1;
    holders.only = (holders.count == 1).then_some(parent);
}

pub(super) fn forget_child(children: &mut BoardChildren, child: Kiid) {
    let holders = children.get_mut(&child).expect("an indexed child id is counted");
    holders.count -= 1;
    if holders.count == 0 {
        children.remove(&child);
    }
}

#[derive(Debug, Default)]
pub(super) struct UuidIndex {
    pub(super) board: Option<BoardSlots>,
    pub(super) board_children: Option<BoardChildren>,
    pub(super) screens: std::collections::HashMap<usize, UuidSlots>,
    pub(super) screen_children: std::collections::HashMap<usize, rustc_hash::FxHashMap<Kiid, Kiid>>,
}

impl UuidIndex {
    pub(super) fn drop_board(&mut self) {
        self.board = None;
        self.board_children = None;
    }

    pub(super) fn drop_screens(&mut self) {
        self.screens.clear();
        self.screen_children.clear();
    }
}

const SHIFTS_KEPT: usize = 32;

#[derive(Debug, Default)]
pub(super) struct BoardSlots {
    pub(super) slots: std::collections::HashMap<Kiid, Vec<(Slot, usize)>>,
    shifts: Vec<(List, usize, bool)>,
}

impl BoardSlots {
    fn resolved(&self, (mut slot, since): (Slot, usize)) -> Slot {
        for &(list, from, grows) in &self.shifts[since..] {
            if slot.list == list && slot.index >= from {
                slot.index = if grows { slot.index + 1 } else { slot.index - 1 };
            }
        }
        slot
    }

    pub(super) fn get(&self, id: Kiid) -> Vec<Slot> {
        self.slots.get(&id).map_or_else(Vec::new, |held| held.iter().map(|&entry| self.resolved(entry)).collect())
    }

    pub(super) fn add(&mut self, id: Kiid, slot: Slot) {
        let now = self.shifts.len();
        let resolved: Vec<Slot> = self.get(id);
        let at = resolved.partition_point(|held| scan_rank(held) < scan_rank(&slot));
        let entry = self.slots.entry(id).or_default();
        *entry = resolved.into_iter().map(|held| (held, now)).collect();
        entry.insert(at, (slot, now));
    }

    pub(super) fn drop(&mut self, id: Kiid, slot: Slot) {
        let now = self.shifts.len();
        let kept: Vec<(Slot, usize)> = self.get(id).into_iter().filter(|held| *held != slot).map(|held| (held, now)).collect();
        assert!(self.slots.contains_key(&id), "an indexed item has its slot in the index");
        if kept.is_empty() {
            self.slots.remove(&id);
        } else {
            self.slots.insert(id, kept);
        }
    }

    pub(super) fn shift(&mut self, list: List, from: usize, grows: bool) {
        self.shifts.push((list, from, grows));
        if self.shifts.len() < SHIFTS_KEPT {
            return;
        }
        let shifts = std::mem::take(&mut self.shifts);
        let resolve = |(mut slot, since): (Slot, usize)| {
            for &(list, from, grows) in &shifts[since..] {
                if slot.list == list && slot.index >= from {
                    slot.index = if grows { slot.index + 1 } else { slot.index - 1 };
                }
            }
            (slot, 0)
        };
        for held in self.slots.values_mut() {
            for entry in held.iter_mut() {
                *entry = resolve(*entry);
            }
        }
    }
}

fn scan_rank(slot: &Slot) -> (u8, usize) {
    let list = match slot.list {
        List::Screen => 0,
        List::Footprints => 1,
        List::Drawings => 2,
        List::Tracks => 3,
        List::Zones => 4,
        List::Points => 5,
        List::Groups => 6,
        List::Generators => 7,
    };
    (list, slot.index)
}
