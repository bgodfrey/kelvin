// Port of KiCad 10.0.8 plugins/3d/vrml/x3d.cpp, x3d/x3d_base.cpp, x3d/x3d_ops.cpp, x3d/x3d_transform.cpp,
// x3d/x3d_shape.cpp, x3d/x3d_appearance.cpp, x3d/x3d_ifaceset.cpp and x3d/x3d_coords.cpp.

use std::collections::HashMap;
use std::path::Path;

use super::sg::{Appearance, Scene, sg_vector};
use super::sg_build::{Builder, SgNode};
use super::vrml::{Facet, calc_shape};
use crate::import::eagle::xml::{XmlNode, parse_document};

const MM_PER_X3D_UNIT: f32 = 2.54;
const MM_PER_X3D_UNIT_F64: f64 = 2.54;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Transform,
    Shape,
    Appearance,
    IndexedFaceSet,
    Coordinate,
}

#[derive(Debug, Clone)]
enum Data {
    Transform {
        center: [f32; 3],
        scale: [f32; 3],
        translation: [f32; 3],
        rotation: [f32; 4],
        scale_orientation: [f32; 4],
    },
    Shape {
        appearance: Option<usize>,
        geometry: Option<usize>,
    },
    Appearance {
        diffuse: [f32; 3],
        emissive: [f32; 3],
        specular: [f32; 3],
        ambient_intensity: f32,
        shininess: f32,
        transparency: f32,
        material_name: String,
    },
    IndexedFaceSet {
        coord: Option<usize>,
        ccw: bool,
        crease_limit: f32,
        coord_index: Vec<i32>,
    },
    Coordinates(Vec<[f32; 3]>),
}

#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    parent: Option<usize>,
    name: String,
    children: Vec<usize>,
    refs: Vec<usize>,
    sg_node: Option<SgNode>,
    translating: bool,
    data: Data,
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split([' ', '\t', '\r', '\n']).filter(|token| !token.is_empty())
}

fn to_c_double(token: &str) -> Option<f64> {
    let value: f64 = token.parse().ok()?;
    let spelled_infinite = token.to_ascii_lowercase().contains("inf");
    (value.is_finite() || value.is_nan() || spelled_infinite).then_some(value)
}

fn to_long(token: &str) -> Option<i32> {
    i32::try_from(token.parse::<i64>().ok()?).ok()
}

fn parse_sf_bool(source: &str, result: &mut bool) -> bool {
    match tokens(source).next() {
        Some("TRUE" | "1") => {
            *result = true;
            true
        }
        Some("FALSE" | "0") => {
            *result = false;
            true
        }
        _ => false,
    }
}

fn parse_sf_float(source: &str, result: &mut f32) -> bool {
    let parsed = tokens(source).next().and_then(to_c_double);
    *result = parsed.unwrap_or(0.0) as f32;
    parsed.is_some()
}

fn parse_numbers<const N: usize>(source: &str) -> ([f32; N], bool) {
    let mut values = [0.0_f64; N];
    let mut all = true;
    let mut list = tokens(source);
    for value in &mut values {
        match list.next().and_then(to_c_double) {
            Some(parsed) => *value = parsed,
            None => {
                all = false;
                break;
            }
        }
    }
    (values.map(|v| v as f32), all)
}

fn parse_sf_vec3(source: &str, result: &mut [f32; 3]) -> bool {
    let (values, all) = parse_numbers::<3>(source);
    *result = values;
    all
}

fn parse_sf_rotation(source: &str, result: &mut [f32; 4]) -> bool {
    let (values, all) = parse_numbers::<4>(source);
    *result = values;
    all
}

fn element_children<'a>(node: &'a XmlNode, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
    node.children.iter().filter(move |child| child.name == name)
}

fn color_in_range(c: [f32; 3]) -> bool {
    !c.iter().any(|v| *v < 0.0 || *v > 1.0)
}

struct Parser {
    nodes: Vec<Node>,
    dictionary: HashMap<String, usize>,
}

