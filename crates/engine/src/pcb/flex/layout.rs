use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS, PcbLayerId, USER_1};
use crate::pcb::shape::ShapeType;

use super::stack::{Stack, neutral_radius, arc_length};
use super::{Kind, RigidFlex};

pub const OVERLAP_NM2: f64 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub level: Level,
    pub text: String,
    pub at: V2,
    pub items: Vec<Kiid>,
    pub layer: PcbLayerId,
}

impl Finding {
    pub fn error(text: String, at: V2, items: Vec<Kiid>, layer: PcbLayerId) -> Finding {
        Finding { level: Level::Error, text, at, items, layer }
    }

    pub fn warning(text: String, at: V2, items: Vec<Kiid>, layer: PcbLayerId) -> Finding {
        Finding { level: Level::Warning, text, at, items, layer }
    }
}

#[derive(Clone, Debug)]
pub struct Area {
    pub region: usize,
    pub polygon: ShapePolySet,
    pub stack: Stack,
    pub layer: PcbLayerId,
}

#[derive(Clone, Debug)]
pub struct Patch {
    pub stiffener: usize,
    pub polygon: ShapePolySet,
    pub layer: PcbLayerId,
}

#[derive(Clone, Debug)]
pub struct Band {
    pub bend: usize,
    pub area: usize,
    pub polygon: ShapePolySet,
    pub a: V2,
    pub b: V2,
    pub width: f64,
    pub neutral_radius: f64,
    pub angle: f64,
    pub neutral_z: f64,
    pub line: Kiid,
    pub line_layer: PcbLayerId,
    pub name: String,
}

impl Band {
    pub fn line_id(&self) -> Kiid {
        self.line
    }

    pub fn layer(&self) -> PcbLayerId {
        self.line_layer
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub areas: Vec<Area>,
    pub patches: Vec<Patch>,
    pub bands: Vec<Band>,
    pub problems: Vec<Finding>,
    pub board: ShapePolySet,
    pub base: Stack,
}

fn user_layer(layer: PcbLayerId) -> bool {
    layer.0 >= USER_1.0 || layer == DWGS_USER || layer == CMTS_USER || layer == ECO1_USER || layer == ECO2_USER
}

struct Drawn {
    polygon: ShapePolySet,
    layer: PcbLayerId,
    middle: V2,
}

pub(crate) fn polygon_of_chain(points: &[V2]) -> ShapePolySet {
    let chain = ShapeLineChain::from_points(points, true);
    ShapePolySet::from_outline(&chain)
}

fn shape_polygon(shape: &crate::pcb::shape::Shape) -> Result<ShapePolySet, &'static str> {
    match shape.base.shape {
        ShapeType::Rectangle => {
            if shape.base.corner_radius != 0 {
                return Err("it is a rectangle with rounded corners");
            }
            let (a, b) = (shape.base.start, shape.base.end);
            let (x1, x2) = (a.x.min(b.x), a.x.max(b.x));
            let (y1, y2) = (a.y.min(b.y), a.y.max(b.y));
            Ok(polygon_of_chain(&[V2::new(x1, y1), V2::new(x2, y1), V2::new(x2, y2), V2::new(x1, y2)]))
        }
        ShapeType::Poly => {
            if shape.base.poly.len() != 1 || shape.base.poly[0].len() != 1 {
                return Err("it is a polygon with holes or more than one outline");
            }
            let chain = &shape.base.poly[0][0];
            if !chain.arcs.is_empty() {
                return Err("it is a polygon with arcs");
            }
            let points = &chain.points;
            if points.len() < 3 {
                return Err("it is a polygon with fewer than three corners");
            }
            Ok(polygon_of_chain(points))
        }
        _ => Err("it is not a closed shape"),
    }
}

fn find_shape<'a>(board: &'a Board, uuid: &Kiid) -> Option<&'a crate::pcb::shape::Shape> {
    board.drawings.iter().find_map(|drawing| match drawing {
        Drawing::Shape(shape) if shape.uuid == *uuid => Some(shape),
        _ => None,
    })
}

