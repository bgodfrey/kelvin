// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes3D/layer_item_3d.cpp.

use std::sync::Arc;

use kelvin_engine::pcb::model3d::viewer::board_item_ref::BoardItemRef;
use kelvin_engine::pcb::model3d::viewer::object_2d::RaySeg2d;

use crate::model3d::glm::{add, at_height, length, scale, sub, Vec3};
use crate::model3d::raytracing::bbox_2d::BoundingBox2d;
use crate::model3d::raytracing::bbox_3d::BoundingBox3d;
use crate::model3d::raytracing::container_2d::LayerItem2d;
use crate::model3d::raytracing::fastmath::{next_float_down, next_float_up};
use crate::model3d::raytracing::hit_info::HitInfo;
use crate::model3d::raytracing::object_3d::{Object3d, Shape3d};
use crate::model3d::raytracing::ray::Ray;
use crate::model3d::raytracing::shapes_2d::Object2dTraced;

const BEVEL_EXTENT_FACTOR: f32 = 1.0 / 16.0;

#[derive(Debug, Clone)]
pub enum Item2d {
    Single(Arc<Object2dTraced>),
    Csg(Box<LayerItem2d>),
}

impl Item2d {
    pub fn board_item(&self) -> Option<BoardItemRef> {
        match self {
            Item2d::Single(object) => object.board_item,
            Item2d::Csg(item) => item.object_a.board_item(),
        }
    }

    pub fn bbox(&self) -> BoundingBox2d {
        match self {
            Item2d::Single(object) => object.bbox,
            Item2d::Csg(item) => item.bbox,
        }
    }

    pub fn centroid(&self) -> [f32; 2] {
        match self {
            Item2d::Single(object) => object.centroid,
            Item2d::Csg(item) => item.centroid,
        }
    }

    pub fn is_point_inside(&self, point: [f32; 2]) -> bool {
        match self {
            Item2d::Single(object) => object.is_point_inside(point),
            Item2d::Csg(item) => item.is_point_inside(point),
        }
    }

    pub fn intersect(&self, seg_ray: &RaySeg2d) -> Option<(f32, [f32; 2])> {
        match self {
            Item2d::Single(object) => object.intersect(seg_ray),
            Item2d::Csg(item) => item.intersect(seg_ray),
        }
    }