impl Parser {
    fn new_node(&mut self, kind: Kind, data: Data) -> usize {
        self.nodes.push(Node {
            kind,
            parent: None,
            name: String::new(),
            children: Vec::new(),
            refs: Vec::new(),
            sg_node: None,
            translating: false,
            data,
        });
        self.nodes.len() - 1
    }

    fn new_transform(&mut self) -> usize {
        let rotation = [0.0, 0.0, 1.0, 0.0];
        self.new_node(
            Kind::Transform,
            Data::Transform {
                center: [0.0; 3],
                scale: [1.0; 3],
                translation: [0.0; 3],
                rotation,
                scale_orientation: rotation,
            },
        )
    }

    fn new_shape(&mut self) -> usize {
        self.new_node(Kind::Shape, Data::Shape { appearance: None, geometry: None })
    }

    fn new_appearance(&mut self) -> usize {
        self.new_node(
            Kind::Appearance,
            Data::Appearance {
                diffuse: [0.8; 3],
                emissive: [0.0; 3],
                specular: [0.0; 3],
                ambient_intensity: 0.2,
                shininess: 0.2,
                transparency: 0.0,
                material_name: String::new(),
            },
        )
    }

    fn new_face_set(&mut self) -> usize {
        self.new_node(
            Kind::IndexedFaceSet,
            Data::IndexedFaceSet { coord: None, ccw: true, crease_limit: 0.74317, coord_index: Vec::new() },
        )
    }

    fn add_name(&mut self, name: &str, id: usize) {
        if !name.is_empty() {
            self.dictionary.insert(name.to_owned(), id);
        }
    }

    fn del_name(&mut self, name: &str, id: usize) {
        if self.dictionary.get(name) == Some(&id) {
            self.dictionary.remove(name);
        }
    }

    fn find_name(&self, name: &str) -> Option<usize> {
        self.dictionary.get(name).copied()
    }

    fn discard(&mut self, id: usize) {
        let name = std::mem::take(&mut self.nodes[id].name);
        self.del_name(&name, id);
        if let Data::Appearance { material_name, .. } = &self.nodes[id].data {
            let material_name = material_name.clone();
            self.del_name(&material_name, id);
        }
    }

    fn set_parent(&mut self, id: usize, parent: usize) -> bool {
        if self.nodes[id].parent == Some(parent) {
            return true;
        }
        let parent_kind = self.nodes[parent].kind;
        let allowed = match self.nodes[id].kind {
            Kind::Transform | Kind::Shape => parent_kind == Kind::Transform,
            Kind::Appearance | Kind::IndexedFaceSet => parent_kind == Kind::Shape,
            Kind::Coordinate => parent_kind == Kind::IndexedFaceSet,
        };
        if !allowed {
            return false;
        }
        self.nodes[id].parent = Some(parent);
        self.add_child_node(parent, id);
        true
    }

    fn add_child_node(&mut self, parent: usize, child: usize) -> bool {
        self.add_node(parent, child, false)
    }

    fn add_ref_node(&mut self, parent: usize, node: usize) -> bool {
        self.add_node(parent, node, true)
    }

    fn add_node(&mut self, parent: usize, node: usize, reference: bool) -> bool {
        let kind = self.nodes[node].kind;
        let parent_node = &mut self.nodes[parent];
        match &mut parent_node.data {
            Data::Transform { .. } => {
                if !matches!(kind, Kind::Transform | Kind::Shape) {
                    return false;
                }
                let list = if reference { &mut parent_node.refs } else { &mut parent_node.children };
                if list.contains(&node) {
                    return reference;
                }
                list.push(node);
                true
            }
            Data::Shape { appearance, geometry } => {
                if !matches!(kind, Kind::Appearance | Kind::IndexedFaceSet) {
                    return false;
                }
                let list = if reference { &mut parent_node.refs } else { &mut parent_node.children };
                if list.contains(&node) {
                    return false;
                }
                let slot = if kind == Kind::Appearance { appearance } else { geometry };
                if slot.is_some() {
                    return false;
                }
                list.push(node);
                *slot = Some(node);
                true
            }
            Data::IndexedFaceSet { coord, .. } => {
                if kind != Kind::Coordinate {
                    return false;
                }
                if *coord == Some(node) {
                    return true;
                }
                if coord.is_some() {
                    return false;
                }
                if reference { parent_node.refs.push(node) } else { parent_node.children.push(node) }
                *coord = Some(node);
                true
            }
            Data::Appearance { .. } | Data::Coordinates(_) => false,
        }
    }