fn outline_of(board: &Board, uuid: &Kiid, name: &str, problems: &mut Vec<Finding>) -> Option<Drawn> {
    let Some(shape) = find_shape(board, uuid) else {
        problems.push(Finding::error(format!("{name} has lost its outline. Draw a closed shape and choose it again."), V2::ZERO, vec![*uuid], DWGS_USER));
        return None;
    };
    let layer = shape.layer;
    let at = shape.base.start;
    if layer.is_copper() || layer == EDGE_CUTS {
        problems.push(Finding::error(format!("{name} is drawn on {}, which is not a user layer. Draw it on Dwgs.User, Cmts.User, Eco1.User, Eco2.User or a User layer.", layer.name()), at, vec![*uuid], layer));
        return None;
    }
    if !user_layer(layer) {
        problems.push(Finding::error(format!("{name} is drawn on {}, which is not a user layer. Draw it on Dwgs.User, Cmts.User, Eco1.User, Eco2.User or a User layer.", layer.name()), at, vec![*uuid], layer));
        return None;
    }
    let polygon = match shape_polygon(shape) {
        Ok(polygon) => polygon,
        Err(cause) => {
            problems.push(Finding::error(format!("{name} is not usable: {cause}. Draw a rectangle or a polygon with one outline and no arcs."), at, vec![*uuid], layer));
            return None;
        }
    };
    if polygon.is_self_intersecting() || polygon.area() <= 0.0 {
        problems.push(Finding::error(format!("{name} crosses itself or has no area. Draw a closed shape with an inside."), at, vec![*uuid], layer));
        return None;
    }
    let bbox = polygon.bbox(0);
    let middle = V2::new(bbox.x() + (bbox.width() / 2) as i32, bbox.y() + (bbox.height() / 2) as i32);
    Some(Drawn { polygon, layer, middle })
}

fn overlaps(a: &ShapePolySet, b: &ShapePolySet) -> f64 {
    let mut intersection = a.clone_drop_triangulation();
    intersection.boolean_intersection(b);
    intersection.area()
}

fn flexible_material(material: &str) -> bool {
    let lower = material.to_lowercase();
    if lower.contains("polyimide") || lower.contains("kapton") || lower.contains("lcp") || lower.contains("pet") || lower.contains("flex") {
        return true;
    }
    lower.split(|c: char| !c.is_alphanumeric()).any(|word| word == "pi")
}

