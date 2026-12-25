// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes2D/polygon_2d.cpp (POLYGON_2D, DUMMY_BLOCK_2D and
// ConvertPolygonToBlocks).

use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::model3d::viewer::object_2d::RaySeg2d;

use super::bbox_2d::BoundingBox2d;
use super::shapes_2d::{Object2dTraced, Shape2d};

type Vec2 = [f32; 2];

const MAX_NR_DIVISIONS: u32 = 96;

#[derive(Debug, Clone, Copy, Default)]
pub struct PolySegment {
    pub start: Vec2,
    pub inv_jy_minus_iy: f32,
    pub jx_minus_ix: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SegmentWithNormals {
    pub start: Vec2,
    pub precalc_slope: Vec2,
    pub normal_start: Vec2,
    pub normal_end: Vec2,
}

#[derive(Debug, Clone, Default)]
pub struct OutersAndHoles {
    pub outers: Vec<Vec<PolySegment>>,
    pub holes: Vec<Vec<PolySegment>>,
}

#[derive(Debug, Clone)]
pub struct PolygonShape {
    pub open_segments: Vec<SegmentWithNormals>,
    pub outers_and_holes: OutersAndHoles,
}

fn normalize([vx, vy]: Vec2) -> Vec2 {
    let inverse_length = 1.0 / (vx * vx + vy * vy).sqrt();
    [vx * inverse_length, vy * inverse_length]
}

fn dot([ax, ay]: Vec2, [bx, by]: Vec2) -> f32 {
    ax * bx + ay * by
}

pub fn polygon_is_point_inside(segments: &[PolySegment], [point_x, point_y]: Vec2) -> bool {
    let mut odd_nodes = false;
    let mut j = segments.len() - 1;
    for i in 0..segments.len() {
        let poly_jy = segments[j].start[1];
        let poly_iy = segments[i].start[1];
        if (poly_iy <= point_y && poly_jy >= point_y) || (poly_jy <= point_y && poly_iy >= point_y) {
            let poly_jx = segments[j].start[0];
            let poly_ix = segments[i].start[0];
            if poly_ix <= point_x || poly_jx <= point_x {
                odd_nodes ^= (poly_ix + ((point_y - poly_iy) * segments[i].inv_jy_minus_iy) * segments[i].jx_minus_ix) < point_x;
            }
        }
        j = i;
    }
    odd_nodes
}

impl PolygonShape {
    pub fn object(open_segments: Vec<SegmentWithNormals>, outers_and_holes: OutersAndHoles) -> Object2dTraced {
        let mut bbox = BoundingBox2d::reset();
        for outer in &outers_and_holes.outers {
            for segment in outer {
                bbox.union_point(segment.start);
            }
        }
        bbox.scale_next_up();
        let centroid = bbox.center();
        Object2dTraced { shape: Shape2d::Polygon(Box::new(PolygonShape { open_segments, outers_and_holes })), bbox, centroid, board_item: None }
    }

    pub fn intersect(&self, seg: &RaySeg2d) -> Option<(f32, Vec2)> {
        let mut hit: Option<(usize, f32, f32)> = None;
        for (index, open) in self.open_segments.iter().enumerate() {
            let [sx, sy] = open.precalc_slope;
            let [qx, qy] = open.start;
            let rxs = seg.end_minus_start[0] * sy - seg.end_minus_start[1] * sx;
            if rxs.abs() > f32::EPSILON {
                let inv_rxs = 1.0 / rxs;
                let [pq_x, pq_y] = [qx - seg.start[0], qy - seg.start[1]];
                let t = (pq_x * sy - pq_y * sx) * inv_rxs;
                if !(0.0..=1.0).contains(&t) {
                    continue;
                }
                let u = (pq_x * seg.end_minus_start[1] - pq_y * seg.end_minus_start[0]) * inv_rxs;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                if hit.is_none_or(|(_, hit_t, _)| t <= hit_t) {
                    hit = Some((index, t, u));
                }
            }
        }
        hit.map(|(index, t, u)| {
            let open = &self.open_segments[index];
            let [start_x, start_y] = open.normal_start;
            let end = open.normal_end;
            (t, normalize([start_x * u + end[0] * (1.0 - u), start_y * u + end[1] * (1.0 - u)]))
        })
    }

