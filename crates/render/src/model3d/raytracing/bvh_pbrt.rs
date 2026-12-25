// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/accelerators/bvh_pbrt.cpp for the split method MIDDLE, the one
// that RENDER_3D_RAYTRACE_BASE::Reload uses (the other split methods and the ray packet traversal have no caller).
// std::partition and std::nth_element of the C++ do not fix the order of equal elements; the tree can differ from
// KiCad's in that order, the nearest hit does not.

use super::bbox_3d::{by_sign_class, BoundingBox3d};
use super::container_3d::Container3d;
use super::hit_info::HitInfo;
use super::object_3d::Object3d;
use super::ray::Ray;

const MAX_TODOS: usize = 64;
const PARALLEL_BUILD_MIN: usize = 4096;
const PARALLEL_FLATTEN_MIN: usize = 8192;

struct PrimitiveInfo {
    primitive_number: usize,
    bounds: BoundingBox3d,
    centroid: [f32; 3],
}

struct BuildNode {
    bounds: BoundingBox3d,
    children: Option<Box<[BuildNode; 2]>>,
    split_axis: usize,
    first_prim_offset: usize,
    n_primitives: usize,
    node_count: usize,
}

const LEAF: u32 = 3;

#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct LinearNode {
    bounds: BoundingBox3d,
    offset: u32,
    axis_or_leaf_size: u32,
}

impl LinearNode {
    fn leaf(bounds: BoundingBox3d, first_prim_offset: usize, n_primitives: usize) -> LinearNode {
        LinearNode { bounds, offset: index_u32(first_prim_offset), axis_or_leaf_size: LEAF + index_u32(n_primitives) }
    }

    fn interior(bounds: BoundingBox3d, second_child_offset: usize, axis: usize) -> LinearNode {
        LinearNode { bounds, offset: index_u32(second_child_offset), axis_or_leaf_size: axis as u32 }
    }
}

fn index_u32(value: usize) -> u32 {
    u32::try_from(value).expect("the tree holds fewer than 2^32 - 4 primitives")
}

pub struct BvhPbrt {
    primitives: Vec<u32>,
    nodes: Vec<LinearNode>,
}

fn leaf(bounds: BoundingBox3d, first_prim_offset: usize, n_primitives: usize) -> BuildNode {
    BuildNode { bounds, children: None, split_axis: 0, first_prim_offset, n_primitives, node_count: 1 }
}

fn recursive_build(primitive_info: &mut [PrimitiveInfo], start: usize) -> BuildNode {
    let mut bounds = BoundingBox3d::reset();
    for info in primitive_info.iter() {
        bounds.union(&info.bounds);
    }
    let n_primitives = primitive_info.len();
    if n_primitives == 1 {
        return leaf(bounds, start, n_primitives);
    }
    let mut centroid_bounds = BoundingBox3d::reset();
    for info in primitive_info.iter() {
        centroid_bounds.union_point(info.centroid);
    }
    let dim = centroid_bounds.max_dimension();
    if (centroid_bounds.max[dim] - centroid_bounds.min[dim]).abs() < (f32::EPSILON + f32::EPSILON) {
        return leaf(bounds, start, n_primitives);
    }
    let pmid = centroid_bounds.center_axis(dim);
    let mut split = 0;
    for position in 0..primitive_info.len() {
        if primitive_info[position].centroid[dim] < pmid {
            primitive_info.swap(split, position);
            split += 1;
        }
    }
    let mut mid = split;
    if mid == 0 || mid == n_primitives {
        mid = n_primitives / 2;
        primitive_info.select_nth_unstable_by(mid, |a, b| a.centroid[dim].partial_cmp(&b.centroid[dim]).unwrap_or(std::cmp::Ordering::Equal));
    }
    let (left_info, right_info) = primitive_info.split_at_mut(mid);
    let (left, right) = if n_primitives > PARALLEL_BUILD_MIN {
        rayon::join(|| recursive_build(left_info, start), || recursive_build(right_info, start + mid))
    } else {
        (recursive_build(left_info, start), recursive_build(right_info, start + mid))
    };
    let mut node_bounds = left.bounds;
    node_bounds.union(&right.bounds);
    let node_count = 1 + left.node_count + right.node_count;
    BuildNode { bounds: node_bounds, children: Some(Box::new([left, right])), split_axis: dim, first_prim_offset: 0, n_primitives: 0, node_count }
}

fn flatten_bvh_tree(node: &BuildNode, nodes: &mut [LinearNode], my_offset: usize) {
    let Some(children) = &node.children else {
        nodes[0] = LinearNode::leaf(node.bounds, node.first_prim_offset, node.n_primitives);
        return;
    };
    let first_count = children[0].node_count;
    let second = my_offset + 1 + first_count;
    let (head, rest) = nodes.split_at_mut(1);
    head[0] = LinearNode::interior(node.bounds, second, node.split_axis);
    let (first_nodes, second_nodes) = rest.split_at_mut(first_count);
    if node.node_count > PARALLEL_FLATTEN_MIN {
        rayon::join(|| flatten_bvh_tree(&children[0], first_nodes, my_offset + 1), || flatten_bvh_tree(&children[1], second_nodes, second));
    } else {
        flatten_bvh_tree(&children[0], first_nodes, my_offset + 1);
        flatten_bvh_tree(&children[1], second_nodes, second);
    }
}