impl Layout {
    pub fn new(board: &Board, flex: &RigidFlex) -> Layout {
        let mut problems = Vec::new();
        let (closed, board_polygon) = board_polygon_outlines(board, false);
        if !closed {
            problems.push(Finding::error("the board outline is not closed. Close the Edge.Cuts outline.".to_string(), V2::ZERO, Vec::new(), EDGE_CUTS));
        }
        let base = Stack::base(board);
        let mut areas: Vec<Area> = Vec::new();
        let mut region_polygons: Vec<Option<(usize, Drawn)>> = Vec::new();
        for (index, region) in flex.regions.iter().enumerate() {
            let Some(drawn) = outline_of(board, &region.outline, &region.name, &mut problems) else {
                region_polygons.push(None);
                continue;
            };
            region_polygons.push(Some((index, drawn)));
        }
        let mut stacks: Vec<Option<Stack>> = vec![None; flex.regions.len()];
        for (index, region) in flex.regions.iter().enumerate() {
            match Stack::of(board, region) {
                Ok(stack) => stacks[index] = Some(stack),
                Err(error) => {
                    let at = region_polygons.iter().flatten().find(|(at, _)| *at == index).map(|(_, drawn)| drawn.middle).unwrap_or(V2::ZERO);
                    problems.push(Finding::error(format!("{}: {error}", region.name), at, vec![region.outline], DWGS_USER));
                }
            }
        }
        for (index, drawn) in region_polygons.iter().flatten() {
            let region = &flex.regions[*index];
            if overlaps(&drawn.polygon, &board_polygon) <= 0.0 {
                problems.push(Finding::error(format!("{} lies outside the board.", region.name), drawn.middle, vec![region.outline], drawn.layer));
                continue;
            }
            let Some(stack) = stacks[*index].clone() else { continue };
            if region.kind == Kind::Flex {
                let dielectrics: Vec<&str> = stack.slabs.iter().filter(|slab| matches!(slab.part, super::stack::Part::Dielectric(_))).map(|slab| slab.material.as_str()).collect();
                if !dielectrics.is_empty() && !dielectrics.iter().any(|material| flexible_material(material)) {
                    problems.push(Finding::warning(format!("{}: the dielectric {} does not name a flexible material (polyimide, Kapton, LCP, PET).", region.name, dielectrics.join(", ")), drawn.middle, vec![region.outline], drawn.layer));
                }
                let topmost = stack.slabs.iter().reduce(|a, b| if a.high >= b.high { a } else { b });
                let top_exposed = region.top_cover.is_empty() && topmost.is_some_and(|slab| matches!(slab.part, super::stack::Part::Layer(layer) if layer.is_copper()));
                if top_exposed {
                    problems.push(Finding::warning(format!("{}: the top copper is exposed; give a top cover.", region.name), drawn.middle, vec![region.outline], drawn.layer));
                }
                let bottommost = stack.slabs.iter().reduce(|a, b| if a.low <= b.low { a } else { b });
                let bottom_exposed = region.bottom_cover.is_empty() && bottommost.is_some_and(|slab| matches!(slab.part, super::stack::Part::Layer(layer) if layer.is_copper()));
                if bottom_exposed {
                    problems.push(Finding::warning(format!("{}: the bottom copper is exposed; give a bottom cover.", region.name), drawn.middle, vec![region.outline], drawn.layer));
                }
            }
            areas.push(Area { region: *index, polygon: drawn.polygon.clone_drop_triangulation(), stack, layer: drawn.layer });
        }
        for first in 0..region_polygons.len() {
            for second in first + 1..region_polygons.len() {
                let (Some((ai, a)), Some((bi, b))) = (&region_polygons[first], &region_polygons[second]) else { continue };
                let area = overlaps(&a.polygon, &b.polygon);
                if area > OVERLAP_NM2 {
                    problems.push(Finding::error(format!("{} and {} overlap by {:.3} mm².", flex.regions[*ai].name, flex.regions[*bi].name, area / 1e12), a.middle, vec![flex.regions[*ai].outline, flex.regions[*bi].outline], a.layer));
                    continue;
                }
                let touching = if area > 0.0 {
                    true
                } else {
                    let mut inflated = a.polygon.clone_drop_triangulation();
                    inflated.inflate(2, crate::geom::corner_strategy::CornerStrategy::RoundAllCorners, 1000, false);
                    overlaps(&inflated, &b.polygon) > 0.0
                };
                if touching && let (Some(sa), Some(sb)) = (&stacks[*ai], &stacks[*bi]) {
                    let shared = sa.slabs.iter().any(|slab| matches!(slab.part, super::stack::Part::Layer(_) | super::stack::Part::Dielectric(_)) && sb.slabs.iter().any(|other| other.part == slab.part));
                    if !shared {
                        problems.push(Finding::error(format!("{} and {} touch but share no stack item; a rigid-flex transition needs a shared layer.", flex.regions[*ai].name, flex.regions[*bi].name), a.middle, vec![flex.regions[*ai].outline, flex.regions[*bi].outline], a.layer));
                    }
                }
            }
        }
        let mut patches = Vec::new();
        for (index, stiffener) in flex.stiffeners.iter().enumerate() {
            let Some(drawn) = outline_of(board, &stiffener.outline, &stiffener.name, &mut problems) else { continue };
            if overlaps(&drawn.polygon, &board_polygon) <= 0.0 {
                problems.push(Finding::error(format!("{} lies outside the board.", stiffener.name), drawn.middle, vec![stiffener.outline], drawn.layer));
                continue;
            }
            patches.push(Patch { stiffener: index, polygon: drawn.polygon.clone_drop_triangulation(), layer: drawn.layer });
        }
        let mut bands: Vec<Band> = Vec::new();
        for (index, bend) in flex.bends.iter().enumerate() {
            let Some(line) = find_shape(board, &bend.line) else {
                problems.push(Finding::error(format!("{} has lost its line. Draw a line and choose it again.", bend.name), V2::ZERO, vec![bend.line], DWGS_USER));
                continue;
            };
            if line.base.shape != ShapeType::Segment {
                problems.push(Finding::error(format!("{}: the line is not a straight graphic line.", bend.name), line.base.start, vec![bend.line], line.layer));
                continue;
            }
            if line.layer.is_copper() || line.layer == EDGE_CUTS || !user_layer(line.layer) {
                problems.push(Finding::error(format!("{}: the line lies on {}, which is not a user layer.", bend.name, line.layer.name()), line.base.start, vec![bend.line], line.layer));
                continue;
            }
            let (a, b) = (line.base.start, line.base.end);
            let length = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
            if length == 0.0 {
                problems.push(Finding::error(format!("{}: the line has zero length.", bend.name), a, vec![bend.line], line.layer));
                continue;
            }
            let middle = V2::new(((a.x as i64 + b.x as i64) / 2) as i32, ((a.y as i64 + b.y as i64) / 2) as i32);
            let holding: Vec<usize> = areas.iter().enumerate().filter(|(_, area)| flex.regions[area.region].kind == Kind::Flex && area.polygon.contains(middle, -1, 0, false)).map(|(at, _)| at).collect();
            if holding.len() != 1 {
                problems.push(Finding::error(format!("{}: the middle of the line is not inside a single flex region.", bend.name), middle, vec![bend.line], line.layer));
                continue;
            }
            let area_index = holding[0];
            let region = &flex.regions[areas[area_index].region];
            let stack = &areas[area_index].stack;
            let neutral = neutral_radius(stack, f64::from(bend.radius), bend.angle > 0.0);
            let width = arc_length(neutral, bend.angle);
            let (ux, uy) = ((b.x - a.x) as f64 / length, (b.y - a.y) as f64 / length);
            let (nx, ny) = (-uy, ux);
            let half_along = length / 2.0 + 50_000.0;
            let half_across = width / 2.0;
            let corner = |along: f64, across: f64| {
                let x = middle.x as f64 + ux * along + nx * across;
                let y = middle.y as f64 + uy * along + ny * across;
                V2::new(x.round() as i32, y.round() as i32)
            };
            let rectangle = polygon_of_chain(&[corner(-half_along, -half_across), corner(half_along, -half_across), corner(half_along, half_across), corner(-half_along, half_across)]);
            let mut inside = rectangle.clone_drop_triangulation();
            inside.boolean_intersection(&board_polygon);
            let mut outside = inside.clone_drop_triangulation();
            outside.boolean_subtract(&areas[area_index].polygon);
            let excess = outside.area();
            let mut failed = false;
            if excess > OVERLAP_NM2 {
                let too_wide = excess / (2.0 * half_along);
                problems.push(Finding::error(format!("{}: the bend leaves {} by {:.3} mm²; the band is {:.3} mm too wide for the region.", bend.name, region.name, excess / 1e12, too_wide / 1e6), middle, vec![bend.line, region.outline], line.layer));
                failed = true;
            }
            for other in &bands {
                let overlap = overlaps(&rectangle, &other.polygon);
                if overlap > 0.0 {
                    problems.push(Finding::error(format!("{} overlaps {}.", bend.name, flex.bends[other.bend].name), middle, vec![bend.line, flex.bends[other.bend].line], line.layer));
                    failed = true;
                }
            }
            for patch in &patches {
                if overlaps(&rectangle, &patch.polygon) > 0.0 {
                    problems.push(Finding::error(format!("{} overlaps {}.", bend.name, flex.stiffeners[patch.stiffener].name), middle, vec![bend.line, flex.stiffeners[patch.stiffener].outline], line.layer));
                    failed = true;
                }
            }
            if !failed {
                bands.push(Band { bend: index, area: area_index, polygon: rectangle, a, b, width, neutral_radius: neutral, angle: bend.angle, neutral_z: stack.neutral(), line: bend.line, line_layer: line.layer, name: bend.name.clone() });
            }
        }
        Layout { areas, patches, bands, problems, board: board_polygon, base }
    }
}

