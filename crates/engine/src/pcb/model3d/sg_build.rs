// Port of KiCad 10.0.8 3d-viewer/3d_cache/sg: SCENEGRAPH::addNode, SGSHAPE::addNode, SGFACESET::addNode and the
// parent, child and reference links of IFSG_TRANSFORM, IFSG_SHAPE and IFSG_FACESET, as the translators of the VRML
// and X3D plugins use them (S3D::AddSGNodeChild, S3D::AddSGNodeRef, S3D::GetSGNodeParent, IFSG_NODE::Destroy).

use std::collections::HashMap;

use super::sg::{FaceSet, Link, Scene, Shape, Transform, sg_vector};
use super::vrml::ShapeData;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SgNode {
    Transform(usize),
    Shape(usize),
    Appearance(usize),
    FaceSet(usize),
}

#[derive(Default)]
pub(super) struct Builder {
    pub(super) scene: Scene,
    parent: HashMap<SgNode, usize>,
}

impl Builder {
    pub(super) fn has_parent(&self, node: SgNode) -> bool {
        self.parent.contains_key(&node)
    }

    pub(super) fn add_node(&mut self, parent: usize, node: SgNode, is_child: bool) -> bool {
        let link = |i: usize| if is_child { Link::Child(i) } else { Link::Ref(i) };
        match node {
            SgNode::Transform(i) | SgNode::Shape(i) => {
                let list = match node {
                    SgNode::Transform(_) => &mut self.scene.transforms[parent].transforms,
                    _ => &mut self.scene.transforms[parent].shapes,
                };
                if list.iter().any(|l| l.index() == i) {
                    return true;
                }
                if is_child {
                    if self.parent.get(&node).is_some_and(|&p| p != parent) {
                        return false;
                    }
                    self.parent.insert(node, parent);
                }
                let list = match node {
                    SgNode::Transform(_) => &mut self.scene.transforms[parent].transforms,
                    _ => &mut self.scene.transforms[parent].shapes,
                };
                list.push(link(i));
                true
            }
            SgNode::Appearance(i) | SgNode::FaceSet(i) => {
                let shape = &mut self.scene.shapes[parent];
                let slot = if matches!(node, SgNode::Appearance(_)) { &mut shape.appearance } else { &mut shape.face_set };
                if let Some(existing) = slot {
                    return existing.index() == i;
                }
                *slot = Some(link(i));
                if is_child {
                    self.parent.insert(node, parent);
                }
                true
            }
        }
    }

    pub(super) fn reuse(&mut self, node: SgNode, parent: usize) -> Option<SgNode> {
        match self.parent.get(&node).copied() {
            None => {
                if !self.add_node(parent, node, true) {
                    return None;
                }
            }
            Some(p) if p != parent => {
                if !self.add_node(parent, node, false) {
                    return None;
                }
            }
            Some(_) => {}
        }
        Some(node)
    }

    pub(super) fn new_transform(&mut self, parent: Option<usize>) -> usize {
        self.scene.transforms.push(Transform::default());
        let t = self.scene.transforms.len() - 1;
        if let Some(parent) = parent {
            self.add_node(parent, SgNode::Transform(t), true);
        }
        t
    }

    pub(super) fn new_shape(&mut self, parent: usize) -> usize {
        self.scene.shapes.push(Shape { appearance: None, face_set: None });
        let s = self.scene.shapes.len() - 1;
        self.add_node(parent, SgNode::Shape(s), true);
        s
    }

    pub(super) fn destroy(&mut self, node: SgNode) {
        let Some(parent) = self.parent.remove(&node) else {
            return;
        };
        match node {
            SgNode::Transform(i) => self.scene.transforms[parent].transforms.retain(|&l| l != Link::Child(i)),
            SgNode::Shape(i) => self.scene.transforms[parent].shapes.retain(|&l| l != Link::Child(i)),
            SgNode::Appearance(_) => self.scene.shapes[parent].appearance = None,
            SgNode::FaceSet(_) => self.scene.shapes[parent].face_set = None,
        }
    }

    pub(super) fn new_shaded_face_set(&mut self, shape: usize, data: &ShapeData, colors: Vec<[f32; 3]>) -> SgNode {
        let point = |p: [f32; 3]| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
        let coords: Vec<[f64; 3]> = data.vertices.iter().map(|&p| point(p)).collect();
        let normals = data.normals.iter().map(|n| sg_vector(f64::from(n[0]), f64::from(n[1]), f64::from(n[2]))).collect();
        let index = (0..coords.len() as i32).collect();
        self.new_face_set(shape, coords, index, normals, colors)
    }

    pub(super) fn new_face_set(&mut self, shape: usize, coords: Vec<[f64; 3]>, index: Vec<i32>, normals: Vec<[f64; 3]>, colors: Vec<[f32; 3]>) -> SgNode {
        self.scene.coords.push(coords);
        self.scene.coord_indices.push(index);
        self.scene.normals.push(normals);
        let colors = (!colors.is_empty()).then(|| {
            self.scene.colors.push(colors);
            Link::Child(self.scene.colors.len() - 1)
        });
        self.scene.face_sets.push(FaceSet {
            coords: Some(Link::Child(self.scene.coords.len() - 1)),
            coord_index: Some(self.scene.coord_indices.len() - 1),
            normals: Some(Link::Child(self.scene.normals.len() - 1)),
            colors,
        });
        let node = SgNode::FaceSet(self.scene.face_sets.len() - 1);
        self.add_node(shape, node, true);
        node
    }
}
