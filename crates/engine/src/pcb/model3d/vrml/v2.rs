// Port of KiCad 10.0.8 plugins/3d/vrml/v2/vrml2_base.cpp, vrml2_node.cpp and the Read methods of the VRML 2 nodes
// (vrml2_transform.cpp, vrml2_switch.cpp, vrml2_shape.cpp, vrml2_appearance.cpp, vrml2_material.cpp,
// vrml2_faceset.cpp, vrml2_lineset.cpp, vrml2_pointset.cpp, vrml2_coords.cpp, vrml2_norms.cpp, vrml2_color.cpp,
// vrml2_box.cpp, vrml2_inline.cpp).

use std::f64::consts::FRAC_PI_2;

use super::proc::WrlProc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Base,
    Appearance,
    Box,
    Color,
    Coordinate,
    IndexedFaceSet,
    IndexedLineSet,
    Inline,
    Material,
    Normal,
    PointSet,
    Shape,
    Switch,
    Transform,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransformNode {
    pub center: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub scale_orientation: [f32; 4],
    pub translation: [f32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaterialNode {
    pub diffuse_color: [f32; 3],
    pub emissive_color: [f32; 3],
    pub specular_color: [f32; 3],
    pub ambient_intensity: f32,
    pub shininess: f32,
    pub transparency: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FaceSetNode {
    pub color: Option<usize>,
    pub coord: Option<usize>,
    pub normal: Option<usize>,
    pub ccw: bool,
    pub color_per_vertex: bool,
    pub crease_limit: f32,
    pub color_index: Vec<i32>,
    pub coord_index: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Base,
    Transform(TransformNode),
    Switch { which_choice: i32, choices: Vec<usize> },
    Shape { appearance: Option<usize>, geometry: Option<usize> },
    Appearance { material: Option<usize> },
    Material(MaterialNode),
    FaceSet(FaceSetNode),
    LineSet { color: Option<usize>, coord: Option<usize> },
    PointSet { color: Option<usize>, coord: Option<usize> },
    Coords(Vec<[f32; 3]>),
    Normals,
    Color(Vec<[f32; 3]>),
    Box([f32; 3]),
    Inline(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub data: Data,
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub refs: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wrl2 {
    pub nodes: Vec<Node>,
    pub apply_unit_conversion: bool,
    pub use_inline: bool,
    nesting: usize,
}

const MAX_NESTING: usize = 256;

const BAD_NAMES: [&str; 14] =
    ["DEF", "EXTERNPROTO", "FALSE", "IS", "NULL", "PROTO", "ROUTE", "TO", "TRUE", "USE", "eventIn", "eventOut", "exposedField", "field"];

fn bad_name_char(c: char) -> bool {
    matches!(c, '"' | '\'' | '#' | ',' | '.' | '\\' | '[' | ']' | '{' | '}' | '\u{0}'..='\u{6}' | '\u{9}'..='\u{f}' | '\u{11}'..='\u{1f}')
}

fn scaled(v: [f32; 3]) -> [f32; 3] {
    [v[0] * 2.54, v[1] * 2.54, v[2] * 2.54]
}

impl Wrl2 {
    pub fn new(use_inline: bool, apply_unit_conversion: bool) -> Wrl2 {
        let base = Node { data: Data::Base, name: String::new(), parent: None, children: Vec::new(), refs: Vec::new() };
        Wrl2 { nodes: vec![base], apply_unit_conversion, use_inline, nesting: 0 }
    }

    pub fn node_type(&self, node: usize) -> NodeType {
        match self.nodes[node].data {
            Data::Base => NodeType::Base,
            Data::Transform(_) => NodeType::Transform,
            Data::Switch { .. } => NodeType::Switch,
            Data::Shape { .. } => NodeType::Shape,
            Data::Appearance { .. } => NodeType::Appearance,
            Data::Material(_) => NodeType::Material,
            Data::FaceSet(_) => NodeType::IndexedFaceSet,
            Data::LineSet { .. } => NodeType::IndexedLineSet,
            Data::PointSet { .. } => NodeType::PointSet,
            Data::Coords(_) => NodeType::Coordinate,
            Data::Normals => NodeType::Normal,
            Data::Color(_) => NodeType::Color,
            Data::Box(_) => NodeType::Box,
            Data::Inline(_) => NodeType::Inline,
        }
    }

    fn new_node(&mut self, data: Data, parent: usize) -> usize {
        self.nodes.push(Node { data, name: String::new(), parent: Some(parent), children: Vec::new(), refs: Vec::new() });
        let node = self.nodes.len() - 1;
        self.add_child_node(parent, node);
        node
    }

    fn is_dangling(&self, node: usize) -> bool {
        self.nodes[node].parent.is_none_or(|p| !matches!(self.node_type(p), NodeType::Transform | NodeType::Switch))
    }

    fn slot(&mut self, parent: usize, kind: NodeType) -> Result<Option<&mut Option<usize>>, ()> {
        let data = &mut self.nodes[parent].data;
        match data {
            Data::Base | Data::Transform(_) | Data::Switch { .. } => Ok(None),
            Data::Shape { appearance, geometry } => match kind {
                NodeType::Appearance => Ok(Some(appearance)),
                NodeType::Box | NodeType::IndexedFaceSet | NodeType::IndexedLineSet | NodeType::PointSet => Ok(Some(geometry)),
                _ => Err(()),
            },
            Data::Appearance { material } => match kind {
                NodeType::Material => Ok(Some(material)),
                _ => Err(()),
            },
            Data::FaceSet(face_set) => match kind {
                NodeType::Color => Ok(Some(&mut face_set.color)),
                NodeType::Coordinate => Ok(Some(&mut face_set.coord)),
                NodeType::Normal => Ok(Some(&mut face_set.normal)),
                _ => Err(()),
            },
            Data::LineSet { color, coord } | Data::PointSet { color, coord } => match kind {
                NodeType::Color => Ok(Some(color)),
                NodeType::Coordinate => Ok(Some(coord)),
                _ => Err(()),
            },
            Data::Material(_) | Data::Coords(_) | Data::Normals | Data::Color(_) | Data::Box(_) | Data::Inline(_) => Err(()),
        }
    }

    fn add_child_node(&mut self, parent: usize, node: usize) -> bool {
        let kind = self.node_type(node);
        match self.slot(parent, kind) {
            Err(()) => false,
            Ok(None) => self.base_add_child(parent, node),
            Ok(Some(slot)) => {
                if slot.is_some() {
                    return false;
                }
                *slot = Some(node);
                self.base_add_child(parent, node)
            }
        }
    }

    fn base_add_child(&mut self, parent: usize, node: usize) -> bool {
        if self.nodes[parent].children.contains(&node) {
            return false;
        }
        self.nodes[parent].children.push(node);
        if self.nodes[node].parent != Some(parent) {
            self.set_parent(node, Some(parent));
        }
        true
    }

    fn add_ref_node(&mut self, parent: usize, node: usize) -> bool {
        let kind = self.node_type(node);
        if matches!(self.node_type(parent), NodeType::Transform | NodeType::Switch) && kind == NodeType::Shape && self.is_dangling(node) {
            if self.nodes[node].parent.is_some() {
                self.set_parent(node, Some(parent));
            }
            if !self.base_add_child(parent, node) {
                self.set_parent(node, None);
                return false;
            }
        }
        match self.slot(parent, kind) {
            Err(()) => return false,
            Ok(None) => {}
            Ok(Some(slot)) => {
                if slot.is_some() {
                    return false;
                }
                *slot = Some(node);
            }
        }
        if !self.nodes[parent].refs.contains(&node) {
            self.nodes[parent].refs.push(node);
        }
        true
    }

    fn set_parent(&mut self, node: usize, parent: Option<usize>) {
        if parent == self.nodes[node].parent {
            return;
        }
        if let Some(old) = self.nodes[node].parent {
            self.unlink_child_node(old, node);
        }
        self.nodes[node].parent = parent;
        if let Some(parent) = parent {
            self.add_child_node(parent, node);
        }
    }

    fn unlink_child_node(&mut self, parent: usize, node: usize) {
        let owned = self.nodes[node].parent == Some(parent);
        let clear = |field: &mut Option<usize>| {
            if *field == Some(node) {
                *field = None;
            }
        };
        match &mut self.nodes[parent].data {
            Data::Shape { appearance, geometry } => {
                if *appearance == Some(node) {
                    *appearance = None;
                } else {
                    clear(geometry);
                }
            }
            Data::Appearance { material } if owned => clear(material),
            Data::FaceSet(face_set) if owned => {
                if face_set.color == Some(node) {
                    face_set.color = None;
                } else if face_set.coord == Some(node) {
                    face_set.coord = None;
                } else {
                    clear(&mut face_set.normal);
                }
            }
            Data::LineSet { color, coord } | Data::PointSet { color, coord } if owned => {
                if *color == Some(node) {
                    *color = None;
                } else {
                    clear(coord);
                }
            }
            _ => {}
        }
        self.nodes[parent].children.retain(|&child| child != node);
    }

    fn find_node(&self, node: usize, name: &str, caller: Option<usize>) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        if self.nodes[node].name == name {
            return Some(node);
        }
        for &child in &self.nodes[node].children {
            if Some(child) != caller {
                if let Some(found) = self.find_node(child, name, Some(node)) {
                    return Some(found);
                }
            }
        }
        match self.nodes[node].parent {
            Some(parent) if caller != Some(parent) => self.find_node(parent, name, Some(node)),
            _ => None,
        }
    }

    fn set_name(&mut self, node: usize, name: String) -> bool {
        if node == 0 || name.is_empty() || BAD_NAMES.contains(&name.as_str()) || name.as_bytes()[0].is_ascii_digit() || name.chars().any(bad_name_char) {
            return false;
        }
        self.nodes[node].name = name;
        true
    }

    pub fn read(&mut self, proc: &mut WrlProc) -> bool {
        while self.read_node(proc, 0).is_some() && !proc.eof() {}
        proc.eof()
    }

    fn read_node(&mut self, proc: &mut WrlProc, parent: usize) -> Option<Option<usize>> {
        if self.nesting == MAX_NESTING {
            return None;
        }
        self.nesting += 1;
        let node = self.read_one_node(proc, parent);
        self.nesting -= 1;
        node
    }

    fn read_one_node(&mut self, proc: &mut WrlProc, parent: usize) -> Option<Option<usize>> {
        let glob = proc.read_name()?;
        match glob.as_str() {
            "USE" => {
                let name = proc.read_name()?;
                let Some(found) = self.find_node(parent, &name, None) else {
                    return Some(None);
                };
                self.add_ref_node(parent, found).then_some(Some(found))
            }
            "DEF" => {
                let name = proc.read_name()?;
                let node = self.read_node(proc, parent)?;
                match node {
                    Some(node) if !self.set_name(node, name) => None,
                    _ => Some(node),
                }
            }
            "PROTO" => {
                proc.read_name()?;
                proc.discard_list().then_some(None)
            }
            "EXTERNPROTO" => {
                proc.read_name()?;
                proc.read_name()?;
                proc.discard_list().then_some(None)
            }
            "ROUTE" => {
                proc.read_glob()?;
                proc.read_glob()?;
                proc.read_glob()?;
                Some(None)
            }
            "Appearance" => self.read_appearance(proc, parent).map(Some),
            "Box" => self.read_box(proc, parent).map(Some),
            "Color" => self.read_vectors(proc, parent, "color", Data::Color(Vec::new())).map(Some),
            "Coordinate" => self.read_vectors(proc, parent, "point", Data::Coords(Vec::new())).map(Some),
            "IndexedFaceSet" => self.read_face_set(proc, parent).map(Some),
            "IndexedLineSet" => self.read_line_set(proc, parent).map(Some),
            "PointSet" => self.read_point_set(proc, parent).map(Some),
            "Material" => self.read_material(proc, parent).map(Some),
            "Normal" => self.read_vectors(proc, parent, "vector", Data::Normals).map(Some),
            "Shape" => self.read_shape(proc, parent).map(Some),
            "Switch" => self.read_switch(proc, parent).map(Some),
            "Transform" | "Group" => self.read_transform(proc, parent).map(Some),
            "Inline" if self.use_inline => self.read_inline(proc, parent).map(Some),
            _ => proc.discard_node().then_some(None),
        }
    }

    fn open(proc: &mut WrlProc) -> Option<()> {
        let tok = proc.peek();
        if proc.eof() || tok != b'{' {
            return None;
        }
        proc.pop();
        Some(())
    }

    fn read_fields(proc: &mut WrlProc, mut field: impl FnMut(&mut WrlProc, &str) -> Option<()>) -> Option<()> {
        Self::open(proc)?;
        while let Some(name) = Self::next_field(proc)? {
            field(proc, &name)?;
        }
        Some(())
    }

    fn read_children(&mut self, proc: &mut WrlProc, parent: usize) -> Option<Vec<usize>> {
        let tok = proc.peek();
        if proc.eof() {
            return None;
        }
        let mut read = Vec::new();
        if tok != b'[' {
            read.extend(self.read_node(proc, parent)?);
            if proc.peek() == b',' {
                proc.pop();
            }
            return Some(read);
        }
        proc.pop();
        loop {
            if proc.peek() == b']' {
                proc.pop();
                return Some(read);
            }
            read.extend(self.read_node(proc, parent)?);
            if proc.peek() == b',' {
                proc.pop();
            }
        }
    }

    fn next_field(proc: &mut WrlProc) -> Option<Option<String>> {
        if proc.peek() == b'}' {
            proc.pop();
            return Some(None);
        }
        proc.read_name().map(Some)
    }

    fn read_node_fields(&mut self, proc: &mut WrlProc, node: usize, fields: &[&str]) -> Option<usize> {
        Self::open(proc)?;
        while let Some(field) = Self::next_field(proc)? {
            if !fields.contains(&field.as_str()) {
                return None;
            }
            self.read_node(proc, node)?;
        }
        Some(node)
    }

    fn read_transform(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let transform = TransformNode {
            center: [0.0; 3],
            rotation: [0.0, 0.0, 1.0, 0.0],
            scale: [1.0; 3],
            scale_orientation: [0.0, 0.0, 1.0, 0.0],
            translation: [0.0; 3],
        };
        let node = self.new_node(Data::Transform(transform), parent);
        Self::open(proc)?;
        while let Some(field) = Self::next_field(proc)? {
            match field.as_str() {
                "center" => {
                    let mut center = proc.read_sf_vec3f()?;
                    if self.apply_unit_conversion {
                        center = scaled(center);
                    }
                    self.transform_mut(node).center = center;
                }
                "rotation" => self.transform_mut(node).rotation = proc.read_sf_rotation()?,
                "scale" => {
                    let scale = proc.read_sf_vec3f()?;
                    self.transform_mut(node).scale = scale;
                    if parent == 0 && scale.iter().any(|s| (s - 1.0).abs() > 0.001) {
                        self.apply_unit_conversion = false;
                    }
                }
                "scaleOrientation" => self.transform_mut(node).scale_orientation = proc.read_sf_rotation()?,
                "translation" => {
                    let mut translation = proc.read_sf_vec3f()?;
                    if self.apply_unit_conversion {
                        translation = scaled(translation);
                    }
                    self.transform_mut(node).translation = translation;
                }
                "children" => {
                    self.read_children(proc, node)?;
                }
                _ => return None,
            }
        }
        Some(node)
    }

    fn transform_mut(&mut self, node: usize) -> &mut TransformNode {
        match &mut self.nodes[node].data {
            Data::Transform(transform) => transform,
            _ => unreachable!("a transform node"),
        }
    }

    fn read_switch(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::Switch { which_choice: -1, choices: Vec::new() }, parent);
        Self::open(proc)?;
        while let Some(field) = Self::next_field(proc)? {
            match field.as_str() {
                "whichChoice" => {
                    let value = proc.read_sf_int()?;
                    if let Data::Switch { which_choice, .. } = &mut self.nodes[node].data {
                        *which_choice = value;
                    }
                }
                "choice" => {
                    let read = self.read_children(proc, node)?;
                    if let Data::Switch { choices, .. } = &mut self.nodes[node].data {
                        choices.extend(read);
                    }
                }
                _ => return None,
            }
        }
        Some(node)
    }

    fn read_shape(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::Shape { appearance: None, geometry: None }, parent);
        self.read_node_fields(proc, node, &["appearance", "geometry"])
    }

    fn read_appearance(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::Appearance { material: None }, parent);
        self.read_node_fields(proc, node, &["material", "texture", "textureTransform"])
    }

    fn read_material(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let mut m = MaterialNode {
            diffuse_color: [0.8; 3],
            emissive_color: [0.0; 3],
            specular_color: [0.0; 3],
            ambient_intensity: 0.2,
            shininess: 0.2,
            transparency: 0.0,
        };
        let node = self.new_node(Data::Material(m.clone()), parent);
        Self::read_fields(proc, |proc, glob| {
            match glob {
                "specularColor" => m.specular_color = proc.read_sf_vec3f()?,
                "diffuseColor" => m.diffuse_color = proc.read_sf_vec3f()?,
                "emissiveColor" => m.emissive_color = proc.read_sf_vec3f()?,
                "shininess" => m.shininess = proc.read_sf_float()?,
                "transparency" => m.transparency = proc.read_sf_float()?,
                "ambientIntensity" => m.ambient_intensity = proc.read_sf_float()?,
                _ => return None,
            }
            Some(())
        })?;
        self.nodes[node].data = Data::Material(m);
        Some(node)
    }

    fn read_face_set(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let face_set = FaceSetNode {
            color: None,
            coord: None,
            normal: None,
            ccw: true,
            color_per_vertex: true,
            crease_limit: 0.74317,
            color_index: Vec::new(),
            coord_index: Vec::new(),
        };
        let node = self.new_node(Data::FaceSet(face_set), parent);
        Self::open(proc)?;
        while let Some(field) = Self::next_field(proc)? {
            match field.as_str() {
                "ccw" => {
                    let value = proc.read_sf_bool()?;
                    self.face_set_mut(node).ccw = value;
                }
                "colorPerVertex" => {
                    let value = proc.read_sf_bool()?;
                    self.face_set_mut(node).color_per_vertex = value;
                }
                "convex" | "normalPerVertex" | "solid" => {
                    proc.read_sf_bool()?;
                }
                "creaseAngle" => {
                    let mut angle = proc.read_sf_float()?;
                    if angle < 0.0 {
                        angle = 0.0;
                    } else if f64::from(angle) > FRAC_PI_2 {
                        angle = FRAC_PI_2 as f32;
                    }
                    self.face_set_mut(node).crease_limit = angle.cos();
                }
                "colorIndex" => {
                    let value = proc.read_mf_int()?;
                    self.face_set_mut(node).color_index = value;
                }
                "coordIndex" => {
                    let value = proc.read_mf_int()?;
                    self.face_set_mut(node).coord_index = value;
                }
                "normalIndex" => {
                    proc.read_mf_int()?;
                }
                "color" | "coord" | "normal" | "texCoord" => {
                    self.read_node(proc, node)?;
                }
                _ => return None,
            }
        }
        Some(node)
    }

    fn face_set_mut(&mut self, node: usize) -> &mut FaceSetNode {
        match &mut self.nodes[node].data {
            Data::FaceSet(face_set) => face_set,
            _ => unreachable!("a face set node"),
        }
    }

    fn read_line_set(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::LineSet { color: None, coord: None }, parent);
        Self::open(proc)?;
        while let Some(field) = Self::next_field(proc)? {
            match field.as_str() {
                "colorPerVertex" => {
                    proc.read_sf_bool()?;
                }
                "colorIndex" | "coordIndex" => {
                    proc.read_mf_int()?;
                }
                "color" | "coord" => {
                    self.read_node(proc, node)?;
                }
                _ => return None,
            }
        }
        Some(node)
    }

    fn read_point_set(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::PointSet { color: None, coord: None }, parent);
        self.read_node_fields(proc, node, &["color", "coord"])
    }

    fn read_vectors(&mut self, proc: &mut WrlProc, parent: usize, field: &str, empty: Data) -> Option<usize> {
        let node = self.new_node(empty, parent);
        Self::open(proc)?;
        if proc.peek() == b'}' {
            proc.pop();
            return Some(node);
        }
        if proc.read_name()? != field {
            return None;
        }
        let mut values = proc.read_mf_vec3f()?;
        match &mut self.nodes[node].data {
            Data::Coords(points) => {
                if self.apply_unit_conversion {
                    values.iter_mut().for_each(|p| *p = scaled(*p));
                }
                *points = values;
            }
            Data::Color(colors) => *colors = values,
            _ => {}
        }
        if proc.peek() == b'}' {
            proc.pop();
            return Some(node);
        }
        None
    }

    fn read_box(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::Box([2.0; 3]), parent);
        Self::open(proc)?;
        if proc.peek() == b'}' {
            proc.pop();
            return Some(node);
        }
        if proc.read_name()? != "size" {
            return None;
        }
        self.nodes[node].data = Data::Box(scaled(proc.read_sf_vec3f()?));
        if proc.peek() == b'}' {
            proc.pop();
            return Some(node);
        }
        None
    }

    fn read_inline(&mut self, proc: &mut WrlProc, parent: usize) -> Option<usize> {
        let node = self.new_node(Data::Inline(Vec::new()), parent);
        Self::open(proc)?;
        loop {
            let tok = proc.peek();
            if tok == 0 {
                return None;
            }
            if tok == b'}' {
                proc.pop();
                return Some(node);
            }
            match proc.read_name()?.as_str() {
                "url" => {
                    let url = proc.read_mf_string()?;
                    self.nodes[node].data = Data::Inline(url);
                }
                "bboxCenter" | "bboxSize" => {
                    proc.read_sf_vec3f()?;
                }
                _ => return None,
            }
        }
    }
}
