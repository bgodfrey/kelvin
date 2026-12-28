// Port of KiCad 11 pcbnew/constraints/board_constraint_adapter.cpp and constraint_builder.cpp.
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::dimension::DimensionKind;
use crate::pcb::item::Drawing;
use crate::pcb::shape::ShapeType;
use crate::pcb::units::{format_internal_units, mm_to_iu};
use crate::sexpr::{self, List};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    End,
    Mid,
    Center,
    Whole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub item: Kiid,
    pub anchor: Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Distance,
    Radius,
    X,
    Y,
}

#[derive(Debug)]
pub struct Length {
    pub endpoints: [Member; 2],
    pub axis: Axis,
    pub target: i32,
    pub measured: i64,
    dimension: Option<Kiid>,
}

#[derive(Debug)]
pub struct Lock {
    pub uuid: String,
    pub length: Result<Length, String>,
}

fn field(record: &List, key: &str) -> Option<String> {
    Some(record.child(key)?.atom(0)?.text().into_owned())
}

fn members(record: &List) -> Result<Vec<Member>, String> {
    let list = record.child("members").ok_or("missing members")?;
    list.children()
        .map(|node| {
            if node.name() != "member" || node.args().len() != 2 {
                return Err("unsupported member format".into());
            }
            let item = node
                .atom(0)
                .and_then(|id| Kiid::parse(&id.text()))
                .ok_or("invalid member UUID")?;
            let anchor = match node.atom(1).ok_or("missing anchor")?.raw {
                "start" => Anchor::Start,
                "end" => Anchor::End,
                "mid" => Anchor::Mid,
                "center" => Anchor::Center,
                "whole" => Anchor::Whole,
                other => return Err(format!("unsupported anchor {other}")),
            };
            Ok(Member { item, anchor })
        })
        .collect()
}

fn drawing(board: &Board, id: Kiid) -> Option<&Drawing> {
    board.drawings.iter().find(|drawing| drawing.uuid() == id)
}

fn point(board: &Board, member: Member) -> Result<V2, String> {
    let Member { item, anchor } = member;
    if let Some(Drawing::Shape(shape)) = drawing(board, item) {
        let s = &shape.base;
        match (s.shape, anchor) {
            (ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier, Anchor::Start) => return Ok(s.start),
            (ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier, Anchor::End) => return Ok(s.end),
            (ShapeType::Circle, Anchor::Center) => return Ok(s.start),
            (ShapeType::Arc, Anchor::Center) => return Ok(s.arc_center),
            (ShapeType::Arc, Anchor::Mid) => return Ok(s.arc_mid()),
            (ShapeType::Segment, Anchor::Mid) => {
                let mid = |a: i32, b: i32| ((i64::from(a) + i64::from(b)) / 2) as i32;
                return Ok(V2 {
                    x: mid(s.start.x, s.end.x),
                    y: mid(s.start.y, s.end.y),
                });
            }
            _ => {}
        }
    }
    if anchor == Anchor::Center {
        for fp in &board.footprints {
            if fp.uuid == item {
                return Ok(fp.pos);
            }
            if let Some(pad) = fp.pads.iter().find(|pad| pad.uuid == item) {
                return Ok(pad.pos);
            }
        }
    }
    Err(format!("Missing or unsupported {anchor:?} on {item}"))
}

fn dimension_axis(board: &Board, id: Kiid) -> Result<Axis, String> {
    let Some(Drawing::Dimension(dim)) = drawing(board, id) else {
        return Err(format!("missing dimension {id}"));
    };
    match dim.kind {
        DimensionKind::Aligned { .. } => Ok(Axis::Distance),
        DimensionKind::Radial { .. } => Ok(Axis::Radius),
        DimensionKind::Orthogonal { vertical: true, .. } => Ok(Axis::Y),
        DimensionKind::Orthogonal {
            vertical: false, ..
        } => Ok(Axis::X),
        _ => Err(format!("unsupported dimension kind on {id}")),
    }
}

fn measure(board: &Board, endpoints: [Member; 2], axis: Axis) -> Result<i64, String> {
    if axis == Axis::Radius {
        let item = endpoints[0].item;
        return match drawing(board, item) {
            Some(Drawing::Shape(shape)) if matches!(shape.base.shape, ShapeType::Circle | ShapeType::Arc) => {
                Ok(i64::from(shape.base.radius()))
            }
            _ => Err(format!("missing circle or arc {item}")),
        };
    }
    let a = point(board, endpoints[0])?;
    let b = point(board, endpoints[1])?;
    let x = i64::from(b.x) - i64::from(a.x);
    let y = i64::from(b.y) - i64::from(a.y);
    Ok(match axis {
        Axis::Distance => (x as f64).hypot(y as f64).round() as i64,
        Axis::Radius => unreachable!(),
        Axis::X => x.abs(),
        Axis::Y => y.abs(),
    })
}

#[derive(Default)]
struct Bindings {
    coincident: Vec<[Member; 2]>,
    on_line: Vec<[Member; 2]>,
}

impl Bindings {
    fn bound(&self, board: &Board, member: Member) -> Result<Member, String> {
        let mut pending = vec![member];
        let mut seen = Vec::new();
        let mut target = None;
        while let Some(current) = pending.pop() {
            if seen.contains(&current) { continue; }
            seen.push(current);
            for &[p, q] in &self.coincident {
                let other = if p == current { q } else if q == current { p } else { continue };
                if matches!(drawing(board, other.item), Some(Drawing::Dimension(_))) {
                    if !matches!(other.anchor, Anchor::Start | Anchor::End) {
                        return Err(format!("invalid dimension anchor on {}", other.item));
                    }
                    pending.push(other);
                } else if target.replace(other).is_some_and(|prior| prior != other) {
                    return Err(format!("ambiguous binding on {}", member.item));
                }
            }
        }
        target.ok_or_else(|| format!("missing binding on {}", member.item))
    }