    fn use_reference(&mut self, xml: &XmlNode, parent: usize) -> Option<bool> {
        let name = xml.attribute("USE")?;
        Some(self.find_name(name).is_some_and(|found| self.add_ref_node(parent, found)))
    }

    fn read_transform(&mut self, xml: &XmlNode, parent: usize) -> bool {
        if let Some(result) = self.use_reference(xml, parent) {
            return result;
        }
        let id = self.new_transform();
        if self.read_transform_node(id, xml, parent) {
            return true;
        }
        self.discard(id);
        false
    }

    fn read_transform_node(&mut self, id: usize, xml: &XmlNode, top: usize) -> bool {
        self.read_transform_fields(id, xml);
        let mut ok = false;
        for child in &xml.children {
            match child.name.as_str() {
                "Transform" | "Group" => ok |= self.read_transform(child, id),
                "Shape" => ok |= self.read_shape(child, id),
                _ => {}
            }
        }
        ok && self.set_parent(id, top)
    }

    fn read_transform_fields(&mut self, id: usize, xml: &XmlNode) {
        for (name, value) in &xml.attributes {
            let Data::Transform { center, scale, translation, rotation, scale_orientation } = &mut self.nodes[id].data else {
                unreachable!("a transform node")
            };
            match name.as_str() {
                "DEF" => {
                    self.nodes[id].name = value.clone();
                    self.add_name(value, id);
                }
                "center" => {
                    parse_sf_vec3(value, center);
                    *center = center.map(|v| v * MM_PER_X3D_UNIT);
                }
                "scale" => {
                    parse_sf_vec3(value, scale);
                }
                "translation" => {
                    parse_sf_vec3(value, translation);
                    *translation = translation.map(|v| v * MM_PER_X3D_UNIT);
                }
                "rotation" => {
                    parse_sf_rotation(value, rotation);
                }
                "scaleOrientation" => {
                    parse_sf_rotation(value, scale_orientation);
                }
                _ => {}
            }
        }
    }

    fn read_shape(&mut self, xml: &XmlNode, parent: usize) -> bool {
        if let Some(result) = self.use_reference(xml, parent) {
            return result;
        }
        let id = self.new_shape();
        if self.read_shape_node(id, xml, parent) {
            return true;
        }
        self.discard(id);
        false
    }

    fn shape_slots(&self, id: usize) -> (Option<usize>, Option<usize>) {
        match &self.nodes[id].data {
            Data::Shape { appearance, geometry } => (*appearance, *geometry),
            _ => unreachable!("a shape node"),
        }
    }

    fn read_shape_node(&mut self, id: usize, xml: &XmlNode, top: usize) -> bool {
        if let Some(name) = xml.attribute("DEF") {
            self.nodes[id].name = name.to_owned();
            self.add_name(name, id);
        }
        for child in &xml.children {
            let (appearance, geometry) = self.shape_slots(id);
            if child.name == "Appearance" && appearance.is_none() {
                self.read_appearance(child, id);
            } else if child.name == "IndexedFaceSet" && geometry.is_none() {
                self.read_indexed_face_set(child, id);
            }
        }
        let (appearance, geometry) = self.shape_slots(id);
        if appearance.is_none() || geometry.is_none() {
            return false;
        }
        self.set_parent(id, top)
    }

    fn read_appearance(&mut self, xml: &XmlNode, parent: usize) -> bool {
        if let Some(result) = self.use_reference(xml, parent) {
            return result;
        }
        let id = self.new_appearance();
        if self.read_appearance_node(id, xml, parent) {
            return true;
        }
        self.discard(id);
        false
    }