pub fn transition_edges(region: &ShapePolySet, board: &ShapePolySet) -> Vec<Seg> {
    let boundary = board.collect_segments(board.citerate_segments_with_holes());
    let mut segments = Vec::new();
    for edge in region.collect_segments(region.citerate_segments_with_holes()) {
        let mut ends = vec![edge.a, edge.b];
        for line in &boundary {
            if let Some(point) = edge.intersect(line, false, false) {
                ends.push(point);
            } else {
                ends.extend([line.a, line.b].into_iter().filter(|&point| edge.contains(point)));
            }
        }
        ends.sort_unstable_by_key(|&p| edge.tcoef(p));
        ends.dedup();
        for pair in ends.windows(2) {
            let part = Seg::new(pair[0], pair[1]);
            let middle = part.center();
            if board.contains(middle, -1, 0, false) && !boundary.iter().any(|line| line.contains(middle)) {
                segments.push(part);
            }
        }
    }
    segments
}

pub(crate) fn bend_name(layout: &Layout, band: usize) -> String {
    layout.bands.get(band).map(|band| band.name.clone()).unwrap_or_else(|| "Bend".to_string())
}

pub(crate) fn outline_layer(layout: &Layout, region: usize) -> PcbLayerId {
    layout.areas.iter().find(|area| area.region == region).map(|area| area.layer).unwrap_or(DWGS_USER)
}

pub(crate) fn stiffener_layer(layout: &Layout, stiffener: usize) -> PcbLayerId {
    layout.patches.iter().find(|patch| patch.stiffener == stiffener).map(|patch| patch.layer).unwrap_or(DWGS_USER)
}
