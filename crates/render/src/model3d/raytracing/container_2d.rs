// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/accelerators/container_2d.cpp (CONTAINER_2D_BASE and
// BVH_CONTAINER_2D) and of raytracing/shapes2D/layer_item_2d.cpp (LAYER_ITEM_2D).

use std::sync::Arc;

use kelvin_engine::pcb::model3d::viewer::object_2d::RaySeg2d;

use super::bbox_2d::BoundingBox2d;
use super::shapes_2d::Object2dTraced;
use super::shapes_3d::layer_item::Item2d;

const BVH_CONTAINER2D_MAX_OBJ_PER_LEAF: usize = 4;

#[derive(Debug, Clone, Default)]
pub struct Container2d {
    pub objects: Vec<Arc<Object2dTraced>>,
    pub bbox: BoundingBox2d,
}

impl Container2d {
    pub fn new() -> Container2d {
        Container2d::default()
    }

    pub fn add(&mut self, object: Object2dTraced) {
        self.bbox.union(&object.bbox);
        self.objects.push(Arc::new(object));
    }

    pub fn clear(&mut self) {
        self.bbox = BoundingBox2d::reset();
        self.objects.clear();
    }
}

#[derive(Debug, Clone)]
struct BvhNode {
    bbox: BoundingBox2d,
    children: Option<[usize; 2]>,
    leaf_list: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct BvhContainer2d {
    pub container: Container2d,
    nodes: Vec<BvhNode>,
    tree: Option<usize>,
}

impl BvhContainer2d {
    pub fn new() -> BvhContainer2d {
        BvhContainer2d::default()
    }

    pub fn add(&mut self, object: Object2dTraced) {
        self.container.add(object);
    }

    pub fn objects(&self) -> &[Arc<Object2dTraced>] {
        &self.container.objects
    }

    pub fn bbox(&self) -> &BoundingBox2d {
        &self.container.bbox
    }

    pub fn clear(&mut self) {
        self.container.clear();
        self.nodes.clear();
        self.tree = None;
    }

    pub fn build_bvh(&mut self) {
        self.nodes.clear();
        self.tree = None;
        if self.container.objects.is_empty() {
            return;
        }
        self.nodes.push(BvhNode { bbox: self.container.bbox, children: None, leaf_list: (0..self.container.objects.len()).collect() });
        self.tree = Some(0);
        self.recursive_build_middle_split(0);
    }

    fn recursive_build_middle_split(&mut self, parent: usize) {
        if self.nodes[parent].leaf_list.len() <= BVH_CONTAINER2D_MAX_OBJ_PER_LEAF {
            return;
        }
        let objects = &self.container.objects;
        let mut list = std::mem::take(&mut self.nodes[parent].leaf_list);
        list.sort_by(|a, b| objects[*a].centroid[0].partial_cmp(&objects[*b].centroid[0]).unwrap_or(std::cmp::Ordering::Equal));
        let half = list.len() / 2;
        let mut left = BvhNode { bbox: BoundingBox2d::reset(), children: None, leaf_list: Vec::new() };
        let mut right = BvhNode { bbox: BoundingBox2d::reset(), children: None, leaf_list: Vec::new() };
        for (position, index) in list.iter().enumerate() {
            let target = if position < half { &mut left } else { &mut right };
            target.bbox.union(&objects[*index].bbox);
            target.leaf_list.push(*index);
        }
        let left_index = self.nodes.len();
        self.nodes.push(left);
        let right_index = self.nodes.len();
        self.nodes.push(right);
        self.nodes[parent].children = Some([left_index, right_index]);
        self.recursive_build_middle_split(left_index);
        self.recursive_build_middle_split(right_index);
    }

    pub fn intersect_any(&self, seg_ray: &RaySeg2d) -> bool {
        self.tree.is_some_and(|root| self.recursive_intersect_any(root, seg_ray))
    }