    fn read_appearance_node(&mut self, id: usize, xml: &XmlNode, top: usize) -> bool {
        if let Some(name) = xml.attribute("DEF") {
            self.nodes[id].name = name.to_owned();
            self.add_name(name, id);
        }
        let Some(material) = element_children(xml, "Material").last() else { return false };
        self.read_appearance_fields(id, material);
        self.set_parent(id, top)
    }

    fn read_appearance_fields(&mut self, id: usize, material: &XmlNode) {
        for (name, value) in &material.attributes {
            if name == "DEF" {
                self.add_name(value, id);
                let Data::Appearance { material_name, .. } = &mut self.nodes[id].data else { unreachable!("an appearance node") };
                *material_name = value.clone();
                continue;
            }
            let used = (name == "USE")
                .then(|| self.find_name(value))
                .flatten()
                .filter(|found| self.nodes[*found].kind == Kind::Appearance)
                .map(|found| self.nodes[found].data.clone());
            let Data::Appearance { diffuse, emissive, specular, ambient_intensity, shininess, transparency, .. } =
                &mut self.nodes[id].data
            else {
                unreachable!("an appearance node")
            };
            match name.as_str() {
                "USE" => {
                    if let Some(Data::Appearance {
                        diffuse: d,
                        emissive: e,
                        specular: s,
                        ambient_intensity: a,
                        shininess: h,
                        transparency: t,
                        ..
                    }) = used
                    {
                        (*diffuse, *emissive, *specular, *ambient_intensity, *shininess, *transparency) = (d, e, s, a, h, t);
                    }
                }
                "diffuseColor" => {
                    parse_sf_vec3(value, diffuse);
                }
                "emissiveColor" => {
                    parse_sf_vec3(value, emissive);
                }
                "specularColor" => {
                    parse_sf_vec3(value, specular);
                }
                "ambientIntensity" => {
                    parse_sf_float(value, ambient_intensity);
                }
                "shininess" => {
                    parse_sf_float(value, shininess);
                }
                "transparency" => {
                    parse_sf_float(value, transparency);
                }
                _ => {}
            }
        }
    }

    fn read_indexed_face_set(&mut self, xml: &XmlNode, parent: usize) -> bool {
        if let Some(result) = self.use_reference(xml, parent) {
            return result;
        }
        let id = self.new_face_set();
        if self.read_indexed_face_set_node(id, xml, parent) {
            return true;
        }
        self.discard(id);
        false
    }

    fn read_indexed_face_set_node(&mut self, id: usize, xml: &XmlNode, top: usize) -> bool {
        self.read_indexed_face_set_fields(id, xml);
        let mut ok = false;
        for child in element_children(xml, "Coordinate") {
            ok = self.read_coordinates(child, id);
        }
        ok && self.set_parent(id, top)
    }

    fn read_indexed_face_set_fields(&mut self, id: usize, xml: &XmlNode) {
        for (name, value) in &xml.attributes {
            if name == "DEF" {
                self.nodes[id].name = value.clone();
                self.add_name(value, id);
                continue;
            }
            let Data::IndexedFaceSet { ccw, crease_limit, coord_index, .. } = &mut self.nodes[id].data else {
                unreachable!("an indexed face set node")
            };
            match name.as_str() {
                "ccw" => {
                    parse_sf_bool(value, ccw);
                }
                "creaseAngle" => {
                    let mut crease_angle = 0.0_f32;
                    parse_sf_float(value, &mut crease_angle);
                    if crease_angle < 0.0 {
                        crease_angle = 0.0;
                    } else if crease_angle > (std::f64::consts::PI * f64::from(0.34_f32)) as f32 {
                        crease_angle = (std::f64::consts::PI / f64::from(3.0_f32)) as f32;
                    }
                    *crease_limit = crease_angle.cos();
                }
                "coordIndex" => coord_index.extend(tokens(value).map(|token| to_long(token).unwrap_or(0))),
                _ => {}
            }
        }
    }