impl BvhPbrt {
    pub fn new(container: &Container3d) -> BvhPbrt {
        if container.objects.is_empty() {
            return BvhPbrt { primitives: Vec::new(), nodes: Vec::new() };
        }
        let mut primitive_info: Vec<PrimitiveInfo> = container
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| PrimitiveInfo {
                primitive_number: index,
                bounds: object.bbox,
                centroid: std::array::from_fn(|axis| 0.5 * object.bbox.min[axis] + 0.5 * object.bbox.max[axis]),
            })
            .collect();
        let root = recursive_build(&mut primitive_info, 0);
        let ordered_prims = primitive_info.iter().map(|info| index_u32(info.primitive_number)).collect();
        let mut nodes = vec![LinearNode::interior(root.bounds, 0, 0); root.node_count];
        flatten_bvh_tree(&root, &mut nodes, 0);
        std::thread::spawn(move || drop(root));
        BvhPbrt { primitives: ordered_prims, nodes }
    }

    pub fn intersect(&self, objects: &[Object3d], ray: &Ray, hit_info: &mut HitInfo) -> bool {
        self.traverse(objects, ray, hit_info, 0, true)
    }

    pub fn intersect_from_node(&self, objects: &[Object3d], ray: &Ray, hit_info: &mut HitInfo, acc_node_info: u32) -> bool {
        self.traverse(objects, ray, hit_info, acc_node_info as usize, false)
    }

    fn traverse(&self, objects: &[Object3d], ray: &Ray, hit_info: &mut HitInfo, start_node: usize, record_node: bool) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        by_sign_class!(ray.sign_class, Self::traverse_signed(self, objects, ray, hit_info, start_node, record_node))
    }

    fn traverse_signed<const SX: i8, const SY: i8, const SZ: i8>(&self, objects: &[Object3d], ray: &Ray, hit_info: &mut HitInfo, start_node: usize, record_node: bool) -> bool {
        let mut hit = false;
        let mut todo = [0usize; MAX_TODOS];
        let mut todo_offset = 0;
        let mut node_num = start_node;
        loop {
            let node = &self.nodes[node_num];
            let hit_box = node.bounds.slope_test::<SX, SY, SZ>(ray);
            if hit_box.is_some_and(|distance| distance < hit_info.t_hit) {
                if node.axis_or_leaf_size > LEAF {
                    let first = node.offset as usize;
                    for &index in &self.primitives[first..first + (node.axis_or_leaf_size - LEAF) as usize] {
                        let index = index as usize;
                        if objects[index].intersect(index, ray, hit_info) {
                            if record_node {
                                hit_info.acc_node_info = node_num as u32;
                            }
                            hit = true;
                        }
                    }
                } else {
                    if ray.dir_is_neg[node.axis_or_leaf_size as usize] {
                        todo[todo_offset] = node_num + 1;
                        node_num = node.offset as usize;
                    } else {
                        todo[todo_offset] = node.offset as usize;
                        node_num += 1;
                    }
                    todo_offset += 1;
                    continue;
                }
            }
            if todo_offset == 0 {
                break;
            }
            todo_offset -= 1;
            node_num = todo[todo_offset];
        }
        hit
    }

    pub fn intersect_p(&self, objects: &[Object3d], ray: &Ray, max_distance: f32) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        by_sign_class!(ray.sign_class, Self::intersect_p_signed(self, objects, ray, max_distance))
    }

    fn intersect_p_signed<const SX: i8, const SY: i8, const SZ: i8>(&self, objects: &[Object3d], ray: &Ray, max_distance: f32) -> bool {
        let mut todo = [0usize; MAX_TODOS];
        let mut todo_offset = 0;
        let mut node_num = 0;
        loop {
            let node = &self.nodes[node_num];
            let hit_box = node.bounds.slope_test::<SX, SY, SZ>(ray);
            if hit_box.is_some_and(|distance| distance < max_distance) {
                if node.axis_or_leaf_size > LEAF {
                    let first = node.offset as usize;
                    for &index in &self.primitives[first..first + (node.axis_or_leaf_size - LEAF) as usize] {
                        let object = &objects[index as usize];
                        if object.material.cast_shadows && object.intersect_p(ray, max_distance) {
                            return true;
                        }
                    }
                } else {
                    if ray.dir_is_neg[node.axis_or_leaf_size as usize] {
                        todo[todo_offset] = node_num + 1;
                        node_num = node.offset as usize;
                    } else {
                        todo[todo_offset] = node.offset as usize;
                        node_num += 1;
                    }
                    todo_offset += 1;
                    continue;
                }
            }
            if todo_offset == 0 {
                break;
            }
            todo_offset -= 1;
            node_num = todo[todo_offset];
        }
        false
    }
}
