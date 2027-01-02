pub mod budget;
pub mod changes;
mod check;
mod diff;
mod edit;
mod error;
mod find;
mod find_sch;
mod geometry;
mod grid;
mod handles;
mod library;
mod pick;
mod measure;
mod names;
mod narrow;
mod reference;
pub(crate) mod region;
mod saved;
mod spatial;
mod stale;
pub mod review;
mod scene;
mod sought;
mod summary;
#[cfg(test)]
pub(crate) mod tests;
pub mod toon;
mod units;

use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::core::{Applied, Author, Call, Engine, RevisionCache};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::expr::item::ItemId;
use crate::sch::connectivity::xref::PinNets;

pub use diff::{Compared, DiffPicture, DiffReport, DocumentDiff, diff_fault, diff_targets};
pub use saved::{CheckedSave, SaveArgs};
pub use grid::Grid;
pub use stale::{Moved, Since, changes_since};
pub use spatial::{PartBox, Spatial, SpatialArgs};
pub use check::{Measurement, CheckArgs, CheckCoverage, CheckJob, Checked, DEFAULT_PER_RULE, Parity, Report, library_line, RuleGroup, Scope, Spot, Spotted, Totals, Violation, about_libraries, rule_hint};
pub use edit::{Changed, Edited, LISTED_CHANGES, Unrouted, answer, batch_error, named, net_warnings, touched_box, undo, undo_run, undone};
pub use error::{AxError, Detail, Effects, Fault, Reason, Touch};
pub use find::{Around, Cell, DEFAULT_LIMIT, DEFAULT_RADIUS_MM, Found, Glob, Kind, Place, Query, Row};
pub use handles::handle;
pub use library::{Alternative, FootprintCard, Hit, LibHits, LibList, LibRow, ModelRow, LibPadRow, Pick, PinRow, SymbolCard, find_cards, find_cards_in, footprint_card, libraries_list, libraries_page, symbol_card, symbol_card_from};
pub(crate) use library::pin_side;
pub use pick::pick;
pub use measure::{Coverage, Gap, Named, Neck, TrackWidths};
pub use names::{Names, SymbolAt, id_of, pad_label};
pub use reference::{arg as argument_doc, Doc, DocArg, Need, OperationGuide, SearchIndex, engine_docs, external_operation, merged, needs, needs_plan, operation_guide, recipe_for, runs_outside, script_refusal, search, stages_files, unknown_name};
pub use review::{Evidence, Finding, Review, ReviewArgs, RubricRow, Severity};
pub use units::facade_lengths;
pub use summary::{BoardFacts, Inspected, Intent, ItemFacts, NetFacts, PadFacts, PadRow, PartFacts, SchematicFacts, SheetRow, Status, Summary, SymbolFacts};

#[derive(Debug, Default)]
pub struct Cache(Arc<Slots>);

#[derive(Debug, Default)]
struct Slots {
    names: RevisionCache<Names>,
    handles: RevisionCache<handles::HandleIndex>,
    pin_nets: RevisionCache<PinNets>,
    committed: Verdicts,
    drafted: Verdicts,
    scenes: scene::Scenes,
    ahead: Mutex<Vec<check::Ahead>>,
    saved: Mutex<Option<Arc<saved::Kept>>>,
    held: Mutex<Option<saved::Held>>,
    live: check::LiveBase,
}

#[derive(Debug, Default)]
struct Verdicts {
    drc: RevisionCache<Totals>,
    erc: RevisionCache<Totals>,
    last_drc: Mutex<Option<Arc<Report>>>,
    last_erc: Mutex<Option<Arc<Report>>>,
}

impl Verdicts {
    fn last_of(&self, check: Checked) -> &Mutex<Option<Arc<Report>>> {
        match check {
            Checked::Drc => &self.last_drc,
            Checked::Erc => &self.last_erc,
        }
    }
}

impl Slots {
    fn verdicts(&self, drafting: bool) -> &Verdicts {
        if drafting { &self.drafted } else { &self.committed }
    }

