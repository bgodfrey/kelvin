// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (WriteSTEP, CompressSTEP); the AP214 entities are those that STEPCAFControl_Writer writes for an assembly of bodies with colours and names.

use std::collections::HashMap;
use std::fmt::Write;

use super::component::Affine;
use super::exact::ExactModel;
use super::mesh::{Point, Triangle};
use super::model::{Body, Material, Solid};
use super::prism::{prism_faces, triangle_specs, ArcEdge, Corner, Cylinder, FaceSpec};
use crate::geom::xyz::{length, sub};
use crate::geom::V2;
use crate::pcb::export::DateTime;

pub struct StepNames<'a> {
    pub file_name: &'a str,
    pub product_name: &'a str,
}

struct Writer {
    text: String,
    next: usize,
}

impl Writer {
    fn add(&mut self, entity: &str) -> usize {
        let id = self.next;
        self.next += 1;
        let _ = write!(self.text, "#{id}={entity};\n");
        id
    }

    fn triple(&mut self, entity: &str, values: Point) -> usize {
        let [x, y, z] = values.map(number);
        let id = self.next;
        self.next += 1;
        let _ = write!(self.text, "#{id}={entity}('',({x},{y},{z}));\n");
        id
    }
}

fn number(value: f64) -> String {
    let rounded = (value * 1e9).round() / 1e9;
    let text = format!("{rounded}");
    if text.contains('.') || text.contains('e') { text } else { format!("{text}.") }
}

fn quote(text: &str) -> String {
    text.replace('\'', "''")
}

fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.0031308 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 }
}

struct Topology<'a> {
    writer: &'a mut Writer,
    directions: HashMap<[i64; 3], usize>,
    vertices: HashMap<[i64; 3], usize>,
    edges: HashMap<(usize, usize), usize>,
    arcs: HashMap<(usize, usize, [i64; 4]), usize>,
}

fn key(point: Point) -> [i64; 3] {
    point.map(|value| (value * 1e6).round() as i64)
}

