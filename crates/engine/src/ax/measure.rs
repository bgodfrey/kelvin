use serde::Serialize;

use crate::geom::{V2, V2D};
use crate::geom::rtree::RTree;
use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, Shape};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::pcb::board::Board;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::ItemId;
use crate::pcb::layer::{B_CRTYD, EDGE_CUTS, F_CRTYD, Lset, PcbLayerId};
use crate::pcb::track::{BoardTrack, Track};

use super::error::{AxError, Fault};
use super::find::Place;
use super::names::item_name;
use super::{Ax, mm, nm};

const ARC_ERROR_NM: i32 = 500;

#[derive(Debug, Clone, Serialize)]
pub struct Named {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gap {
    pub gap_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    pub a: Named,
    pub b: Named,
    pub from: [f64; 2],
    pub to: [f64; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackWidths {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Neck {
    pub neck_mm: f64,
    pub at: [f64; 2],
    pub layer: String,
    pub item: Named,
    pub vias: usize,
    pub track_mm: TrackWidths,
    pub length_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zones: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Coverage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covered_mm2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub islands: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub largest_hole_mm2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_hole: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

enum Target {
    Items(Vec<ItemId>),
    Net(i32),
    Outline,
    Point(V2),
    Courtyard(u32),
}

#[derive(Clone, Copy)]
enum Tag {
    Item(ItemId),
    Outline(ItemId),
    Courtyard(u32),
    Point,
}

struct Entry {
    shape: Shape,
    tag: Tag,
}

struct Best {
    gap: i64,
    layer: PcbLayerId,
    a: Tag,
    b: Tag,
    from: V2,
    to: V2,
}

fn mm3(v: i64) -> f64 {
    (v as f64 / 1000.0).round() / 1000.0
}

fn r4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

fn point_mm(p: V2) -> [f64; 2] {
    [mm(i64::from(p.x)), mm(i64::from(p.y))]
}

fn net_items(board: &Board, code: i32) -> Vec<ItemId> {
    let mut out = Vec::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        for (p, pad) in footprint.pads.iter().enumerate() {
            if pad.net == code {
                out.push(ItemId::Pad { footprint: f as u32, pad: p as u32 });
            }
        }
    }
    for (t, track) in board.tracks.iter().enumerate() {
        let net = match track {
            BoardTrack::Track(segment) => segment.net,
            BoardTrack::Via(via) => via.net,
        };
        if net == code {
            out.push(ItemId::Track(t as u32));
        }
    }
    for (z, zone) in board.zones.iter().enumerate() {
        if zone.net == code {
            out.push(ItemId::Zone(z as u32));
        }
    }
    out
}

fn resolve(ax: &Ax, place: &Place) -> Result<Target, AxError> {
    match place {
        Place::Point([x, y]) => {
            if !x.is_finite() || !y.is_finite() || x.abs() > 1_000_000.0 || y.abs() > 1_000_000.0 {
                return Err(AxError::argument("point", format!("[{x}, {y}] is not a place on a board"), "pass millimetres, such as [10, 20]"));
            }
            Ok(Target::Point(V2::new(nm(*x), nm(*y))))
        }
        Place::Name(raw) => {
            let name = raw.trim();
            if name == "outline" {
                return Ok(Target::Outline);
            }
            for suffix in [":courtyard", ".courtyard"] {
                if let Some(prefix) = name.strip_suffix(suffix)
                    && ax.names().is_part(prefix)
                {
                    return Ok(Target::Courtyard(ax.names().part(prefix)?));
                }
            }
            if ax.names().is_net(name) && !ax.names().is_part(name) {
                return Ok(Target::Net(ax.names().net(name)?));
            }
            let (_, board) = ax.engine.design().board.as_ref().ok_or_else(AxError::no_board)?;
            let copper = |item: ItemId| match item {
                ItemId::Footprint(footprint) => (0..board.footprints[footprint as usize].pads.len() as u32).map(|pad| ItemId::Pad { footprint, pad }).collect(),
                other => vec![other],
            };
            Ok(Target::Items(ax.board_items_named(name)?.into_iter().flat_map(copper).collect()))
        }
    }
}

fn side_layers(board: &Board, target: &Target) -> Option<Lset> {
    let mut set = Lset::EMPTY;
    match target {
        Target::Items(items) => items.iter().for_each(|item| set = set.or(item.layer_set(board))),
        Target::Net(code) => net_items(board, *code).iter().for_each(|item| set = set.or(item.layer_set(board))),
        Target::Outline | Target::Point(_) | Target::Courtyard(_) => return None,
    }
    Some(set.copper_only())
}

fn common_layers(board: &Board, a: &Target, b: &Target, only: Option<PcbLayerId>) -> Vec<PcbLayerId> {
    if let Some(layer) = only {
        let fits = |target: &Target| side_layers(board, target).is_none_or(|layers| layers.contains(layer));
        return if fits(a) && fits(b) { vec![layer] } else { Vec::new() };
    }
    match (side_layers(board, a), side_layers(board, b)) {
        (Some(x), Some(y)) => x.and(y),
        (Some(x), None) => x,
        (None, Some(y)) => y,
        (None, None) => board.enabled_layers.copper_only(),
    }
    .seq()
    .collect()
}

fn cloned_item(expr: &ExprBoard, orig: &Board, item: ItemId) -> Option<ItemId> {
    expr.item_by_uuid(&item.uuid(orig))
}

fn map_target(expr: &ExprBoard, orig: &Board, target: &Target) -> Target {
    match target {
        Target::Items(items) => Target::Items(items.iter().filter_map(|&item| cloned_item(expr, orig, item)).collect()),
        Target::Net(code) => {
            let name = orig.nets.get(*code as usize).cloned().unwrap_or_default();
            match expr.board.nets.iter().position(|own| *own == name) {
                Some(cloned) => Target::Net(cloned as i32),
                None => Target::Items(Vec::new()),
            }
        }
        Target::Outline => Target::Outline,
        Target::Point(at) => Target::Point(*at),
        Target::Courtyard(fp) => match expr.item_by_uuid(&orig.footprints[*fp as usize].uuid) {
            Some(ItemId::Footprint(index)) => Target::Courtyard(index),
            _ => Target::Items(Vec::new()),
        },
    }
}

fn usable(shape: &Shape) -> bool {
    match shape {
        Shape::Null => false,
        Shape::PolySet(set) if set.outline_count() == 0 => false,
        _ => shape.as_ref().bbox(0).is_valid(),
    }
}

fn entries(expr: &ExprBoard, target: &Target, layer: PcbLayerId) -> Vec<Entry> {
    let board = expr.board;
    let mut out = Vec::new();
    let mut push = |item: ItemId, tag: Tag| {
        if matches!(tag, Tag::Item(_)) && !item.is_on_layer(board, layer) {
            return;
        }
        let shape = expr.effective_shape(item, match tag {
            Tag::Courtyard(fp) if board.footprints[fp as usize].layer.is_back() => B_CRTYD,
            Tag::Courtyard(_) => F_CRTYD,
            Tag::Outline(_) => EDGE_CUTS,
            _ => layer,
        });
        if usable(&shape) {
            out.push(Entry { shape, tag });
        }
    };
    match target {
        Target::Items(items) => items.iter().for_each(|&item| push(item, Tag::Item(item))),
        Target::Net(code) => net_items(board, *code).into_iter().for_each(|item| push(item, Tag::Item(item))),
        Target::Outline => {
            for (index, drawing) in board.drawings.iter().enumerate() {
                if drawing.layer() == EDGE_CUTS {
                    let item = ItemId::Drawing(index as u32);
                    push(item, Tag::Outline(item));
                }
            }
        }
        Target::Point(at) => out.push(Entry { shape: Shape::Segment(ShapeSegment::new(*at, *at, 0)), tag: Tag::Point }),
        Target::Courtyard(fp) => {
            let item = ItemId::Footprint(*fp);
            push(item, Tag::Courtyard(*fp));
        }
    }
    out
}

fn same_item(a: &Tag, b: &Tag) -> bool {
    match (a, b) {
        (Tag::Item(x), Tag::Item(y)) => x == y,
        (Tag::Outline(x), Tag::Outline(y)) => x == y,
        (Tag::Courtyard(x), Tag::Courtyard(y)) => x == y,
        _ => false,
    }
}

fn polys(shape: &Shape) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    shape.as_ref().transform_to_polygon(&mut set, 0, ErrorLoc::Inside);
    set
}

fn vertices(set: &ShapePolySet) -> Vec<V2> {
    let mut out = Vec::new();
    for i in 0..set.outline_count() {
        out.extend(set.coutline(i).cpoints().iter().copied());
        for j in 0..set.hole_count(i) {
            out.extend(set.chole(i, j).cpoints().iter().copied());
        }
    }
    out
}

fn penetration(a: &Shape, b: &Shape) -> i64 {
    let (pa, pb) = (polys(a), polys(b));
    let depth = |set: &ShapePolySet, at: V2| set.point_inside(at, 0, false).then(|| (set.squared_distance(at, true) as f64).sqrt() as i64).filter(|depth| *depth > 0);
    let into_b = vertices(&pa).into_iter().filter_map(|at| depth(&pb, at));
    let into_a = vertices(&pb).into_iter().filter_map(|at| depth(&pa, at));
    into_b.chain(into_a).min().unwrap_or(0)
}

fn point_seg(at: V2, seg: &Seg) -> f64 {
    let delta = seg.b - seg.a;
    let span = delta.squared_euclidean_norm() as f64;
    let t = if span <= 0.0 { 0.0 } else { ((f64::from((at - seg.a).x) * f64::from(delta.x) + f64::from((at - seg.a).y) * f64::from(delta.y)) / span).clamp(0.0, 1.0) };
    let near = V2D::new(f64::from(seg.a.x) + t * f64::from(delta.x), f64::from(seg.a.y) + t * f64::from(delta.y)).to_v2();
    (at - near).squared_euclidean_norm() as f64
}

fn primitive_gap(a: &Shape, b: &Shape) -> Option<i64> {
    use crate::geom::shape::ShapeRef;
    let signed = |dist_sq: f64, shrink: i64| (dist_sq.sqrt().round() as i64) - shrink;
    match (a.as_ref(), b.as_ref()) {
        (ShapeRef::Segment(x), ShapeRef::Segment(y)) => {
            let (sx, sy) = (x.get_seg(), y.get_seg());
            let dist_sq = if sx.intersect(sy, false, false).is_some() {
                0.0
            } else {
                [point_seg(sx.a, sy), point_seg(sx.b, sy), point_seg(sy.a, sx), point_seg(sy.b, sx)].into_iter().fold(f64::INFINITY, f64::min)
            };
            Some(signed(dist_sq, i64::from(x.width() / 2 + y.width() / 2)))
        }
        (ShapeRef::Circle(x), ShapeRef::Segment(y)) => Some(signed(point_seg(x.center(), y.get_seg()), i64::from(x.radius() + y.width() / 2))),
        (ShapeRef::Segment(x), ShapeRef::Circle(y)) => Some(signed(point_seg(y.center(), x.get_seg()), i64::from(y.radius() + x.width() / 2))),
        (ShapeRef::Circle(x), ShapeRef::Circle(y)) => {
            let dist_sq = (x.center() - y.center()).squared_euclidean_norm() as f64;
            Some(signed(dist_sq, i64::from(x.radius() + y.radius())))
        }
        _ => None,
    }
}

fn without_arcs(shape: &Shape) -> Option<Shape> {
    let pieces = match shape {
        Shape::Arc(arc) => {
            let line = arc.convert_to_polyline(ARC_ERROR_NM, None);
            line.cpoints().windows(2).map(|pair| Shape::Segment(ShapeSegment::new(pair[0], pair[1], arc.width()))).collect()
        }
        Shape::Compound(compound) if compound.shapes().iter().any(|shape| matches!(shape, Shape::Arc(_))) => {
            let split = |shape: &Shape| match without_arcs(shape) {
                Some(Shape::Compound(pieces)) => pieces.shapes().to_vec(),
                _ => vec![shape.clone()],
            };
            compound.shapes().iter().flat_map(split).collect()
        }
        _ => return None,
    };
    Some(Shape::Compound(ShapeCompound::from_shapes(pieces)))
}

fn shape_gap(a: &Shape, b: &Shape) -> (i64, V2, V2) {
    let (split_a, split_b) = (without_arcs(a), without_arcs(b));
    let (ra, rb) = (split_a.as_ref().unwrap_or(a).as_ref(), split_b.as_ref().unwrap_or(b).as_ref());
    let (ba, bb) = (ra.bbox(0), rb.bbox(0));
    let delta = ba.centre() - bb.centre();
    let bound = (((delta.squared_euclidean_norm() as f64).sqrt() as i64) + ba.width() + ba.height() + bb.width() + bb.height()).clamp(1, i64::from(i32::MAX) / 4) as i32;
    let mut actual = 0;
    let mut pos = V2::ZERO;
    if !ra.collide(&rb, bound, Some(&mut actual), Some(&mut pos)) {
        return (i64::from(bound), pos, pos);
    }
    let (mut from, mut to) = (pos, pos);
    let (mut nf, mut nt) = (V2::ZERO, V2::ZERO);
    if ra.nearest_points(&rb, &mut nf, &mut nt) {
        from = nf;
        to = nt;
    }
    let mut zero_actual = 0;
    let touching = ra.collide(&rb, 0, Some(&mut zero_actual), None);
    if touching && actual == 0 {
        (primitive_gap(a, b).map_or(-penetration(a, b), |gap| gap.min(0)), from, to)
    } else {
        (i64::from(actual), from, to)
    }
}

fn tag_item(tag: &Tag) -> Option<ItemId> {
    match tag {
        Tag::Item(item) | Tag::Outline(item) => Some(*item),
        Tag::Courtyard(fp) => Some(ItemId::Footprint(*fp)),
        Tag::Point => None,
    }
}

fn named(ax: &Ax, orig: &Board, cloned: &Board, tag: &Tag) -> Named {
    match tag {
        Tag::Item(item) => {
            let uuid = item.uuid(cloned);
            Named {
                id: Some(uuid.to_string()),
                text: ax.engine.board_item(&uuid).map_or_else(|| uuid.to_string(), |found| item_name(orig, found)),
            }
        }
        Tag::Outline(_) => Named { id: None, text: "outline".to_owned() },
        Tag::Courtyard(fp) => {
            let uuid = cloned.footprints[*fp as usize].uuid;
            let reference = ax
                .engine
                .board_item(&uuid)
                .and_then(|found| match found {
                    ItemId::Footprint(index) => Some(orig.footprints[index as usize].reference().to_string()),
                    _ => None,
                })
                .unwrap_or_default();
            Named { id: Some(uuid.to_string()), text: format!("{reference}:courtyard") }
        }
        Tag::Point => Named { id: None, text: "point".to_owned() },
    }
}

fn resolve_zone(ax: &Ax, orig: &Board, text: &str) -> Result<ItemId, AxError> {
    let named_zones: Vec<ItemId> = orig
        .zones
        .iter()
        .enumerate()
        .filter(|(_, zone)| zone.name == text)
        .map(|(index, _)| ItemId::Zone(index as u32))
        .collect();
    if named_zones.len() == 1 {
        return Ok(named_zones[0]);
    }
    let uuid = ax.id_named(text)?;
    match ax.engine.board_item(&uuid) {
        Some(item @ ItemId::Zone(_)) => Ok(item),
        _ => Err(AxError::argument("zone", format!("{text} is not a zone of the board"), "pass a zone id; find with kind zone lists them")),
    }
}

fn rect_set([x1, y1, x2, y2]: [f64; 4]) -> ShapePolySet {
    let (x1, x2) = (nm(x1.min(x2)), nm(x1.max(x2)));
    let (y1, y2) = (nm(y1.min(y2)), nm(y1.max(y2)));
    let mut chain = ShapeLineChain::new();
    for at in [V2::new(x1, y1), V2::new(x2, y1), V2::new(x2, y2), V2::new(x1, y2)] {
        chain.append(at, false);
    }
    chain.set_closed(true);
    let mut set = ShapePolySet::new();
    set.add_outline(&chain);
    set
}

fn segment_length(segment: &Track) -> i64 {
    match segment.mid {
        Some(mid) => ShapeArc::new(segment.start, mid, segment.end, segment.width).length().round() as i64,
        None => i64::from(Seg::new(segment.start, segment.end).length()),
    }
}

fn offer(best: &mut Option<(i64, V2, PcbLayerId, Kiid)>, width: i64, at: V2, layer: PcbLayerId, uuid: Kiid) {
    if best.as_ref().is_none_or(|(held, _, _, _)| width < *held) {
        *best = Some((width, at, layer, uuid));
    }
}

impl Ax<'_> {
    fn drc_board(&self, path: &std::path::Path, orig: &Board) -> DrcBoard {
        let mut board = orig.clone();
        let project = self.engine.project.as_ref().map(|project| &project.file);
        crate::pcb::text_vars::set_project_from(&mut board, path, project);
        board.synchronize_properties();
        DrcBoard::new(path, board, project.cloned())
    }

    pub fn measure(&self, a: &Place, b: &Place, layer: Option<&str>) -> Result<Gap, AxError> {
        let (path, orig) = self.engine.design().board.clone().ok_or_else(AxError::no_board)?;
        let only = layer.map(|name| super::names::layer(&orig, name)).transpose()?;
        let ta = resolve(self, a)?;
        let tb = resolve(self, b)?;
        let rules = self.engine.design().drc_rules.clone();
        let rules_file = self.engine.design().drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default();
        let drc = self.drc_board(&path, &orig);
        let expr = drc.expr_board();
        let checker = DrcEngine::with_rules_text(&expr, rules.as_deref(), &rules_file).0;
        let cloned = expr.board;
        let (ca, cb) = (map_target(&expr, &orig, &ta), map_target(&expr, &orig, &tb));
        let layers = common_layers(&orig, &ta, &tb, only);
        let mut best: Option<Best> = None;
        for layer_id in layers {
            let ea = entries(&expr, &ca, layer_id);
            let eb = entries(&expr, &cb, layer_id);
            if ea.is_empty() || eb.is_empty() {
                continue;
            }
            let mut tree = RTree::<u32, i32>::new();
            for (index, entry) in eb.iter().enumerate() {
                let bbox = entry.shape.as_ref().bbox(0);
                tree.insert([bbox.left(), bbox.top()], [bbox.right(), bbox.bottom()], index as u32);
            }
            for entry_a in &ea {
                let mut radius: i64 = best.as_ref().map_or(1_000_000, |held| held.gap.max(0));
                loop {
                    let bbox = entry_a.shape.as_ref().bbox(0);
                    let query = bbox.inflated_by(radius.min(i64::from(i32::MAX)) as i32);
                    let mut candidates: Vec<usize> = Vec::new();
                    tree.search([query.left(), query.top()], [query.right(), query.bottom()], |index| {
                        candidates.push(index as usize);
                        true
                    });
                    for index in candidates {
                        let entry_b = &eb[index];
                        if same_item(&entry_a.tag, &entry_b.tag) {
                            continue;
                        }
                        let (gap, from, to) = shape_gap(&entry_a.shape, &entry_b.shape);
                        if best.as_ref().is_none_or(|held| gap < held.gap) {
                            best = Some(Best { gap, layer: layer_id, a: entry_a.tag, b: entry_b.tag, from, to });
                        }
                    }
                    if best.as_ref().is_some_and(|held| held.gap <= radius) || radius > 1_000_000_000 {
                        break;
                    }
                    radius = radius.saturating_mul(4);
                }
            }
        }
        let best = best.ok_or_else(|| AxError::new(Fault::Refused, None, "the two things share no copper layer, or one of them has no copper", "measure a pad, track, via, net, zone, courtyard or the outline against another"))?;
        let (a_item, b_item) = (tag_item(&best.a), tag_item(&best.b));
        let net_of = |tag: &Tag| match tag {
            Tag::Item(item) => item.net(cloned).filter(|net| *net != 0),
            _ => None,
        };
        let same_net = net_of(&best.a).is_some() && net_of(&best.a) == net_of(&best.b);
        let eval = |ty: DrcConstraintType, first: Option<ItemId>, second: Option<ItemId>| {
            let constraint = checker.eval_rules(&expr, ty, first, second, best.layer);
            if constraint.is_null() { None } else { Some(i64::from(constraint.value.min())) }
        };
        let (rule_nm, note): (Option<i64>, Option<String>) = if same_net {
            (None, Some("same net".to_owned()))
        } else {
            match (&best.a, &best.b) {
                (Tag::Outline(edge), _) => (eval(DrcConstraintType::EdgeClearance, Some(*edge), b_item), None),
                (_, Tag::Outline(edge)) => (eval(DrcConstraintType::EdgeClearance, Some(*edge), a_item), None),
                (Tag::Courtyard(fp), _) => (eval(DrcConstraintType::CourtyardClearance, Some(ItemId::Footprint(*fp)), b_item), None),
                (_, Tag::Courtyard(fp)) => (eval(DrcConstraintType::CourtyardClearance, Some(ItemId::Footprint(*fp)), a_item), None),
                (Tag::Item(x), Tag::Item(y)) => (eval(DrcConstraintType::Clearance, Some(*x), Some(*y)), None),
                (Tag::Item(x), Tag::Point) => (eval(DrcConstraintType::Clearance, Some(*x), None), None),
                (Tag::Point, Tag::Item(y)) => (eval(DrcConstraintType::Clearance, Some(*y), None), None),
                _ => (None, None),
            }
        };
        Ok(Gap {
            gap_mm: mm3(best.gap),
            layer: Some(cloned.layer_name(best.layer)),
            a: named(self, &orig, cloned, &best.a),
            b: named(self, &orig, cloned, &best.b),
            from: point_mm(best.from),
            to: point_mm(best.to),
            rule_mm: rule_nm.map(mm3),
            margin_mm: rule_nm.map(|rule| mm3(best.gap - rule)),
            note,
        })
    }

    pub fn neck(&self, net: &str, layer: Option<&str>) -> Result<Neck, AxError> {
        let (_, orig) = self.engine.design().board.clone().ok_or_else(AxError::no_board)?;
        let code = self.names().net(net)?;
        let only = layer.map(|name| super::names::layer(&orig, name)).transpose()?;
        let mut best: Option<(i64, V2, PcbLayerId, Kiid)> = None;
        let mut widths: Vec<i64> = Vec::new();
        let mut length: i64 = 0;
        let mut vias = 0usize;
        for track in &orig.tracks {
            match track {
                BoardTrack::Track(segment) => {
                    if segment.net != code || only.is_some_and(|wanted| wanted != segment.layer) {
                        continue;
                    }
                    widths.push(i64::from(segment.width));
                    length += segment_length(segment);
                    let mid = V2::new(((i64::from(segment.start.x) + i64::from(segment.end.x)) / 2) as i32, ((i64::from(segment.start.y) + i64::from(segment.end.y)) / 2) as i32);
                    offer(&mut best, i64::from(segment.width), mid, segment.layer, segment.uuid);
                }
                BoardTrack::Via(via) => {
                    if via.net != code {
                        continue;
                    }
                    let set = via.board_layer_set(&orig).copper_only();
                    if only.is_some_and(|wanted| !set.contains(wanted)) {
                        continue;
                    }
                    vias += 1;
                    let drill = i64::from(via.padstack.drill.size.x);
                    for layer_id in set.seq() {
                        if only.is_some_and(|wanted| wanted != layer_id) {
                            continue;
                        }
                        let width = i64::from(via.width(layer_id)) - drill;
                        if width > 0 {
                            offer(&mut best, width, via.pos, layer_id, via.uuid);
                        }
                    }
                }
            }
        }
        let (width, at, layer_id, uuid) = best.ok_or_else(|| AxError::new(Fault::NotFound, Some(net), "this net has no tracks or vias to measure", "find lists the tracks and vias of a net"))?;
        if widths.is_empty() {
            widths.push(width);
        }
        let zones = orig.zones.iter().any(|zone| zone.net == code && !zone.is_rule_area).then(|| "not measured".to_owned());
        Ok(Neck {
            neck_mm: mm3(width),
            at: point_mm(at),
            layer: orig.layer_name(layer_id),
            item: Named {
                id: Some(uuid.to_string()),
                text: self.engine.board_item(&uuid).map_or_else(|| uuid.to_string(), |found| item_name(&orig, found)),
            },
            vias,
            track_mm: TrackWidths { min: mm3(*widths.iter().min().expect("a width")), max: mm3(*widths.iter().max().expect("a width")) },
            length_mm: mm3(length),
            zones,
        })
    }

    pub fn coverage(&self, net: Option<&str>, layer: &str, area: Option<[f64; 4]>, zone: Option<&str>) -> Result<Coverage, AxError> {
        if area.is_some() == zone.is_some() {
            return Err(AxError::argument("zone", "coverage takes a box or a zone, not both and not neither", "pass box: [x1, y1, x2, y2] or zone: a zone id"));
        }
        let (path, orig) = self.engine.design().board.clone().ok_or_else(AxError::no_board)?;
        let layer_id = super::names::layer(&orig, layer)?;
        let zone_item = zone.map(|name| resolve_zone(self, &orig, name)).transpose()?;
        let net_code = match net {
            Some(name) => Some(self.names().net(name)?),
            None => zone_item.and_then(|item| item.net(&orig)).filter(|code| *code != 0),
        };
        let dirty = self.engine.dirty_zones();
        let stale = orig.zones.iter().enumerate().any(|(index, zone)| {
            !zone.is_rule_area
                && zone.layers.contains(layer_id)
                && (net_code.is_none_or(|code| zone.net == code) || zone_item == Some(ItemId::Zone(index as u32)))
                && dirty.contains(&zone.uuid)
        });
        if stale {
            return Ok(Coverage {
                fill: Some("stale".to_owned()),
                note: Some("the fill is stale; refill the zones (zone.fill_dirty) and measure again".to_owned()),
                ..Coverage::default()
            });
        }
        let drc = self.drc_board(&path, &orig);
        let expr = drc.expr_board();
        let region = match (area, zone_item) {
            (Some(box_mm), None) => rect_set(box_mm),
            (None, Some(item)) => match cloned_item(&expr, &orig, item) {
                Some(found) => (*expr.zone_outline(found)).clone(),
                None => ShapePolySet::new(),
            },
            _ => unreachable!(),
        };
        let mut fills = ShapePolySet::new();
        for (index, zone) in orig.zones.iter().enumerate() {
            if zone.is_rule_area || !zone.layers.contains(layer_id) || net_code.is_some_and(|code| zone.net != code) {
                continue;
            }
            if let Some(item) = cloned_item(&expr, &orig, ItemId::Zone(index as u32)) {
                let fill = expr.zone_fill(item, layer_id);
                fills.boolean_add(&fill);
            }
        }
        let mut covered = ShapePolySet::new();
        covered.boolean_intersection_from(&region, &fills);
        let total = region.area().abs();
        if total <= 0.0 {
            return Err(AxError::argument("box", "the measured area has no area", "pass a box with a width and a height, or a zone with an outline"));
        }
        let held = covered.area().abs();
        let mut largest = 0.0f64;
        let mut at_hole: Option<V2> = None;
        for i in 0..covered.outline_count() {
            for j in 0..covered.hole_count(i) {
                let hole = covered.chole(i, j);
                let hole_area = hole.area(true).abs();
                if hole_area > largest {
                    largest = hole_area;
                    let points = hole.cpoints();
                    if !points.is_empty() {
                        let (mut sx, mut sy) = (0i64, 0i64);
                        for point in points {
                            sx += i64::from(point.x);
                            sy += i64::from(point.y);
                        }
                        at_hole = Some(V2::new((sx / points.len() as i64) as i32, (sy / points.len() as i64) as i32));
                    }
                }
            }
        }
        let mm2 = |nm2: f64| r4(nm2 / 1e12);
        Ok(Coverage {
            coverage: Some(r4(held / total)),
            area_mm2: Some(mm2(total)),
            covered_mm2: Some(mm2(held)),
            islands: Some(covered.outline_count().max(0) as usize),
            largest_hole_mm2: Some(mm2(largest)),
            at_hole: at_hole.map(point_mm),
            fill: None,
            note: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Engine;
    use crate::kiid::Kiid;
    use crate::pcb::board::Board;
    use crate::pcb::layer::{B_CU, F_CU, Lset};
    use crate::pcb::polyline::LineChain;
    use crate::pcb::track::Track;
    use crate::pcb::zone::{Zone, ZoneFill};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    fn uuid(n: u32) -> Kiid {
        Kiid::parse(&format!("{n:08}-0000-4000-8000-{n:012}")).expect("a uuid")
    }

    fn at(x: f64, y: f64) -> V2 {
        V2D::new((x * 1e6).round(), (y * 1e6).round()).to_v2()
    }

    fn track(net: i32, start: [f64; 2], end: [f64; 2], width_mm: f64, n: u32) -> BoardTrack {
        BoardTrack::Track(Track {
            start: at(start[0], start[1]),
            mid: None,
            end: at(end[0], end[1]),
            width: (width_mm * 1e6).round() as i32,
            layer: F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net,
            locked: false,
            uuid: uuid(n),
        })
    }

    fn rect([x1, y1, x2, y2]: [f64; 4]) -> LineChain {
        let mut chain = LineChain::default();
        for point in [at(x1, y1), at(x2, y1), at(x2, y2), at(x1, y2)] {
            chain.append(point);
        }
        chain.closed = true;
        chain
    }

    fn pour(net: i32, area: [f64; 4], n: u32) -> Zone {
        let mut zone = Zone::new();
        zone.net = net;
        zone.layers = Lset::of(&[F_CU]);
        zone.uuid = uuid(n);
        zone.outline = vec![rect(area)];
        zone.fills = BTreeMap::from([(F_CU, ZoneFill { outlines: vec![rect(area)], islands: BTreeSet::from([0]) })]);
        zone.is_filled = true;
        zone
    }

    fn opened(name: &str, mut board: Board) -> (Engine, PathBuf) {
        board.nets = vec![String::new(), "NETA".to_owned(), "NETB".to_owned(), "GND".to_owned()];
        let dir = crate::test_ref::scratch(name);
        let file = dir.join("b.kicad_pcb");
        std::fs::write(&file, crate::pcb::write_board(&board)).unwrap();
        (Engine::open(&file).expect("the board opens"), dir)
    }

    fn close_board() -> Board {
        let mut board = Board::default();
        *board.tracks = vec![
            track(1, [10.0, 10.0], [20.0, 10.0], 0.25, 1),
            track(2, [10.0, 10.318], [20.0, 10.318], 0.25, 2),
            track(2, [12.0, 10.05], [18.0, 10.05], 0.25, 3),
        ];
        board
    }

    #[test]
    fn two_parallel_tracks_measure_their_edge_gap_and_the_clearance_rule() {
        let (engine, _dir) = opened("measure-close", close_board());
        let gap = engine.ax().measure(&Place::Name(uuid(1).to_string()), &Place::Name(uuid(2).to_string()), None).unwrap();
        assert_eq!((gap.gap_mm * 1000.0).round() as i64, 68, "{gap:?}");
        assert_eq!(gap.rule_mm.map(|rule| (rule * 1000.0).round() as i64), Some(200), "{gap:?}");
        assert_eq!((gap.margin_mm.unwrap() * 1000.0).round() as i64, -132, "{gap:?}");
        assert_eq!(gap.layer.as_deref(), Some("F.Cu"), "{gap:?}");
        assert_eq!(gap.from[1], 10.125, "{gap:?}");
        assert_eq!(gap.to[1], 10.193, "{gap:?}");
        let overlap = engine.ax().measure(&Place::Name(uuid(1).to_string()), &Place::Name(uuid(3).to_string()), None).unwrap();
        assert_eq!((overlap.gap_mm * 1000.0).round() as i64, -200, "{overlap:?}");
        let own = engine.ax().measure(&Place::Name(uuid(1).to_string()), &Place::Name("NETA".to_owned()), None).unwrap();
        assert_eq!(own.note.as_deref(), Some("same net"), "{own:?}");
        assert_eq!(own.rule_mm, None, "{own:?}");
    }

    fn seg_dist(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> f64 {
        let point_seg = |p: [f64; 2], s: [f64; 2], t: [f64; 2]| {
            let (dx, dy) = (t[0] - s[0], t[1] - s[1]);
            let span = dx * dx + dy * dy;
            let k = if span <= 0.0 { 0.0 } else { (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / span).clamp(0.0, 1.0) };
            ((p[0] - s[0] - k * dx).powi(2) + (p[1] - s[1] - k * dy).powi(2)).sqrt()
        };
        [point_seg(a, c, d), point_seg(b, c, d), point_seg(c, a, b), point_seg(d, a, b)].into_iter().fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn a_net_against_a_net_finds_the_closest_pair() {
        let mut state = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 33) as f64 / (1u64 << 31) as f64) - 1.0
        };
        let mut board = Board::default();
        let mut tracks = Vec::new();
        let mut rows_a: Vec<([f64; 2], [f64; 2])> = Vec::new();
        let mut rows_b: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for i in 0..120u32 {
            let y = 10.0 + f64::from(i) + next() * 0.15;
            let x = 10.0 + next() * 2.0;
            rows_a.push(([x, y], [x + 20.0, y]));
            tracks.push(track(1, [x, y], [x + 20.0, y], 0.25, 100 + i));
        }
        for i in 0..120u32 {
            let y = 10.5 + f64::from(i) + next() * 0.15;
            let x = 10.0 + next() * 2.0;
            rows_b.push(([x, y], [x + 20.0, y]));
            tracks.push(track(2, [x, y], [x + 20.0, y], 0.25, 300 + i));
        }
        for (net, x, n) in [(1, 200.0, 500), (2, 15.0, 501)] {
            let BoardTrack::Track(mut under) = track(net, [x, 0.0], [x, 140.0], 0.25, n) else { unreachable!() };
            under.layer = B_CU;
            tracks.push(BoardTrack::Track(under));
        }
        *board.tracks = tracks;
        let (engine, _dir) = opened("measure-nets", board);
        let expected = rows_a
            .iter()
            .flat_map(|a| rows_b.iter().map(move |b| seg_dist(a.0, a.1, b.0, b.1) - 0.25))
            .fold(f64::INFINITY, f64::min);
        let gap = engine.ax().measure(&Place::Name("NETA".to_owned()), &Place::Name("NETB".to_owned()), None).unwrap();
        assert_eq!((gap.gap_mm * 1000.0).round() as i64, (expected * 1000.0).round() as i64, "{gap:?} brute {expected}");
        assert!(gap.a.id.is_some() && gap.b.id.is_some(), "{gap:?}");

        let on_the_back = |mut track: BoardTrack| {
            if let BoardTrack::Track(segment) = &mut track {
                segment.layer = crate::pcb::layer::B_CU;
            }
            track
        };
        let mut crossing = Board::default();
        *crossing.tracks = vec![
            track(1, [10.0, 20.0], [20.0, 20.0], 0.25, 1),
            on_the_back(track(1, [15.0, 5.0], [15.0, 20.0], 0.25, 2)),
            track(2, [10.0, 10.0], [20.0, 10.0], 0.25, 3),
            on_the_back(track(2, [10.0, 40.0], [20.0, 40.0], 0.25, 4)),
        ];
        let (engine, _dir) = opened("measure-layers", crossing);
        let between = |layer| engine.ax().measure(&Place::Name("NETA".to_owned()), &Place::Name("NETB".to_owned()), layer).unwrap();
        let gap = between(None);
        assert_eq!((gap.gap_mm, gap.layer.as_deref()), (9.75, Some("F.Cu")), "a back track that crosses a front track is no overlap: {gap:?}");
        assert_eq!(between(Some("B.Cu")).gap_mm, 19.75);
    }

    #[test]
    fn a_box_that_is_near_does_not_hide_a_nearer_item_outside_the_search() {
        let mut board = Board::default();
        *board.tracks = vec![
            track(1, [10.0, 10.0], [10.1, 10.0], 0.25, 1),
            track(2, [10.0, 20.0], [30.0, 0.0], 0.25, 2),
            track(2, [10.0, 13.0], [10.1, 13.0], 0.25, 3),
        ];
        let (engine, _dir) = opened("measure-box", board);
        let gap = engine.ax().measure(&Place::Name("NETA".to_owned()), &Place::Name("NETB".to_owned()), None).unwrap();
        assert_eq!((gap.gap_mm * 1000.0).round() as i64, 2750, "{gap:?}");
        assert_eq!(gap.b.id.as_deref(), Some(uuid(3).to_string().as_str()), "{gap:?}");
    }

    #[test]
    fn a_part_is_measured_by_its_pads() {
        let mut board = crate::pcb::parse_board(r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
            (footprint "R" (layer "F.Cu") (uuid "00000040-0000-4000-8000-000000000040") (at 10 10)
                (property "Reference" "R1" (at 0 -3 0) (layer "F.SilkS") (uuid "00000041-0000-4000-8000-000000000041") (effects (font (size 1 1))))
                (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (uuid "00000042-0000-4000-8000-000000000042"))
                (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "00000043-0000-4000-8000-000000000043"))))"#).expect("the board text");
        *board.tracks = vec![track(1, [13.0, 8.0], [13.0, 12.0], 0.25, 44)];
        let (engine, _dir) = opened("measure-part", board);
        let gap = engine.ax().measure(&Place::Name("R1".to_owned()), &Place::Name(uuid(44).to_string()), None).unwrap();
        assert_eq!((gap.gap_mm * 1000.0).round() as i64, 1375, "{gap:?}");
        assert_eq!(gap.a.text, "R1.2", "{gap:?}");
    }

    #[test]
    fn neck_is_the_narrowest_track_and_says_zones_were_not_measured() {
        let mut board = Board::default();
        *board.tracks = vec![
            track(3, [10.0, 20.0], [20.0, 20.0], 0.5, 11),
            track(3, [10.0, 21.0], [18.0, 21.0], 0.25, 12),
            track(3, [10.0, 22.0], [16.0, 22.0], 0.4, 13),
        ];
        board.zones = vec![pour(3, [30.0, 30.0, 40.0, 40.0], 14).into()];
        let (engine, _dir) = opened("measure-neck", board);
        let neck = engine.ax().neck("GND", None).unwrap();
        assert_eq!((neck.neck_mm * 1000.0).round() as i64, 250, "{neck:?}");
        assert_eq!(neck.at, [14.0, 21.0], "{neck:?}");
        assert_eq!(neck.item.id.as_deref(), Some(uuid(12).to_string().as_str()), "{neck:?}");
        assert_eq!(((neck.track_mm.min * 1000.0).round() as i64, (neck.track_mm.max * 1000.0).round() as i64), (250, 500), "{neck:?}");
        assert_eq!((neck.length_mm * 1000.0).round() as i64, 24000, "{neck:?}");
        assert_eq!(neck.vias, 0, "{neck:?}");
        assert_eq!(neck.zones.as_deref(), Some("not measured"), "{neck:?}");
    }

    #[test]
    fn coverage_of_a_full_pour_is_one_and_of_an_empty_box_is_zero() {
        let mut board = Board::default();
        board.zones = vec![pour(3, [10.0, 10.0, 20.0, 20.0], 21).into()];
        let (engine, _dir) = opened("measure-coverage", board);
        let full = engine.ax().coverage(Some("GND"), "F.Cu", Some([10.0, 10.0, 20.0, 20.0]), None).unwrap();
        assert_eq!(full.coverage, Some(1.0), "{full:?}");
        assert_eq!(full.area_mm2, Some(100.0), "{full:?}");
        assert_eq!(full.covered_mm2, Some(100.0), "{full:?}");
        assert_eq!(full.islands, Some(1), "{full:?}");
        assert_eq!(full.largest_hole_mm2, Some(0.0), "{full:?}");
        let empty = engine.ax().coverage(Some("GND"), "F.Cu", Some([30.0, 30.0, 35.0, 35.0]), None).unwrap();
        assert_eq!(empty.coverage, Some(0.0), "{empty:?}");
        assert_eq!(empty.covered_mm2, Some(0.0), "{empty:?}");
        assert_eq!(empty.islands, Some(0), "{empty:?}");
    }

    #[test]
    fn coverage_of_a_stale_fill_says_stale() {
        let mut board = Board::default();
        board.zones = vec![pour(3, [10.0, 10.0, 20.0, 20.0], 31).into()];
        let (mut engine, _dir) = opened("measure-stale", board);
        let calls: Vec<crate::core::Call> = serde_json::from_value(serde_json::json!([{ "command": "board.add_via", "args": { "at": ["15mm", "15mm"], "diameter": "0.6mm", "drill": "0.3mm", "net": "GND" } }])).unwrap();
        let resolved = engine.ax().resolve(&calls).unwrap();
        engine.apply(crate::core::Transaction { label: "add via".to_owned(), author: crate::core::Author::Human, calls: resolved }).unwrap();
        let coverage = engine.ax().coverage(Some("GND"), "F.Cu", Some([10.0, 10.0, 20.0, 20.0]), None).unwrap();
        assert_eq!(coverage.fill.as_deref(), Some("stale"), "{coverage:?}");
        assert_eq!(coverage.coverage, None, "{coverage:?}");
    }

    #[test]
    fn rotated_pads_measure_what_kicad_drc_prints_as_actual() {
        let board = crate::pcb::parse_board(r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4") (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
            (footprint "R" (layer "F.Cu") (uuid "00000040-0000-4000-8000-000000000040") (at 10 10 30)
                (property "Reference" "R1" (at 0 -3 30) (layer "F.SilkS") (uuid "00000041-0000-4000-8000-000000000041") (effects (font (size 1 1))))
                (pad "1" smd roundrect (at 0 0 30) (size 2 1) (layers "F.Cu") (roundrect_rratio 0.25) (net "NETA") (uuid "00000042-0000-4000-8000-000000000042")))
            (footprint "C" (layer "F.Cu") (uuid "00000050-0000-4000-8000-000000000050") (at 20 10)
                (property "Reference" "C1" (at 0 -3 0) (layer "F.SilkS") (uuid "00000051-0000-4000-8000-000000000051") (effects (font (size 1 1))))
                (pad "1" smd oval (at 0 0 45) (size 2 1) (layers "F.Cu") (net "NETA") (uuid "00000052-0000-4000-8000-000000000052"))
                (pad "2" smd circle (at 0.9 0.8) (size 1.2 1.2) (layers "F.Cu") (net "NETB") (uuid "00000053-0000-4000-8000-000000000053")))
            (segment (start 9.91 11.18) (end 12.61 9.03) (width 0.25) (layer "F.Cu") (net "NETB") (uuid "00000044-0000-4000-8000-000000000044"))
            (segment (start 39 23) (end 41 23) (width 0.2) (layer "F.Cu") (net "NETA") (uuid "00000045-0000-4000-8000-000000000045"))
            (arc (start 52 10) (mid 51.414214 11.414214) (end 50 12) (width 0.2) (layer "F.Cu") (net "NETA") (uuid "00000046-0000-4000-8000-000000000046"))
            (segment (start 51.873832 11.873832) (end 54.873832 14.873832) (width 0.2) (layer "F.Cu") (net "NETB") (uuid "00000047-0000-4000-8000-000000000047"))
            (gr_rect (start 0 0) (end 60 40) (stroke (width 0.001) (type default)) (fill no) (layer "Edge.Cuts") (uuid "00000060-0000-4000-8000-000000000060"))
            (gr_circle (center 40 20) (end 40 22) (stroke (width 0.001) (type default)) (fill no) (layer "Edge.Cuts") (uuid "00000061-0000-4000-8000-000000000061")))"#).expect("the board text");
        let (engine, _dir) = opened("measure-kicad", board);
        let actual_of_kicad_10 = [("R1.1", "00000044-0000-4000-8000-000000000044", 0.1335), ("C1.1", "C1.2", 0.1021), ("00000045-0000-4000-8000-000000000045", "outline", 0.9), ("00000046-0000-4000-8000-000000000046", "00000047-0000-4000-8000-000000000047", 0.45)];
        for (a, b, actual) in actual_of_kicad_10 {
            let gap = engine.ax().measure(&Place::Name(a.to_owned()), &Place::Name(b.to_owned()), None).unwrap();
            assert!((gap.gap_mm - actual).abs() < 0.0006, "{a} to {b}: kicad prints {actual}, measured {gap:?}");
        }
    }
}