    fn recursive_intersect_any(&self, node: usize, seg_ray: &RaySeg2d) -> bool {
        let node = &self.nodes[node];
        if node.bbox.inside_point(seg_ray.start) || node.bbox.inside_point(seg_ray.end) || node.bbox.intersect_ray_seg(seg_ray) {
            match node.children {
                None => {
                    for index in &node.leaf_list {
                        let object = &self.container.objects[*index];
                        if object.is_point_inside(seg_ray.start) || object.is_point_inside(seg_ray.end) || object.intersect(seg_ray).is_some() {
                            return true;
                        }
                    }
                }
                Some([left, right]) => {
                    if self.recursive_intersect_any(left, seg_ray) || self.recursive_intersect_any(right, seg_ray) {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn get_intersecting_objects(&self, bbox: &BoundingBox2d) -> Vec<&Arc<Object2dTraced>> {
        let mut out = Vec::new();
        if let Some(root) = self.tree {
            self.recursive_get_list_objects_intersects(root, bbox, &mut out);
        }
        out
    }

    fn recursive_get_list_objects_intersects<'a>(&'a self, node: usize, bbox: &BoundingBox2d, out: &mut Vec<&'a Arc<Object2dTraced>>) {
        let node = &self.nodes[node];
        if node.bbox.intersects(bbox) {
            match node.children {
                None => {
                    for index in &node.leaf_list {
                        let object = &self.container.objects[*index];
                        if object.intersects(bbox) {
                            out.push(object);
                        }
                    }
                }
                Some([left, right]) => {
                    self.recursive_get_list_objects_intersects(left, bbox, out);
                    self.recursive_get_list_objects_intersects(right, bbox, out);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct LayerItem2d {
    pub object_a: Box<Item2d>,
    pub object_b: Vec<Arc<Object2dTraced>>,
    pub bbox: BoundingBox2d,
    pub centroid: [f32; 2],
}

impl LayerItem2d {
    pub fn new(object_a: Arc<Object2dTraced>, object_b: Vec<Arc<Object2dTraced>>) -> LayerItem2d {
        LayerItem2d::from_item(Item2d::Single(object_a), object_b)
    }

    pub fn from_item(object_a: Item2d, object_b: Vec<Arc<Object2dTraced>>) -> LayerItem2d {
        let mut bbox = object_a.bbox();
        bbox.scale_next_up();
        let centroid = bbox.center();
        LayerItem2d { object_a: Box::new(object_a), object_b, bbox, centroid }
    }

    pub fn intersects(&self, bbox: &BoundingBox2d) -> bool {
        self.bbox.intersects(bbox)
    }

    pub fn intersect(&self, seg_ray: &RaySeg2d) -> Option<(f32, [f32; 2])> {
        let mut current_ray_pos = seg_ray.start;
        let mut current_normal = [0.0, 0.0];
        let mut current_ray = seg_ray.clone();
        if !self.object_a.is_point_inside(seg_ray.start) {
            let (tmp_ray_dist, normal) = self.object_a.intersect(seg_ray)?;
            current_normal = normal;
            current_ray_pos = at_normalized(seg_ray, tmp_ray_dist + 0.003);
            current_ray = RaySeg2d::new(current_ray_pos, seg_ray.end);
        }
        for _ in 0..self.object_b.len() * 2 {
            let mut was_crossed_sub_vol = false;
            for object in &self.object_b {
                if object.is_point_inside(current_ray_pos) {
                    let (hit_dist, tmp_normal) = object.intersect(&current_ray)?;
                    if hit_dist > f32::EPSILON {
                        was_crossed_sub_vol = true;
                        current_ray_pos = at_normalized(&current_ray, (hit_dist + 0.0001).min(1.0));
                        current_ray = RaySeg2d::new(current_ray_pos, seg_ray.end);
                        current_normal = [tmp_normal[0] * -1.0, tmp_normal[1] * -1.0];
                    }
                }
            }
            if !was_crossed_sub_vol {
                break;
            }
        }
        let dx = current_ray_pos[0] - seg_ray.start[0];
        let dy = current_ray_pos[1] - seg_ray.start[1];
        let out_t = ((dx * dx + dy * dy).sqrt() / seg_ray.length).max(0.0).min(1.0);
        Some((out_t, current_normal))
    }

    pub fn is_point_inside(&self, point: [f32; 2]) -> bool {
        if self.object_a.is_point_inside(point) {
            return !self.object_b.iter().any(|object| object.is_point_inside(point));
        }
        false
    }
}

fn at_normalized(seg: &RaySeg2d, t: f32) -> [f32; 2] {
    [seg.start[0] + seg.end_minus_start[0] * t, seg.start[1] + seg.end_minus_start[1] * t]
}
