// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/board_plan.h and board_plan.cpp (BOARD_PLAN):
// the routing plan of a board, kept as JSON in <board>.kicad_plan.

mod audit;
mod hit;
mod json;
mod layer_text;
mod person;
mod progress;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::geom::V2;
use crate::pcb::board::Board;

pub use audit::{Audit, TrackSpace};
pub use hit::{Hit, NOTE_GLYPH_PIXELS, NOTE_HEIGHT, note_width};
pub use layer_text::{describe_layer, layer_chip};
pub use person::{DrawnGroup, Ids};
pub use progress::{ItemProgress, Progress, marker_counts};

pub const FORMAT: i64 = 1;
const HISTORY_CAPACITY: usize = 500;
const NM_PER_MM: f64 = 1e6;
pub const PERSON: &str = "person";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Proposed,
    Approved,
    Rejected,
    Routing,
    Routed,
    Verified,
    Failed,
}

pub const ZONE_PREFIX: &str = "plan:";

pub fn poured_planes(board: &Board) -> BTreeSet<String> {
    board.zones.iter().filter_map(|zone| zone.name.strip_prefix(ZONE_PREFIX)).map(str::to_owned).collect()
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Proposed => "proposed",
            Status::Approved => "approved",
            Status::Rejected => "rejected",
            Status::Routing => "routing",
            Status::Routed => "routed",
            Status::Verified => "verified",
            Status::Failed => "failed",
        }
    }

    pub fn from_name(name: &str) -> Result<Status, String> {
        Ok(match name {
            "" | "proposed" => Status::Proposed,
            "approved" => Status::Approved,
            "rejected" => Status::Rejected,
            "routing" => Status::Routing,
            "routed" => Status::Routed,
            "verified" => Status::Verified,
            "failed" => Status::Failed,
            _ => return Err(format!("unknown status '{name}'")),
        })
    }

    pub fn is_to_route(self) -> bool {
        matches!(self, Status::Approved | Status::Routing)
    }

    fn judgeable(self) -> bool {
        matches!(self, Status::Proposed | Status::Approved | Status::Rejected)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub layer: String,
    pub role: String,
    pub status: Status,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub color: String,
    pub nets: Vec<String>,
    pub diff_pairs: Vec<(String, String)>,
    pub netclass: String,
    pub max_skew: f64,
    pub max_length: f64,
    pub status: Status,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Escape {
    pub at: V2,
    pub reference: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Corridor {
    pub id: String,
    pub group: String,
    pub layer: String,
    pub order: i32,
    pub path: Vec<V2>,
    pub width: i32,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub vias: Vec<V2>,
    pub escapes: Vec<Escape>,
    pub status: Status,
    pub locked: bool,
    pub author: String,
    pub notes: Vec<String>,
    pub routed: i32,
    pub total: i32,
    pub failed: i32,
    pub edited: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub id: String,
    pub net: String,
    pub layer: String,
    pub color: String,
    pub outline: Vec<Vec<V2>>,
    pub priority: i32,
    pub reference: String,
    pub status: Status,
    pub locked: bool,
    pub edited: bool,
    pub author: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub id: String,
    pub layer: String,
    pub path: Vec<V2>,
    pub gap: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: String,
    pub at: V2,
    pub layer: String,
    pub text: String,
    pub author: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub reference: String,
    pub author: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct History {
    pub revision: u64,
    pub actor: String,
    pub op: String,
    pub items: Vec<String>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardPlan {
    pub format: i64,
    pub revision: u64,
    pub board: String,
    pub layers: Vec<Layer>,
    pub groups: Vec<Group>,
    pub corridors: Vec<Corridor>,
    pub planes: Vec<Plane>,
    pub splits: Vec<Split>,
    pub notes: Vec<Note>,
    pub constraints: Vec<Constraint>,
    pub history: Vec<History>,
    pub load_error: String,
}

impl Default for BoardPlan {
    fn default() -> BoardPlan {
        BoardPlan {
            format: FORMAT,
            revision: 0,
            board: String::new(),
            layers: Vec::new(),
            groups: Vec::new(),
            corridors: Vec::new(),
            planes: Vec::new(),
            splits: Vec::new(),
            notes: Vec::new(),
            constraints: Vec::new(),
            history: Vec::new(),
            load_error: String::new(),
        }
    }
}

fn now_iso() -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    crate::vcs::history::format_iso_combined(since.as_secs() as i64) + "Z"
}

impl BoardPlan {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
            && self.groups.is_empty()
            && self.corridors.is_empty()
            && self.planes.is_empty()
            && self.splits.is_empty()
            && self.notes.is_empty()
            && self.constraints.is_empty()
    }

    pub fn path_for(board_file: &Path) -> PathBuf {
        board_file.with_extension("kicad_plan")
    }

    pub fn load_for(board_file: &Path) -> BoardPlan {
        let path = BoardPlan::path_for(board_file);
        if board_file.as_os_str().is_empty() || !path.is_file() {
            return BoardPlan::default();
        }
        match std::fs::read(&path) {
            Ok(bytes) => BoardPlan::from_bytes(&bytes),
            Err(_) => BoardPlan { load_error: format!("cannot read {}", path.display()), ..BoardPlan::default() },
        }
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> BoardPlan {
        let parsed = serde_json::from_slice::<Value>(bytes).map_err(|error| error.to_string()).and_then(|value| BoardPlan::from_json(&value));
        parsed.unwrap_or_else(|load_error| BoardPlan { load_error, ..BoardPlan::default() })
    }

    pub fn text_for(&self, board_file: &Path) -> std::io::Result<Option<(PathBuf, String)>> {
        let path = BoardPlan::path_for(board_file);
        if !self.load_error.is_empty() || board_file.as_os_str().is_empty() || (self.is_empty() && !path.is_file()) {
            return Ok(None);
        }
        let board = board_file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let text = serde_json::to_string_pretty(&BoardPlan { board, ..self.clone() }.to_json()).map_err(std::io::Error::other)? + "\n";
        Ok(Some((path, text)))
    }

    pub fn save_for(&self, board_file: &Path) -> std::io::Result<Option<PathBuf>> {
        let Some((path, text)) = self.text_for(board_file)? else { return Ok(None) };
        crate::atomic_file::write(&path, text.as_bytes())?;
        Ok(Some(path))
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn corridor(&self, id: &str) -> Option<&Corridor> {
        self.corridors.iter().find(|corridor| corridor.id == id)
    }

    pub fn plane(&self, id: &str) -> Option<&Plane> {
        self.planes.iter().find(|plane| plane.id == id)
    }

    pub fn new_id(&self, prefix: &str) -> String {
        self.new_id_beside(prefix, &BTreeSet::new())
    }

    pub fn new_id_beside(&self, prefix: &str, taken: &BTreeSet<String>) -> String {
        let used: BTreeSet<&str> = (self.groups.iter().map(|x| &x.id))
            .chain(self.corridors.iter().map(|x| &x.id))
            .chain(self.planes.iter().map(|x| &x.id))
            .chain(self.splits.iter().map(|x| &x.id))
            .chain(self.notes.iter().map(|x| &x.id))
            .chain(self.constraints.iter().map(|x| &x.id))
            .chain(self.history.iter().flat_map(|entry| &entry.items))
            .chain(taken)
            .map(String::as_str)
            .collect();
        (1..).map(|n| format!("{prefix}-{n}")).find(|id| !used.contains(id.as_str())).expect("the ids never run out")
    }

    pub fn following(mut self, current: &BoardPlan, actor: &str, op: &str, items: Vec<String>) -> Option<BoardPlan> {
        self.history.clone_from(&current.history);
        self.revision = current.revision;
        self.load_error.clone_from(&current.load_error);
        if self == *current {
            return None;
        }
        self.note(actor, op, items);
        Some(self)
    }

    pub fn note(&mut self, actor: &str, op: &str, items: Vec<String>) {
        self.revision += 1;
        let actor = if actor.is_empty() { PERSON } else { actor }.to_owned();
        self.history.push(History { revision: self.revision, actor, op: op.to_owned(), items, at: now_iso() });
        let over = self.history.len().saturating_sub(HISTORY_CAPACITY);
        self.history.drain(..over);
    }

    pub fn layer_status(&self, layer: &str) -> Status {
        self.layers.iter().find(|entry| entry.layer == layer).map_or(Status::Proposed, |entry| entry.status)
    }

    pub fn corridor_approved(&self, corridor: &Corridor) -> bool {
        let group_allowed = self.group(&corridor.group).is_none_or(|group| group.status != Status::Rejected);
        corridor.status.is_to_route() && group_allowed && self.layer_status(&corridor.layer) != Status::Rejected
    }

    pub fn plane_approved(&self, plane: &Plane) -> bool {
        plane.status.is_to_route() && self.layer_status(&plane.layer) != Status::Rejected
    }

    pub fn stop_routing(&mut self) {
        let corridors = self.corridors.iter_mut().map(|corridor| &mut corridor.status);
        for status in corridors.chain(self.planes.iter_mut().map(|plane| &mut plane.status)).filter(|status| status.is_to_route()) {
            *status = Status::Proposed;
        }
    }

    pub fn set_layer_status(&mut self, layer: &str, status: Status) {
        match self.layers.iter_mut().find(|entry| entry.layer == layer) {
            Some(entry) => entry.status = status,
            None => self.layers.push(Layer { layer: layer.to_owned(), role: "signal".to_owned(), status, note: String::new() }),
        }
        for corridor in self.corridors.iter_mut().filter(|item| item.layer == layer && item.status.judgeable()) {
            corridor.status = status;
        }
        for plane in self.planes.iter_mut().filter(|item| item.layer == layer && item.status.judgeable()) {
            plane.status = status;
        }
    }

    pub fn set_item_status(&mut self, id: &str, status: Status) -> bool {
        if let Some(corridor) = self.corridors.iter_mut().find(|item| item.id == id) {
            corridor.status = status;
        } else if let Some(plane) = self.planes.iter_mut().find(|item| item.id == id) {
            plane.status = status;
        } else {
            return false;
        }
        true
    }

    pub fn person_changed_since(&self, id: &str, base: u64) -> bool {
        self.history.iter().any(|entry| entry.revision > base && entry.actor == PERSON && entry.items.iter().any(|item| item == id))
    }
}