    pub fn intersects(&self, bbox: &BoundingBox2d) -> bool {
        match self {
            Item2d::Single(object) => object.intersects(bbox),
            Item2d::Csg(item) => item.intersects(bbox),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LayerItem {
    pub object_2d: Item2d,
    pub diffuse_color: Vec3,
    pub bevel_thickness_3du: f32,
}

struct PlaneHits {
    t_top: f32,
    t_bot: f32,
    hit_top: bool,
    hit_bot: bool,
}

fn glm_mix(x: Vec3, y: Vec3, a: f32) -> Vec3 {
    add(scale(x, 1.0 - a), scale(y, a))
}

impl LayerItem {
    pub fn object(object_2d: Item2d, z_min: f32, z_max: f32, bevel_thickness_3du: f32) -> Object3d {
        let mut bbox_2d = object_2d.bbox();
        bbox_2d.scale_next_up();
        bbox_2d.scale_next_up();
        let mut bbox = BoundingBox3d::new(at_height(bbox_2d.min, z_min), at_height(bbox_2d.max, z_max));
        bbox.scale_next_up();
        bbox.scale(1.0001);
        let [centroid_2d_x, centroid_2d_y] = object_2d.centroid();
        let centroid = [centroid_2d_x, centroid_2d_y, (z_max + z_min) * 0.5];
        let board_item = object_2d.board_item();
        let mut object = Object3d::new(Shape3d::LayerItem(LayerItem { object_2d, diffuse_color: [0.0; 3], bevel_thickness_3du }), bbox, centroid);
        object.board_item = board_item;
        object
    }

    fn plane_hits(bbox: &BoundingBox3d, ray: &Ray, t_bbox_start: f32) -> PlaneHits {
        let mut hits = PlaneHits { t_top: f32::MAX, t_bot: f32::MAX, hit_top: false, hit_bot: false };
        if ray.dir[2].abs() > f32::EPSILON {
            hits.t_bot = (bbox.min[2] - ray.origin[2]) * ray.inv_dir[2];
            hits.t_top = (bbox.max[2] - ray.origin[2]) * ray.inv_dir[2];
            let t_bbox_start_adjusted = next_float_up(t_bbox_start);
            if hits.t_bot > f32::EPSILON {
                hits.hit_bot = hits.t_bot <= t_bbox_start_adjusted;
                hits.t_bot = next_float_down(hits.t_bot);
            }
            if hits.t_top > f32::EPSILON {
                hits.hit_top = hits.t_top <= t_bbox_start_adjusted;
                hits.t_top = next_float_down(hits.t_top);
            }
        }
        hits
    }

    fn plane_point(ray: &Ray, t: f32) -> [f32; 2] {
        [ray.origin[0] + ray.dir[0] * t, ray.origin[1] + ray.dir[1] * t]
    }

    fn face_result(&self, hit_top: bool, hit_bot: bool, hits: &PlaneHits, top_point: [f32; 2], bot_point: [f32; 2], both: bool) -> Option<(bool, f32)> {
        let top = |hits: &PlaneHits| (self.object_2d.is_point_inside(top_point), hits.t_top, true);
        let bottom = |hits: &PlaneHits| (self.object_2d.is_point_inside(bot_point), hits.t_bot, false);
        let (inside, t, is_top) = if both {
            if hits.t_bot < hits.t_top { bottom(hits) } else { top(hits) }
        } else if hit_top {
            if hits.t_top < hits.t_bot { top(hits) } else { return None }
        } else if hit_bot {
            if hits.t_bot < hits.t_top { bottom(hits) } else { return None }
        } else {
            return None;
        };
        inside.then_some((is_top, t))
    }

    pub fn intersect(&self, object: &Object3d, index: usize, ray: &Ray, hit_info: &mut HitInfo) -> bool {
        let bbox = &object.bbox;
        let Some((t_bbox_start, t_bbox_end)) = bbox.intersect_range(ray) else { return false };
        if t_bbox_start >= hit_info.t_hit {
            return false;
        }
        if (t_bbox_start - t_bbox_end).abs() <= f32::EPSILON {
            return false;
        }
        if bbox.inside_point(ray.origin) {
            return false;
        }
        let hits = LayerItem::plane_hits(bbox, ray, t_bbox_start);
        let top_hit_point = if hits.hit_top { LayerItem::plane_point(ray, hits.t_top) } else { [0.0; 2] };
        let bot_hit_point = if hits.hit_bot { LayerItem::plane_point(ray, hits.t_bot) } else { [0.0; 2] };
        if let Some((is_top, t)) = self.face_result(hits.hit_top, hits.hit_bot, &hits, top_hit_point, bot_hit_point, hits.hit_top && hits.hit_bot) {
            if t < hit_info.t_hit {
                hit_info.t_hit = t;
                hit_info.hit_point = ray.at(t);
                hit_info.hit_normal = [0.0, 0.0, if is_top { 1.0 } else { -1.0 }];
                hit_info.hit_object = Some(index);
                let mut normal = hit_info.hit_normal;
                object.material.generate(&mut normal, ray, hit_info);
                hit_info.hit_normal = normal;
                return true;
            }
            return false;
        }
        let box_hit_point_start = ray.at(t_bbox_start);
        let box_hit_point_end = ray.at(t_bbox_end);
        let ray_seg = RaySeg2d::new([box_hit_point_start[0], box_hit_point_start[1]], [box_hit_point_end[0], box_hit_point_end[1]]);
        if let Some((t_out, out_normal)) = self.object_2d.intersect(&ray_seg) {
            let hit_point = add(box_hit_point_start, scale(sub(box_hit_point_end, box_hit_point_start), t_out));
            let t = length(sub(hit_point, ray.origin));
            if t < hit_info.t_hit {
                hit_info.t_hit = t;
                hit_info.hit_point = hit_point;
                hit_info.hit_object = Some(index);
                let z_normal_dir = if hits.hit_top {
                    1.0
                } else if hits.hit_bot {
                    -1.0
                } else {
                    0.0
                };
                if out_normal[0] == 0.0 && out_normal[1] == 0.0 {
                    hit_info.hit_normal = [0.0, 0.0, z_normal_dir];
                } else {
                    let mut z_bend = 0.0;
                    if hits.hit_top || hits.hit_bot {
                        let z_distance_to_top_or_bot = if hits.hit_top { bbox.max[2] - hit_point[2] } else { hit_point[2] - bbox.min[2] };
                        let bevel_thickness = self.bevel_thickness_3du.max(bbox.extent()[2] * BEVEL_EXTENT_FACTOR);
                        if z_distance_to_top_or_bot > 0.0 && z_distance_to_top_or_bot < bevel_thickness {
                            z_bend = (bevel_thickness - z_distance_to_top_or_bot) / bevel_thickness;
                        }
                    }
                    hit_info.hit_normal = glm_mix(at_height(out_normal, 0.0), [0.0, 0.0, z_normal_dir], z_bend);
                }
                let mut normal = hit_info.hit_normal;
                object.material.generate(&mut normal, ray, hit_info);
                hit_info.hit_normal = normal;
                return true;
            }
        }
        false
    }

    pub fn intersect_p(&self, object: &Object3d, ray: &Ray, max_distance: f32) -> bool {
        let bbox = &object.bbox;
        let Some((mut t_bbox_start, mut t_bbox_end)) = bbox.intersect_range(ray) else { return false };
        if t_bbox_start > max_distance || (t_bbox_start - t_bbox_end).abs() < f32::EPSILON {
            return false;
        }
        let hits = LayerItem::plane_hits(bbox, ray, t_bbox_start);
        t_bbox_start = next_float_down(t_bbox_start);
        t_bbox_end = next_float_up(t_bbox_end);
        let top_hit_point = if hits.hit_top { LayerItem::plane_point(ray, hits.t_top) } else { [0.0; 2] };
        let bot_hit_point = if hits.hit_bot { LayerItem::plane_point(ray, hits.t_bot) } else { [0.0; 2] };
        if hits.hit_top && hits.hit_bot {
            let (inside, t) = if hits.t_bot < hits.t_top { (self.object_2d.is_point_inside(bot_hit_point), hits.t_bot) } else { (self.object_2d.is_point_inside(top_hit_point), hits.t_top) };
            if inside {
                return t < max_distance;
            }
        } else if hits.hit_top {
            if hits.t_top < hits.t_bot && self.object_2d.is_point_inside(top_hit_point) {
                return hits.t_top < max_distance;
            }
        } else if hits.hit_bot && hits.t_bot < hits.t_top && self.object_2d.is_point_inside(bot_hit_point) {
            return hits.t_bot < max_distance;
        }
        let box_hit_point_start = ray.at(t_bbox_start);
        let box_hit_point_end = ray.at(t_bbox_end);
        let ray_seg = RaySeg2d::new([box_hit_point_start[0], box_hit_point_start[1]], [box_hit_point_end[0], box_hit_point_end[1]]);
        if let Some((t_out, _)) = self.object_2d.intersect(&ray_seg) {
            let hit_point = add(box_hit_point_start, scale(sub(box_hit_point_end, box_hit_point_start), t_out));
            let t = length(sub(hit_point, ray.origin));
            return t < max_distance && t > f32::EPSILON;
        }
        false
    }

    pub fn intersects(&self, object: &Object3d, bbox: &BoundingBox3d) -> bool {
        if !object.bbox.intersects(bbox) {
            return false;
        }
        let bbox_2d = BoundingBox2d::new([bbox.min[0], bbox.min[1]], [bbox.max[0], bbox.max[1]]);
        self.object_2d.intersects(&bbox_2d)
    }
}