    pub fn is_point_inside(&self, point: Vec2) -> bool {
        for hole in &self.outers_and_holes.holes {
            if !hole.is_empty() && polygon_is_point_inside(hole, point) {
                return false;
            }
        }
        for outer in &self.outers_and_holes.outers {
            if !outer.is_empty() && polygon_is_point_inside(outer, point) {
                return true;
            }
        }
        false
    }
}

pub fn dummy_block(bbox_in: BoundingBox2d) -> Object2dTraced {
    let mut bbox = BoundingBox2d::new(bbox_in.min, bbox_in.max);
    bbox.scale_next_up();
    let centroid = bbox.center();
    Object2dTraced { shape: Shape2d::DummyBlock, bbox, centroid, board_item: None }
}

fn intersect_edge(segment: &SegmentWithNormals, [start_x, start_y]: Vec2, end: Vec2) -> bool {
    let r = [end[0] - start_x, end[1] - start_y];
    let [sx, sy] = segment.precalc_slope;
    let [qx, qy] = segment.start;
    let rxs = r[0] * sy - r[1] * sx;
    if rxs.abs() > f32::EPSILON {
        let inv_rxs = 1.0 / rxs;
        let [pq_x, pq_y] = [qx - start_x, qy - start_y];
        let t = (pq_x * sy - pq_y * sx) * inv_rxs;
        if !(0.0..=1.0).contains(&t) {
            return false;
        }
        let u = (pq_x * r[1] - pq_y * r[0]) * inv_rxs;
        return (0.0..=1.0).contains(&u);
    }
    false
}

fn extract_paths_from(seg_list: &[SegmentWithNormals], bbox: &BoundingBox2d) -> Vec<SegmentWithNormals> {
    let p1 = [bbox.min[0], bbox.min[1]];
    let p2 = [bbox.max[0], bbox.min[1]];
    let p3 = [bbox.max[0], bbox.max[1]];
    let p4 = [bbox.min[0], bbox.max[1]];
    let mut out = Vec::new();
    let mut j = seg_list.len() - 1;
    for i in 0..seg_list.len() {
        if bbox.inside_point(seg_list[i].start) || bbox.inside_point(seg_list[j].start) {
            out.push(seg_list[i]);
        } else {
            let segment_bbox = BoundingBox2d::new(seg_list[i].start, seg_list[j].start);
            if bbox.intersects(&segment_bbox) {
                let seg = &seg_list[i];
                if intersect_edge(seg, p1, p2) || intersect_edge(seg, p2, p3) || intersect_edge(seg, p3, p4) || intersect_edge(seg, p4, p1) {
                    out.push(*seg);
                }
            }
        }
        j = i;
    }
    out
}

fn polygon_convert(path: &ShapeLineChain, biu_to_3d_units_scale: f32) -> Vec<PolySegment> {
    let mut out: Vec<PolySegment> = (0..path.point_count())
        .map(|index| {
            let a = path.cpoint(index);
            PolySegment { start: [a.x as f32 * biu_to_3d_units_scale, -(a.y as f32) * biu_to_3d_units_scale], ..PolySegment::default() }
        })
        .collect();
    let mut j = out.len() - 1;
    for i in 0..out.len() {
        out[i].inv_jy_minus_iy = 1.0 / (out[j].start[1] - out[i].start[1]);
        out[i].jx_minus_ix = out[j].start[0] - out[i].start[0];
        j = i;
    }
    out
}

pub fn convert_polygon_to_blocks(main_path: &ShapePolySet, dst_container: &mut Vec<Object2dTraced>, biu_to_3d_units_scale: f32, div_factor: f32, poly_index: i32) {
    let path = main_path.coutline(poly_index);
    let path_bounds = path.bbox(0);
    let mut bbox = BoundingBox2d::reset();
    let mut segments_and_normals: Vec<SegmentWithNormals> = Vec::with_capacity(path.point_count() as usize);
    let mut segments: Vec<PolySegment> = Vec::with_capacity(path.point_count() as usize);
    let mut prev_point = [0.0f32; 2];
    for i in 0..path.point_count() {
        let a = path.cpoint(i);
        let point = [a.x as f32 * biu_to_3d_units_scale, -(a.y as f32) * biu_to_3d_units_scale];
        if i == 0 || (prev_point[0] - point[0]).abs() > f32::EPSILON || (prev_point[1] - point[1]).abs() > f32::EPSILON {
            prev_point = point;
            bbox.union_point(point);
            segments_and_normals.push(SegmentWithNormals { start: point, ..SegmentWithNormals::default() });
            segments.push(PolySegment { start: point, ..PolySegment::default() });
        }
    }
    bbox.scale_next_up();
    let count = segments_and_normals.len();
    let mut tmp_segment_normals = vec![[0.0f32; 2]; count];
    let mut med_of_the_squares_segment_length = 0.0f32;
    let mut j = count - 1;
    for i in 0..count {
        let slope = [segments_and_normals[j].start[0] - segments_and_normals[i].start[0], segments_and_normals[j].start[1] - segments_and_normals[i].start[1]];
        segments_and_normals[i].precalc_slope = slope;
        segments[i].inv_jy_minus_iy = 1.0 / (segments_and_normals[j].start[1] - segments_and_normals[i].start[1]);
        segments[i].jx_minus_ix = segments_and_normals[j].start[0] - segments_and_normals[i].start[0];
        tmp_segment_normals[i] = normalize([slope[1], -slope[0]]);
        med_of_the_squares_segment_length += slope[0] * slope[0] + slope[1] * slope[1];
        j = i;
    }
    med_of_the_squares_segment_length /= count as f32;
    med_of_the_squares_segment_length = med_of_the_squares_segment_length.sqrt();
    let mut j = count - 1;
    for i in 0..count {
        let normal_before_seg = tmp_segment_normals[j];
        let normal_seg = tmp_segment_normals[i];
        let normal_after_seg = tmp_segment_normals[(i + 1) % count];
        let dot_before = dot(normal_before_seg, normal_seg);
        let dot_after = dot(normal_after_seg, normal_seg);
        segments_and_normals[i].normal_start = if dot_before < 0.7 {
            normal_seg
        } else {
            normalize([normal_before_seg[0] * dot_before + normal_seg[0], normal_before_seg[1] * dot_before + normal_seg[1]])
        };
        segments_and_normals[i].normal_end = if dot_after < 0.7 {
            normal_seg
        } else {
            normalize([normal_after_seg[0] * dot_after + normal_seg[0], normal_after_seg[1] * dot_after + normal_seg[1]])
        };
        j = i;
    }
    let [extent_x, extent_y] = bbox.extent();
    let grid_divisions: [u32; 2] = if div_factor < 0.0 {
        [1, 1]
    } else {
        let div_factor = if div_factor <= f32::EPSILON { med_of_the_squares_segment_length } else { div_factor };
        [((extent_x / div_factor) as u32).clamp(1, MAX_NR_DIVISIONS), ((extent_y / div_factor) as u32).clamp(1, MAX_NR_DIVISIONS)]
    };
    let block_advance = [extent_x / grid_divisions[0] as f32, extent_y / grid_divisions[1] as f32];
    let left_to_right_inc = (path_bounds.right() - path_bounds.left()) / grid_divisions[0] as i32;
    let top_to_bottom_inc = (path_bounds.bottom() - path_bounds.top()) / grid_divisions[1] as i32;
    let mut top_to_bottom = path_bounds.top();
    let mut block_y = bbox.max[1];
    for _ in 0..grid_divisions[1] {
        let mut left_to_right = path_bounds.left();
        let mut block_x = bbox.min[0];
        for _ in 0..grid_divisions[0] {
            let mut block_box = BoundingBox2d::new([block_x, block_y - block_advance[1]], [block_x + block_advance[0], block_y]);
            block_box.scale_next_up();
            block_box.scale_next_up();
            block_box.scale_next_up();
            let extracted_segments = extract_paths_from(&segments_and_normals, &block_box);
            if extracted_segments.is_empty() {
                let p1 = [block_box.min[0], block_box.min[1]];
                let p2 = [block_box.max[0], block_box.min[1]];
                let p3 = [block_box.max[0], block_box.max[1]];
                let p4 = [block_box.min[0], block_box.max[1]];
                if polygon_is_point_inside(&segments, p1) || polygon_is_point_inside(&segments, p2) || polygon_is_point_inside(&segments, p3) || polygon_is_point_inside(&segments, p4) {
                    dst_container.push(dummy_block(block_box));
                }
            } else {
                let mut sub_block_poly = ShapePolySet::new();
                let sub_block = ShapeLineChain::from_points(
                    &[
                        V2::new(left_to_right, top_to_bottom),
                        V2::new(left_to_right + left_to_right_inc, top_to_bottom),
                        V2::new(left_to_right + left_to_right_inc, top_to_bottom + top_to_bottom_inc),
                        V2::new(left_to_right, top_to_bottom + top_to_bottom_inc),
                    ],
                    true,
                );
                sub_block_poly.add_outline(&sub_block);
                let mut solution = ShapePolySet::new();
                solution.boolean_intersection_from(main_path, &sub_block_poly);
                let mut outers_and_holes = OutersAndHoles::default();
                for idx in 0..solution.outline_count() {
                    outers_and_holes.outers.push(polygon_convert(solution.coutline(idx), biu_to_3d_units_scale));
                    for hole_idx in 0..solution.hole_count(idx) {
                        outers_and_holes.holes.push(polygon_convert(solution.chole(idx, hole_idx), biu_to_3d_units_scale));
                    }
                }
                if !outers_and_holes.outers.is_empty() {
                    dst_container.push(PolygonShape::object(extracted_segments, outers_and_holes));
                }
            }
            block_x += block_advance[0];
            left_to_right += left_to_right_inc;
        }
        block_y -= block_advance[1];
        top_to_bottom += top_to_bottom_inc;
    }
}
