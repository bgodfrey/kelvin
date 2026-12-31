use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::{CommandError, ReadScope, pcb_item::BoardRef};
use crate::{
    geom::V2,
    kiid::Kiid,
    pcb::{item::Drawing, shape::ShapeType},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
mod storage;
mod height;
pub(super) use height::SET_HEIGHT;
pub use height::HeightLimit;
pub(crate) use storage::{autosave, recovery_bytes, restore};
pub(super) use storage::{load, save};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
    Direct,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lock {
    #[serde(deserialize_with = "uuid")]
    first: Kiid,
    #[serde(deserialize_with = "uuid")]
    second: Kiid,
    axis: Axis,
    distance: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Distance {
    Lock(Lock),
    Height(HeightLimit),
}

impl Distance {
    fn lock(&self) -> Option<&Lock> {
        match self {
            Self::Lock(d) => Some(d),
            Self::Height(_) => None,
        }
    }
}

fn uuid<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Kiid, D::Error> {
    Kiid::parse(&String::deserialize(d)?)
        .ok_or_else(|| serde::de::Error::custom("invalid board UUID"))
}

const FIRST: ArgDef = ArgDef::new("first", ArgKind::Id, "Fixed board item UUID.").required();
const SECOND: ArgDef = ArgDef::new(
    "second",
    ArgKind::Id,
    "Moving board item UUID. A pad moves its footprint.",
)
.required();
const AXIS: ArgDef = ArgDef::new("axis", ArgKind::Text, "Measurement direction.")
    .values(&["x", "y", "direct"])
    .required();

pub(super) const SET: CommandDef = CommandDef {
    name: "board.set_distance",
    title: "Lock a distance",
    description: "Move the second item and hold the distance between footprint origins, pad or via centres, or line midpoints. Direct distances round to the nearest nanometre.",
    effects: &[],
    kicad_actions: &[],
    args: &[
        FIRST,
        SECOND,
        AXIS,
        ArgDef::new(
            "distance",
            ArgKind::Length,
            "Nonnegative distance in nanometres.",
        )
        .required(),
    ],
    run: |commit, args| edit(commit, args, Some(args.length("distance"))),
};
pub(super) const RELEASE: CommandDef = CommandDef {
    name: "board.release_distance",
    title: "Release a distance",
    description: "Remove the lock on this pair and axis without moving either item.",
    effects: &[],
    kicad_actions: &[],
    args: &[FIRST, SECOND, AXIS],
    run: |commit, args| edit(commit, args, None),
};
pub(super) const LIST: QueryDef = QueryDef {
    name: "board.distances",
    title: "List locked distances",
    description: "Return each locked pair, axis and distance in nanometres.",
    effects: &[],
    scope: ReadScope::Board,
    args: &[],
    run: |engine, _| Ok(serde_json::json!(engine.design().distances.iter().filter_map(Distance::lock).collect::<Vec<_>>())),
};

fn anchor(design: &Design, id: Kiid) -> Result<V2, CommandError> {
    match design.top_item(id) {
        Some(BoardRef::Drawing(Drawing::Shape(s))) if s.base.shape == ShapeType::Segment => {
            Ok(s.base.shape_center(design.pcb().design.max_error))
        }
        Some(BoardRef::Footprint(_) | BoardRef::Track(crate::pcb::track::BoardTrack::Via(_))) => {
            super::pcb_swap::position(design, id)
        }
        None if super::pcb_item::pad_owner(design, id).is_some() => {
            super::pcb_position_relative::selection_anchor(design, &[id])
        }
        None => Err(CommandError::UnknownItem(id)),
        _ => Err(CommandError::Refused(format!(
            "{id} has no supported distance anchor"
        ))),
    }
}

impl Design {
    pub fn distance_anchor_at(&self, point: V2) -> Result<(Kiid, String), String> {
        let (_, board) = self.board.as_ref().ok_or("Open a board first.")?;
        let mut found = None;
        let ambiguous = "Several distance anchors share this point.";
        for (_, item) in self.board_items() {
            let hit = match item {
                BoardRef::Footprint(fp) => {
                    let mut pads = fp.pads.iter().filter(|pad| pad.pos == point);
                    if let Some(pad) = pads.next() {
                        if pads.next().is_some() {
                            return Err(ambiguous.into());
                        }
                        let name = format!("{} pad {}", fp.reference(), pad.number);
                        (pad.uuid, name.trim().to_owned())
                    } else if fp.pos == point {
                        let name = match fp.reference() {
                            "" => "Footprint",
                            reference => reference,
                        };
                        (fp.uuid, name.to_owned())
                    } else {
                        continue;
                    }
                }
                BoardRef::Track(crate::pcb::track::BoardTrack::Via(via)) if via.pos == point => {
                    (item.uuid(), "Via".into())
                }
                BoardRef::Drawing(Drawing::Shape(s))
                    if s.base.shape == ShapeType::Segment
                        && s.base.shape_center(board.design.max_error) == point =>
                {
                    (item.uuid(), "Line midpoint".into())
                }
                _ => continue,
            };
            if found.replace(hit).is_some() {
                return Err(ambiguous.into());
            }
        }
        found.ok_or_else(|| "No distance anchor at this point.".into())
    }

    pub fn held_distance(&self, first: Kiid, second: Kiid, axis: &str) -> Option<i32> {
        let axis = match axis {
            "x" => Axis::X,
            "y" => Axis::Y,
            "direct" => Axis::Direct,
            _ => return None,
        };
        self.distances
            .iter()
            .filter_map(Distance::lock)
            .find(|d| d.matches(first, second, axis))
            .map(|d| d.distance)
    }
}

impl Lock {
    fn matches(&self, first: Kiid, second: Kiid, axis: Axis) -> bool {
        self.axis == axis
            && ((self.first == first && self.second == second)
                || (self.first == second && self.second == first))
    }

    fn delta(&self, design: &Design) -> Result<(i64, i64), CommandError> {
        let a = anchor(design, self.first)?;
        let b = anchor(design, self.second)?;
        Ok((b.x as i64 - a.x as i64, b.y as i64 - a.y as i64))
    }
    fn measure(&self, x: i64, y: i64) -> i64 {
        match self.axis {
            Axis::X => x.abs(),
            Axis::Y => y.abs(),
            Axis::Direct => (x as f64).hypot(y as f64).round() as i64,
        }
    }
}

fn edit(commit: &mut Commit, args: &Args, distance: Option<i32>) -> Result<(), CommandError> {
    let first = args.id("first");
    let second = args.id("second");
    let axis = match args.text("axis") {
        "x" => Axis::X,
        "y" => Axis::Y,
        _ => Axis::Direct,
    };
    let mut locks = commit.design().distances.clone();
    let count = locks.len();
    locks.retain(|d| !d.lock().is_some_and(|l| l.matches(first, second, axis)));
    if let Some(distance) = distance {
        if distance < 0 || first == second {
            return Err(CommandError::Refused(
                "Choose two different items and a nonnegative distance.".into(),
            ));
        }
        let lock = Lock {
            first,
            second,
            axis,
            distance,
        };
        let (x, y) = lock.delta(commit.design())?;
        let n = distance as i64;
        if lock.measure(x, y) != n {
            let (tx, ty) = match axis {
                Axis::X => (if x < 0 { -n } else { n }, y),
                Axis::Y => (x, if y < 0 { -n } else { n }),
                Axis::Direct if x == 0 && y == 0 => (n, 0),
                Axis::Direct => {
                    let scale = n as f64 / (x as f64).hypot(y as f64);
                    let (a, b) = (x as f64 * scale, y as f64 * scale);
                    let (u, v) = (a.round() as i64, b.round() as i64);
                    [(u, v), (u + 1, v), (u - 1, v), (u, v + 1), (u, v - 1)]
                        .into_iter()
                        .filter(|&(i, j)| lock.measure(i, j) == n)
                        .min_by(|&(i, j), &(k, l)| {
                            (i as f64 - a)
                                .hypot(j as f64 - b)
                                .total_cmp(&(k as f64 - a).hypot(l as f64 - b))
                        })
                        .ok_or_else(|| {
                            CommandError::Refused("Distance cannot fit the nanometre grid.".into())
                        })?
                }
            };
            let delta = commit.design().offset(DocId::Board, tx - x, ty - y)?;
            let fixed = anchor(commit.design(), first)?;
            super::pcb_position_relative::translate(commit, &[second], delta)?;
            if anchor(commit.design(), first)? != fixed {
                return Err(CommandError::Refused(format!(
                    "Moving {second} also moves the fixed reference {first}"
                )));
            }
        }
        locks.push(Distance::Lock(lock));
    } else if count == locks.len() {
        return Err(CommandError::Refused(format!(
            "No {axis:?} distance between {first} and {second}"
        )));
    }
    commit.set_distances(locks);
    Ok(())
}

pub(super) fn check(design: &Design) -> Result<(), CommandError> {
    for d in design.distances.iter().filter_map(Distance::lock) {
        let label = || {
            format!(
                "{:?} distance between {} and {} locked at {} nm",
                d.axis, d.first, d.second, d.distance
            )
        };
        let (x, y) = d
            .delta(design)
            .map_err(|e| CommandError::Refused(format!("{}: {e}", label())))?;
        let actual = d.measure(x, y);
        if actual != d.distance as i64 {
            return Err(CommandError::Refused(format!(
                "{} would become {actual} nm",
                label()
            )));
        }
    }
    Ok(())
}

pub(super) fn path(design: &Design) -> Option<PathBuf> {
    sidecar(&design.board.as_ref()?.0)
}

pub fn sidecar(file: &std::path::Path) -> Option<PathBuf> {
    Some(
        file.parent()?
            .join(".kelvin")
            .join(file.file_name()?)
            .with_extension("distances.json"),
    )
}

pub(super) fn check_path(path: &std::path::Path) -> std::io::Result<()> {
    for entry in path.ancestors().take(2) {
        if entry.is_symlink() {
            return Err(std::io::Error::other(format!(
                "Cannot store distances through a symbolic link at {}",
                entry.display()
            )));
        }
    }
    Ok(())
}