    fn radial(&self, board: &Board, item: Kiid) -> Result<[Member; 2], String> {
        let center = self.bound(board, Member { item, anchor: Anchor::Start })?;
        let end = Member { item, anchor: Anchor::End };
        let rim = Member { item: center.item, anchor: Anchor::Whole };
        let mut outlines = self.on_line.iter().filter(|pair| pair[0] == end);
        if center.anchor != Anchor::Center || outlines.next() != Some(&[end, rim]) || outlines.next().is_some() {
            return Err(format!("the center and rim of {item} must bind to the same circle or arc"));
        }
        Ok([center, rim])
    }
}

fn read(board: &Board, record: &List, bindings: &Bindings) -> Result<Length, String> {
    let mm = record
        .child("value")
        .and_then(|v| v.atom(0)?.f64())
        .filter(|v| *v > 0.0 && *v <= i32::MAX as f64 / 1e6)
        .ok_or("missing or invalid length")?;
    let target = mm_to_iu(mm);
    if target == 0 {
        return Err("length below board resolution".into());
    }
    let mut dimension = None;
    let mut axis = Axis::Distance;
    let endpoints = match members(record)?.as_slice() {
        &[
            Member {
                item,
                anchor: Anchor::Whole,
            },
        ] => {
            if !matches!(drawing(board, item), Some(Drawing::Shape(s)) if s.base.shape == ShapeType::Segment)
            {
                return Err(format!("expected a line segment for {item}"));
            }
            [
                Member {
                    item,
                    anchor: Anchor::Start,
                },
                Member {
                    item,
                    anchor: Anchor::End,
                },
            ]
        }
        &[a, b]
            if a.item == b.item
                && matches!(drawing(board, a.item), Some(Drawing::Dimension(_))) =>
        {
            if !matches!(
                (a.anchor, b.anchor),
                (Anchor::Start, Anchor::End) | (Anchor::End, Anchor::Start)
            ) {
                return Err("expected dimension start and end".into());
            }
            dimension = Some(a.item);
            axis = dimension_axis(board, a.item)?;
            if axis == Axis::Radius {
                bindings.radial(board, a.item)?
            } else {
                [bindings.bound(board, a)?, bindings.bound(board, b)?]
            }
        }
        &[a, b] => [a, b],
        _ => return Err("expected one segment or two points".into()),
    };
    let measured = measure(board, endpoints, axis)?;
    Ok(Length {
        endpoints,
        axis,
        target,
        measured,
        dimension,
    })
}

pub fn locks(board: &Board) -> Result<Vec<Lock>, String> {
    let Some(origin) = &board.kicad11 else {
        return Ok(Vec::new());
    };
    let root = sexpr::parse_without_comments(origin.original()).map_err(|e| e.to_string())?;
    let mut bindings = Bindings::default();
    let mut records = Vec::new();
    for record in root.children().filter(|r| r.name() == "constraint") {
        if field(record, "driving").as_deref() == Some("no") {
            continue;
        }
        match field(record, "type").as_deref() {
            Some("fixed_length") => records.push(record),
            Some(kind @ ("coincident" | "point_on_line")) => {
                if let Ok(pair) = members(record)
                    && let Ok(pair) = pair.try_into()
                {
                    if kind == "coincident" { bindings.coincident.push(pair); } else { bindings.on_line.push(pair); }
                }
            }
            _ => {}
        }
    }
    let mut result: Vec<_> = records
        .into_iter()
        .map(|record| Lock {
            uuid: field(record, "uuid").unwrap_or_default(),
            length: read(board, record, &bindings),
        })
        .collect();
    for fp in root.children().filter(|r| r.name() == "footprint") {
        for record in fp.children().filter(|r| {
            r.name() == "constraint"
                && field(r, "type").as_deref() == Some("fixed_length")
                && field(r, "driving").as_deref() != Some("no")
        }) {
            result.push(Lock {
                uuid: field(record, "uuid").unwrap_or_default(),
                length: Err("footprint-local constraint".into()),
            });
        }
    }
    Ok(result)
}

pub fn warning(board: &Board) -> Option<String> {
    let records = match locks(board) {
        Ok(records) => records,
        Err(reason) => return Some(format!("Kelvin could not check the fixed distances. {reason}")),
    };
    let mut missing = records.iter().filter_map(|lock| Some((&lock.uuid, lock.length.as_ref().err()?)));
    let (id, why) = missing.next()?;
    Some(format!("Kelvin cannot enforce {} of {} fixed distances. Check constraint {id} in KiCad ({why}).", 1 + missing.count(), records.len()))
}

pub fn validate(before: &Board, after: &Board) -> Result<(), String> {
    for lock in locks(before)? {
        let Ok(length) = lock.length else { continue };
        let check = || {
            if let Some(id) = length.dimension
                && dimension_axis(after, id)? != length.axis
            {
                return Err(format!("changed dimension axis on {id}"));
            }
            let measured = measure(after, length.endpoints, length.axis)?;
            if measured != length.measured && measured != i64::from(length.target) {
                return Err(format!(
                    "expected {} mm, got {measured} nm",
                    format_internal_units(length.target)
                ));
            }
            Ok(())
        };
        check().map_err(|reason| format!("fixed_length {}: {reason}", lock.uuid))?;
    }
    Ok(())
}