    fn held<T>(&self, drafting: bool, read: impl Fn(&Verdicts) -> Option<T>) -> Option<T> {
        read(self.verdicts(drafting)).or_else(|| read(self.verdicts(!drafting)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub tool: &'static str,
    pub why: &'static str,
    pub args: Vec<(&'static str, Value)>,
}

impl Hint {
    pub fn new(tool: &'static str, why: &'static str) -> Hint {
        Hint { tool, why, args: Vec::new() }
    }

    pub fn arg(mut self, name: &'static str, value: impl Into<Value>) -> Hint {
        self.args.push((name, value.into()));
        self
    }
}

pub struct Ax<'e> {
    engine: &'e Engine,
    names: Arc<Names>,
}

impl Engine {
    pub fn ax(&self) -> Ax<'_> {
        Ax { engine: self, names: self.ax_cache.0.names.get(self.revision(), || Names::build(self)) }
    }

    fn ax_cache(&self) -> &Slots {
        &self.ax_cache.0
    }
}

impl<'e> Ax<'e> {
    pub fn names(&self) -> &Names {
        &self.names
    }

    pub fn summary(&self) -> Summary {
        summary::summary(self.engine, &self.names)
    }

    pub fn inspect(&self, name: &str) -> Result<(Inspected, Vec<Hint>), AxError> {
        summary::inspect(self.engine, &self.names, name)
    }

    pub fn find(&self, query: &Query) -> Result<Found, AxError> {
        find::find(self.engine, &self.names, query)
    }

    pub fn id_named(&self, name: &str) -> Result<Kiid, AxError> {
        let name = name.trim();
        if let Some(uuid) = handles::lookup(self.engine, name)?.or_else(|| id_of(name)).or_else(|| Kiid::parse(name).filter(|_| name.len() == 36)) {
            return Ok(uuid);
        }
        match self.board_items_named(name)?.first() {
            Some(&item) => self.engine.design().board.as_ref().map(|(_, board)| item.uuid(board)).ok_or_else(AxError::no_board),
            None => Err(self.names.unknown(name)),
        }
    }

    pub fn row_of(&self, uuid: Kiid) -> Result<Option<(Kind, Row)>, AxError> {
        find::row_of(self.engine, &self.names, uuid)
    }

    pub fn near(&self, place: &Place, radius_mm: f64, limit: usize) -> Result<Around, AxError> {
        find::near(self.engine, &self.names, place, radius_mm, limit)
    }

    pub fn review(&self, args: &ReviewArgs) -> Result<Review, AxError> {
        review::review(self.engine, &self.names, args)
    }

    pub fn resolve(&self, calls: &[Call]) -> Result<Vec<Call>, AxError> {
        edit::resolve(self.engine, &self.names, calls)
    }

    pub fn resolve_query(&self, name: &str, args: &Value) -> Result<Value, AxError> {
        edit::resolve_query(self.engine, &self.names, name, args)
    }

    fn board(&self) -> Result<&'e Board, AxError> {
        self.engine.design().board.as_ref().map(|(_, board)| &**board).ok_or_else(AxError::no_board)
    }

    pub fn place_box(&self, place: &Place) -> Result<Box2I, AxError> {
        Ok(find::target(self.engine, self.board()?, &self.names, place)?.hull())
    }

    pub fn net_box(&self, net: &str) -> Result<Box2I, AxError> {
        find::net_box(self.board()?, &self.names, net)
    }

    pub fn item_box(&self, item: ItemId) -> Option<Box2I> {
        let board = self.board().ok()?;
        match item {
            ItemId::Zone(index) => Some(zone_bbox(&board.zones[index as usize])),
            item => self.names.item_box(board, item),
        }
    }

    pub fn outline(&self) -> Option<Box2I> {
        self.engine.design().board.as_ref().and_then(|(_, board)| summary::outline(board))
    }

    pub fn board_items_named(&self, name: &str) -> Result<Vec<ItemId>, AxError> {
        let board = self.board()?;
        let name = &*self.names.dotted(name);
        if self.names.is_part(name) {
            return Ok(vec![ItemId::Footprint(self.names.part(name)?)]);
        }
        if let Some(uuid) = handles::lookup(self.engine, name)?.or_else(|| id_of(name)) {
            return self.engine.board_item(&uuid).map(|item| vec![item]).ok_or_else(|| AxError::new(Fault::NotFound, Some(name), "no item of the board has this id", "find with fields [id] lists ids"));
        }
        if name.contains('.') && name.rsplit_once('.').is_some_and(|(reference, _)| self.names.is_part(reference)) {
            let (footprint, pads) = self.names.pads(board, name)?;
            return Ok(pads.into_iter().map(|pad| ItemId::Pad { footprint, pad }).collect());
        }
        Err(self.names.part(name).err().unwrap_or_else(|| self.names.unknown(name)))
    }
}

pub fn edit(engine: &mut Engine, calls: &[Call], preview: bool, author: Author) -> Result<Edited, AxError> {
    let names = engine.ax().names;
    edit::edit(engine, &names, calls, preview, author)
}

pub fn apply_resolved(engine: &mut Engine, resolved: Vec<Call>, author: Author) -> Result<(Edited, Applied), AxError> {
    edit::apply_resolved(engine, resolved, author)
}

pub fn mm(nm: i64) -> f64 {
    (nm as f64 / 100.0).round() / 10_000.0
}

pub fn sch_mm(iu: i64) -> f64 {
    iu as f64 / 10_000.0
}

pub fn nm(mm: f64) -> i32 {
    (mm * 1e6).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

pub fn nm_of(text: &str) -> Option<i64> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_alphabetic() && c != 'e' && c != 'E')?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
    let per_unit = match unit.trim() {
        "nm" => 1.0,
        "um" | "µm" => 1e3,
        "mm" => 1e6,
        "cm" => 1e7,
        "mil" | "mils" | "thou" => 25_400.0,
        "in" | "inch" => 25_400_000.0,
        _ => return None,
    };
    Some((number * per_unit).round() as i64)
}