    fn read_coordinates(&mut self, xml: &XmlNode, parent: usize) -> bool {
        if let Some(result) = self.use_reference(xml, parent) {
            return result;
        }
        let id = self.new_node(Kind::Coordinate, Data::Coordinates(Vec::new()));
        if self.read_coordinates_node(id, xml, parent) {
            return true;
        }
        self.discard(id);
        false
    }

    fn read_coordinates_node(&mut self, id: usize, xml: &XmlNode, top: usize) -> bool {
        for (name, value) in &xml.attributes {
            if name == "DEF" {
                self.nodes[id].name = value.clone();
                self.add_name(value, id);
            } else if name == "point" {
                let mut points: Vec<[f32; 3]> = Vec::new();
                let mut point = [0.0_f32; 3];
                for (i, token) in tokens(value).enumerate() {
                    let Some(parsed) = to_c_double(token) else { return false };
                    point[i % 3] = (parsed * MM_PER_X3D_UNIT_F64) as f32;
                    if i % 3 == 2 {
                        points.push(point);
                    }
                }
                self.nodes[id].data = Data::Coordinates(points);
            }
        }
        let Data::Coordinates(points) = &self.nodes[id].data else { unreachable!("a coordinate node") };
        if points.len() < 3 {
            return false;
        }
        self.set_parent(id, top)
    }

    fn translate(&mut self, b: &mut Builder, id: usize, parent: Option<usize>) -> Option<SgNode> {
        match self.nodes[id].kind {
            Kind::Transform => self.translate_transform(b, id, parent),
            Kind::Shape => self.translate_shape(b, id, parent?),
            Kind::Appearance => self.translate_appearance(b, id, parent?),
            Kind::IndexedFaceSet => self.translate_face_set(b, id, parent?),
            Kind::Coordinate => None,
        }
    }

    fn translate_transform(&mut self, b: &mut Builder, id: usize, parent: Option<usize>) -> Option<SgNode> {
        let node = &self.nodes[id];
        if node.children.is_empty() && node.refs.is_empty() {
            return None;
        }
        if let Some(sg) = node.sg_node {
            return match parent {
                Some(parent) => b.reuse(sg, parent),
                None => Some(sg),
            };
        }
        if node.translating {
            return None;
        }
        let owned: Vec<usize> = node.children.iter().chain(&node.refs).copied().collect();
        self.nodes[id].translating = true;
        let tx = b.new_transform(parent);
        let mut test = false;
        for child in owned {
            if matches!(self.nodes[child].kind, Kind::Shape | Kind::Transform) && self.translate(b, child, Some(tx)).is_some() {
                test = true;
            }
        }
        self.nodes[id].translating = false;
        if !test {
            b.destroy(SgNode::Transform(tx));
            return None;
        }
        let Data::Transform { center, scale, translation, rotation, scale_orientation } = self.nodes[id].data.clone() else {
            unreachable!("a transform node")
        };
        let point = |p: [f32; 3]| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
        let axis_angle = |r: [f32; 4]| (sg_vector(f64::from(r[0]), f64::from(r[1]), f64::from(r[2])), f64::from(r[3]));
        let transform = &mut b.scene.transforms[tx];
        transform.scale = point(scale);
        transform.center = point(center);
        transform.translation = point(translation);
        (transform.scale_axis, transform.scale_angle) = axis_angle(scale_orientation);
        (transform.rotation_axis, transform.rotation_angle) = axis_angle(rotation);
        self.nodes[id].sg_node = Some(SgNode::Transform(tx));
        self.nodes[id].sg_node
    }