impl<'a> Topology<'a> {
    fn new(writer: &'a mut Writer) -> Topology<'a> {
        Topology { writer, directions: HashMap::new(), vertices: HashMap::new(), edges: HashMap::new(), arcs: HashMap::new() }
    }

    fn vertex(&mut self, point: Point) -> usize {
        let k = key(point);
        if let Some(&id) = self.vertices.get(&k) {
            return id;
        }
        let cartesian = self.writer.triple("CARTESIAN_POINT", point);
        let id = self.writer.add(&format!("VERTEX_POINT('',#{cartesian})"));
        self.vertices.insert(k, id);
        id
    }

    fn direction(&mut self, vector: Point) -> usize {
        let k = key(vector.map(|value| value * 1e3));
        if let Some(&id) = self.directions.get(&k) {
            return id;
        }
        let id = self.writer.triple("DIRECTION", vector);
        self.directions.insert(k, id);
        id
    }

    fn edge(&mut self, a: Point, b: Point) -> (usize, bool) {
        let (va, vb) = (self.vertex(a), self.vertex(b));
        let (low, high, forward) = if va <= vb { (va, vb, true) } else { (vb, va, false) };
        if let Some(&edge) = self.edges.get(&(low, high)) {
            return (edge, forward);
        }
        let (start, end) = if forward { (a, b) } else { (b, a) };
        let delta = sub(end, start);
        let length = length(delta);
        let unit = if length > 0.0 { delta.map(|value| value / length) } else { [1.0, 0.0, 0.0] };
        let origin = self.writer.triple("CARTESIAN_POINT", start);
        let direction = self.direction(unit);
        let vector = self.writer.add(&format!("VECTOR('',#{direction},{})", number(length)));
        let line = self.writer.add(&format!("LINE('',#{origin},#{vector})"));
        let edge = self.writer.add(&format!("EDGE_CURVE('',#{low},#{high},#{line},.T.)"));
        self.edges.insert((low, high), edge);
        (edge, forward)
    }

    fn axis_placement(&mut self, origin: Point) -> usize {
        let location = self.writer.triple("CARTESIAN_POINT", origin);
        let axis = self.direction([0.0, 0.0, 1.0]);
        let reference = self.direction([1.0, 0.0, 0.0]);
        self.writer.add(&format!("AXIS2_PLACEMENT_3D('',#{location},#{axis},#{reference})"))
    }

    fn arc_edge(&mut self, a: Point, b: Point, arc: ArcEdge) -> (usize, bool) {
        let (start, end) = if arc.ccw { (a, b) } else { (b, a) };
        let (first, second) = (self.vertex(start), self.vertex(end));
        let key = (first, second, [arc.center[0], arc.center[1], arc.radius, start[2]].map(|value| (value * 1e6).round() as i64));
        if let Some(&edge) = self.arcs.get(&key) {
            return (edge, arc.ccw);
        }
        let placement = self.axis_placement([arc.center[0], arc.center[1], start[2]]);
        let circle = self.writer.add(&format!("CIRCLE('',#{placement},{})", number(arc.radius)));
        let edge = self.writer.add(&format!("EDGE_CURVE('',#{first},#{second},#{circle},.T.)"));
        self.arcs.insert(key, edge);
        (edge, arc.ccw)
    }

    fn loop_of(&mut self, corners: &[Corner]) -> usize {
        let mut oriented = String::new();
        for (index, corner) in corners.iter().enumerate() {
            let next = corners[(index + 1) % corners.len()].point;
            let (edge, forward) = match corner.arc {
                Some(arc) => self.arc_edge(corner.point, next, arc),
                None => self.edge(corner.point, next),
            };
            let id = self.writer.add(&format!("ORIENTED_EDGE('',*,*,#{edge},{})", if forward { ".T." } else { ".F." }));
            if index > 0 {
                oriented.push(',');
            }
            let _ = write!(oriented, "#{id}");
        }
        self.writer.add(&format!("EDGE_LOOP('',({oriented}))"))
    }

    fn plane(&mut self, origin: Point, normal: Point, reference: Point) -> usize {
        let location = self.writer.triple("CARTESIAN_POINT", origin);
        let axis = self.direction(normal);
        let direction = self.direction(reference);
        let placement = self.writer.add(&format!("AXIS2_PLACEMENT_3D('',#{location},#{axis},#{direction})"));
        self.writer.add(&format!("PLANE('',#{placement})"))
    }

    fn cylinder(&mut self, cylinder: &Cylinder, z: f64) -> usize {
        let placement = self.axis_placement([cylinder.center[0], cylinder.center[1], z]);
        self.writer.add(&format!("CYLINDRICAL_SURFACE('',#{placement},{})", number(cylinder.radius)))
    }

    fn face(&mut self, spec: &FaceSpec) -> usize {
        let first = spec.loops[0][0].point;
        let (surface, sense) = match &spec.cylinder {
            Some(cylinder) => (self.cylinder(cylinder, first[2]), cylinder.outward),
            None => (self.plane(first, spec.normal, spec.reference), true),
        };
        let mut bounds = String::new();
        for (index, corners) in spec.loops.iter().enumerate() {
            let edge_loop = self.loop_of(corners);
            let kind = if index == 0 { "FACE_OUTER_BOUND" } else { "FACE_BOUND" };
            let id = self.writer.add(&format!("{kind}('',#{edge_loop},.T.)"));
            if index > 0 {
                bounds.push(',');
            }
            let _ = write!(bounds, "#{id}");
        }
        self.writer.add(&format!("ADVANCED_FACE('',({bounds}),#{surface},{})", if sense { ".T." } else { ".F." }))
    }
}

fn solid_faces(topology: &mut Topology<'_>, solid: &Solid, origin: V2) -> (Vec<usize>, bool) {
    let (specs, flat) = prism_faces(solid, origin, true);
    (specs.iter().map(|spec| topology.face(spec)).collect(), flat)
}

fn triangle_faces(topology: &mut Topology<'_>, triangles: &[Triangle]) -> (Vec<usize>, bool) {
    let specs = triangle_specs(triangles);
    let mut directed: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    for spec in &specs {
        let corners = &spec.loops[0];
        for (index, corner) in corners.iter().enumerate() {
            *directed.entry((key(corner.point), key(corners[(index + 1) % corners.len()].point))).or_default() += 1;
        }
    }
    let closed = !directed.is_empty() && directed.iter().all(|(&(a, b), &count)| count == 1 && directed.get(&(b, a)) == Some(&1));
    (specs.iter().map(|spec| topology.face(spec)).collect(), !closed)
}

fn style(writer: &mut Writer, material: Material, item: usize) -> usize {
    let [red, green, blue, _] = material.color;
    let colour = writer.add(&format!("COLOUR_RGB('',{},{},{})", number(f64::from(linear_to_srgb(red))), number(f64::from(linear_to_srgb(green))), number(f64::from(linear_to_srgb(blue)))));
    let fill = writer.add(&format!("FILL_AREA_STYLE_COLOUR('',#{colour})"));
    let area = writer.add(&format!("FILL_AREA_STYLE('',(#{fill}))"));
    let surface_fill = writer.add(&format!("SURFACE_STYLE_FILL_AREA(#{area})"));
    let side = writer.add(&format!("SURFACE_SIDE_STYLE('',(#{surface_fill}))"));
    let usage = writer.add(&format!("SURFACE_STYLE_USAGE(.BOTH.,#{side})"));
    let assignment = writer.add(&format!("PRESENTATION_STYLE_ASSIGNMENT((#{usage}))"));
    writer.add(&format!("STYLED_ITEM('',(#{assignment}),#{item})"))
}

pub struct StepBoard {
    pub name: String,
    pub bodies: Vec<Body>,
    pub pose: Affine,
}

pub fn write_step(bodies: &[Body], origin: V2, names: &StepNames<'_>, generator: &str) -> Vec<u8> {
    write_all(&[(names.product_name, bodies, None)], origin, names, generator)
}

pub fn write_step_assembly(boards: &[StepBoard], origin: V2, names: &StepNames<'_>, generator: &str) -> Vec<u8> {
    let placed: Vec<_> = boards.iter().map(|board| (board.name.as_str(), board.bodies.as_slice(), Some(board.pose))).collect();
    write_all(&placed, origin, names, generator)
}

fn placement_of(writer: &mut Writer, m: &Affine) -> usize {
    let location = writer.triple("CARTESIAN_POINT", m.map(|row| row[3]));
    let z = writer.triple("DIRECTION", m.map(|row| row[2]));
    let x = writer.triple("DIRECTION", m.map(|row| row[0]));
    writer.add(&format!("AXIS2_PLACEMENT_3D('',#{location},#{z},#{x})"))
}

fn write_all(boards: &[(&str, &[Body], Option<Affine>)], origin: V2, names: &StepNames<'_>, generator: &str) -> Vec<u8> {
    let mut writer = Writer { text: String::new(), next: 1 };
    let application = writer.add("APPLICATION_CONTEXT('core data for automotive mechanical design processes')");
    writer.add(&format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{application})"));
    let product_context = writer.add(&format!("PRODUCT_CONTEXT('',#{application},'mechanical')"));
    let definition_context = writer.add(&format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{application},'design')"));
    let length = writer.add("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
    let angle = writer.add("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))");
    let solid_angle = writer.add("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())");
    let uncertainty = writer.add(&format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#{length},'distance_accuracy_value','confusion accuracy')"));
    let context = writer.add(&format!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{uncertainty}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle},#{solid_angle}))REPRESENTATION_CONTEXT('Context3D','3D Context with UNIT and UNCERTAINTY'))"));
    let origin_point = writer.add("CARTESIAN_POINT('',(0.,0.,0.))");
    let z_axis = writer.add("DIRECTION('',(0.,0.,1.))");
    let x_axis = writer.add("DIRECTION('',(1.,0.,0.))");
    let identity = writer.add(&format!("AXIS2_PLACEMENT_3D('',#{origin_point},#{z_axis},#{x_axis})"));

    #[derive(Clone, Copy)]
    struct Product {
        definition: usize,
        representation: usize,
    }
    let product = |writer: &mut Writer, name: &str, items: Vec<usize>, surface: bool| -> Product {
        let product = writer.add(&format!("PRODUCT('{0}','{0}','',(#{product_context}))", quote(name)));
        let formation = writer.add(&format!("PRODUCT_DEFINITION_FORMATION('','',#{product})"));
        let definition = writer.add(&format!("PRODUCT_DEFINITION('design','',#{formation},#{definition_context})"));
        let shape = writer.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{definition})"));
        let mut list = items.iter().map(|item| format!("#{item}")).collect::<Vec<_>>();
        list.push(format!("#{identity}"));
        let kind = if surface { "MANIFOLD_SURFACE_SHAPE_REPRESENTATION" } else { "ADVANCED_BREP_SHAPE_REPRESENTATION" };
        let representation = writer.add(&format!("{kind}('{}',({}),#{context})", quote(name), list.join(",")));
        writer.add(&format!("SHAPE_DEFINITION_REPRESENTATION(#{shape},#{representation})"));
        Product { definition, representation }
    };

    let build = |writer: &mut Writer, body: &Body| -> Option<Product> {
        let mut items = Vec::new();
        let mut styled = Vec::new();
        let mut surface = false;
        {
            let mut topology = Topology::new(writer);
            let mut shells: Vec<(Vec<usize>, bool, Material)> = Vec::new();
            for solid in &body.solids {
                let (faces, flat) = solid_faces(&mut topology, solid, origin);
                if !faces.is_empty() {
                    shells.push((faces, flat, body.material));
                }
            }
            let parts = body.instance.as_ref().map_or(&body.parts, |instance| &*instance.parts);
            for part in parts {
                let (faces, open) = triangle_faces(&mut topology, &part.triangles);
                if !faces.is_empty() {
                    shells.push((faces, open, part.material));
                }
            }
            for (faces, open, material) in shells {
                let list = faces.iter().map(|face| format!("#{face}")).collect::<Vec<_>>().join(",");
                let item = if open {
                    let shell = topology.writer.add(&format!("OPEN_SHELL('',({list}))"));
                    topology.writer.add(&format!("SHELL_BASED_SURFACE_MODEL('{}',(#{shell}))", quote(&body.product)))
                } else {
                    let shell = topology.writer.add(&format!("CLOSED_SHELL('',({list}))"));
                    topology.writer.add(&format!("MANIFOLD_SOLID_BREP('{}',#{shell})", quote(&body.product)))
                };
                items.push(item);
                surface |= open;
                styled.push((item, material));
            }
        }
        if items.is_empty() {
            return None;
        }
        let made = product(writer, &body.product, items, surface);
        let styles: Vec<usize> = styled.into_iter().filter(|(_, material)| material.color[..3].iter().any(|channel| *channel < 0.99999)).map(|(item, material)| style(writer, material, item)).collect();
        if !styles.is_empty() {
            writer.add(&format!("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({}),#{context})", styles.iter().map(|s| format!("#{s}")).collect::<Vec<_>>().join(",")));
        }
        Some(made)
    };

    let occurrence = |writer: &mut Writer, index: usize, name: &str, parent: Product, child: Product, placement: usize| {
        let usage = writer.add(&format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE('{0}','{1}','{1}',#{2},#{3},$)", index, quote(name), parent.definition, child.definition));
        let shape = writer.add(&format!("PRODUCT_DEFINITION_SHAPE('','',#{usage})"));
        let transformation = writer.add(&format!("ITEM_DEFINED_TRANSFORMATION('','',#{identity},#{placement})"));
        let relation = writer.add(&format!("(REPRESENTATION_RELATIONSHIP('','',#{},#{})REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{transformation})SHAPE_REPRESENTATION_RELATIONSHIP())", child.representation, parent.representation));
        writer.add(&format!("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#{relation},#{shape})"));
    };

    let build_exact = |writer: &mut Writer, body: &Body, exact: &ExactModel| -> Product {
        let wrapper = product(writer, &body.product, Vec::new(), false);
        let (count, roots) = exact.copy_into(writer.next, &mut writer.text);
        writer.next += count;
        for (index, root) in roots.iter().enumerate() {
            occurrence(writer, index + 1, &body.product, wrapper, Product { definition: root.definition, representation: root.representation }, identity);
        }
        wrapper
    };

    let mut shared: HashMap<&str, Product> = HashMap::new();
    let mut placed: Vec<(&str, Product, Affine)> = Vec::new();
    for (board, bodies, pose) in boards {
        let mut children: Vec<(&str, Product, Option<Affine>)> = Vec::new();
        for body in *bodies {
            let key = body.instance.as_ref().map(|instance| instance.key.as_str());
            let made = match key.and_then(|key| shared.get(key)) {
                Some(made) => *made,
                None => {
                    let exact = body.instance.as_ref().and_then(|instance| instance.exact.as_deref());
                    let built = match exact {
                        Some(exact) => Some(build_exact(&mut writer, body, exact)),
                        None => build(&mut writer, body),
                    };
                    let Some(made) = built else { continue };
                    if let Some(key) = key {
                        shared.insert(key, made);
                    }
                    made
                }
            };
            children.push((body.name.as_str(), made, body.instance.as_ref().map(|instance| instance.matrix)));
        }
        let root = product(&mut writer, &if pose.is_some() { (*board).to_owned() } else { format!("{board} 1") }, Vec::new(), false);
        for (index, (name, child, matrix)) in children.iter().enumerate() {
            let placement = matrix.as_ref().map_or(identity, |matrix| placement_of(&mut writer, matrix));
            occurrence(&mut writer, index + 1, name, root, *child, placement);
        }
        placed.extend(pose.map(|pose| (*board, root, pose)));
    }
    if !placed.is_empty() {
        let root = product(&mut writer, names.product_name, Vec::new(), false);
        for (index, (name, board, pose)) in placed.iter().enumerate() {
            let placement = placement_of(&mut writer, pose);
            occurrence(&mut writer, index + 1, name, root, *board, placement);
        }
    }
    let header = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('KiCad electronic assembly'),'2;1');\nFILE_NAME('{}','{}',('Pcbnew'),('Kicad'),'{}','KiCad to STEP converter','Unknown');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n",
        quote(names.file_name),
        DateTime::now().iso8601(),
        quote(generator)
    );
    format!("{header}{}ENDSEC;\nEND-ISO-10303-21;\n", writer.text).into_bytes()
}

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).expect("a vector accepts bytes");
    encoder.finish().expect("a vector accepts bytes")
}