    fn translate_shape(&mut self, b: &mut Builder, id: usize, parent: usize) -> Option<SgNode> {
        let (appearance, geometry) = self.shape_slots(id);
        let (Some(appearance), Some(geometry)) = (appearance, geometry) else { return None };
        if let Some(sg) = self.nodes[id].sg_node {
            return b.reuse(sg, parent);
        }
        let shape = b.new_shape(parent);
        let Some(geom) = self.translate(b, geometry, Some(shape)) else {
            b.destroy(SgNode::Shape(shape));
            return None;
        };
        if self.translate(b, appearance, Some(shape)).is_none() {
            b.destroy(geom);
            b.destroy(SgNode::Shape(shape));
            return None;
        }
        self.nodes[id].sg_node = Some(SgNode::Shape(shape));
        self.nodes[id].sg_node
    }

    fn translate_appearance(&mut self, b: &mut Builder, id: usize, parent: usize) -> Option<SgNode> {
        if let Some(sg) = self.nodes[id].sg_node {
            return b.reuse(sg, parent);
        }
        let Data::Appearance { diffuse, emissive, specular, ambient_intensity, shininess, transparency, .. } =
            self.nodes[id].data.clone()
        else {
            unreachable!("an appearance node")
        };
        let mut appearance = Appearance::default();
        let set = |field: &mut [f32; 3], value: [f32; 3]| {
            if color_in_range(value) {
                *field = value;
            }
        };
        set(&mut appearance.emissive, emissive);
        set(&mut appearance.specular, specular);
        set(&mut appearance.diffuse, diffuse);
        set(&mut appearance.ambient, diffuse.map(|c| ambient_intensity * c));
        if !(shininess < 0.0 || shininess > 1.0) {
            appearance.shininess = shininess;
        }
        if !(transparency < 0.0 || transparency > 1.0) {
            appearance.transparency = transparency;
        }
        b.scene.appearances.push(appearance);
        let sg = SgNode::Appearance(b.scene.appearances.len() - 1);
        b.add_node(parent, sg, true);
        self.nodes[id].sg_node = Some(sg);
        Some(sg)
    }

    fn translate_face_set(&mut self, b: &mut Builder, id: usize, parent: usize) -> Option<SgNode> {
        let Data::IndexedFaceSet { coord, ccw, crease_limit, coord_index } = &self.nodes[id].data else {
            unreachable!("an indexed face set node")
        };
        if coord_index.len() < 3 {
            return None;
        }
        let Data::Coordinates(coords) = &self.nodes[(*coord)?].data else { return None };
        if coords.len() < 3 || coord_index.iter().any(|&i| i >= 0 && i as usize >= coords.len()) {
            return None;
        }
        let mut facets: Vec<Facet> = Vec::new();
        let mut open: Option<usize> = None;
        for &idx in coord_index {
            if idx < 0 {
                if let Some(f) = open {
                    if facets[f].has_min_points() {
                        open = None;
                    } else {
                        facets[f].init();
                    }
                }
                continue;
            }
            let f = *open.get_or_insert_with(|| {
                facets.push(Facet::default());
                facets.len() - 1
            });
            facets[f].add_vertex(coords[idx as usize], idx);
        }
        let data = calc_shape(&mut facets, *ccw, *crease_limit)?;
        Some(b.new_shaded_face_set(parent, &data, Vec::new()))
    }
}

pub fn load_x3d(path: &Path) -> Option<Scene> {
    let bytes = std::fs::read(path).ok()?;
    let document = parse_document(&String::from_utf8_lossy(&bytes)).ok()?;
    if document.name != "X3D" {
        return None;
    }
    let scene = element_children(&document, "Scene").next()?;
    let groups: Vec<&XmlNode> =
        scene.children.iter().filter(|child| matches!(child.name.as_str(), "Transform" | "Switch" | "Group")).collect();
    if groups.is_empty() {
        return None;
    }
    let mut parser = Parser { nodes: Vec::new(), dictionary: HashMap::new() };
    let top = parser.new_transform();
    let mut ok = false;
    for node in groups {
        match node.name.as_str() {
            "Transform" | "Group" => ok |= parser.read_transform(node, top),
            _ => {}
        }
    }
    if !ok {
        return None;
    }
    let mut builder = Builder::default();
    parser.translate_transform(&mut builder, top, None)?;
    Some(builder.scene)
}
