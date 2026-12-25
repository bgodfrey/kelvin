// Port of KiCad 10.0.8 pcbnew/python/scripting/pcbnew_utils_3d.cpp (UTILS_STEP_MODEL::SaveSTEP, STEPCAFControl_Writer with colour and name mode),
// writing each colour group as one MANIFOLD_SOLID_BREP of triangular planar faces in place of the exact surfaces of OpenCASCADE.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::model::{Placement, SaveError};
use super::{Mesh, Meshes};
use crate::geom::xyz::{cross, length, sub};

type Point = [f64; 3];

fn real(value: f64) -> String {
    let text = format!("{value:?}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if mantissa.contains('.') => format!("{mantissa}E{exponent}"),
        Some((mantissa, exponent)) => format!("{mantissa}.E{exponent}"),
        None => text,
    }
}

fn tuple(values: &[f64]) -> String {
    values.iter().map(|value| real(*value)).collect::<Vec<_>>().join(",")
}

fn list(ids: &[usize]) -> String {
    ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(",")
}

fn unit(a: Point) -> Option<Point> {
    let norm = length(a);
    (norm.is_finite() && norm > 0.0).then(|| a.map(|component| component / norm))
}

struct Entities {
    bodies: Vec<Cow<'static, str>>,
}

impl Entities {
    fn add(&mut self, body: impl Into<Cow<'static, str>>) -> usize {
        self.bodies.push(body.into());
        self.bodies.len()
    }

    fn reserve(&mut self) -> usize {
        self.add("")
    }

    fn direction(&mut self, direction: Point) -> usize {
        self.add(format!("DIRECTION('',({}))", tuple(&direction)))
    }

    fn placement(&mut self, origin: usize, axis: Point, reference: Point) -> usize {
        let axis = self.direction(axis);
        let reference = self.direction(reference);
        self.add(format!("AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"))
    }
}

struct Corner {
    point: usize,
    vertex: usize,
}

struct Solid<'a> {
    entities: &'a mut Entities,
    points: &'a [Point],
    corners: HashMap<usize, Corner>,
    edges: HashMap<(usize, usize), (usize, usize)>,
}

impl Solid<'_> {
    fn corner(&mut self, index: usize) -> usize {
        if let Some(corner) = self.corners.get(&index) {
            return corner.point;
        }
        let point = self.entities.add(format!("CARTESIAN_POINT('',({}))", tuple(&self.points[index])));
        let vertex = self.entities.add(format!("VERTEX_POINT('',#{point})"));
        self.corners.insert(index, Corner { point, vertex });
        point
    }

    fn oriented_edge(&mut self, from: usize, to: usize) -> usize {
        let key = (from.min(to), from.max(to));
        let (edge, start) = match self.edges.get(&key) {
            Some(known) => *known,
            None => {
                let origin = self.corner(from);
                self.corner(to);
                let direction = unit(sub(self.points[to], self.points[from])).unwrap_or([1.0, 0.0, 0.0]);
                let direction = self.entities.direction(direction);
                let vector = self.entities.add(format!("VECTOR('',#{direction},1.)"));
                let line = self.entities.add(format!("LINE('',#{origin},#{vector})"));
                let (start_vertex, end_vertex) = (self.corners[&from].vertex, self.corners[&to].vertex);
                let edge = self.entities.add(format!("EDGE_CURVE('',#{start_vertex},#{end_vertex},#{line},.T.)"));
                self.edges.insert(key, (edge, from));
                (edge, from)
            }
        };
        self.entities.add(format!("ORIENTED_EDGE('',*,*,#{edge},{})", if start == from { ".T." } else { ".F." }))
    }

    fn face(&mut self, triangle: [usize; 3]) -> usize {
        let [a, b, c] = triangle;
        let origin = self.corner(a);
        let normal = unit(cross(sub(self.points[b], self.points[a]), sub(self.points[c], self.points[a]))).unwrap_or([0.0, 0.0, 1.0]);
        let reference = unit(sub(self.points[b], self.points[a])).unwrap_or([1.0, 0.0, 0.0]);
        let axis = self.entities.placement(origin, normal, reference);
        let plane = self.entities.add(format!("PLANE('',#{axis})"));
        let edges = [self.oriented_edge(a, b), self.oriented_edge(b, c), self.oriented_edge(c, a)];
        let edge_loop = self.entities.add(format!("EDGE_LOOP('',({}))", list(&edges)));
        let bound = self.entities.add(format!("FACE_BOUND('',#{edge_loop},.T.)"));
        self.entities.add(format!("ADVANCED_FACE('',(#{bound}),#{plane},.T.)"))
    }
}

fn place(point: Point, placement: Placement) -> Point {
    [0, 1, 2].map(|axis| point[axis] * placement.scale + placement.offset[axis])
}

fn solid_triangles(mesh: &Mesh, placement: Placement) -> (Vec<Point>, Vec<[usize; 3]>) {
    let mut indices: HashMap<[u64; 3], usize> = HashMap::new();
    let mut points: Vec<Point> = Vec::new();
    let mut vertex_of = |point: Point| {
        *indices.entry(point.map(f64::to_bits)).or_insert_with(|| {
            points.push(point);
            points.len() - 1
        })
    };
    let mapped: Vec<usize> = mesh.coords.iter().map(|point| vertex_of(place(*point, placement))).collect();
    let mut seen: HashSet<[usize; 3]> = HashSet::new();
    let mut triangles = Vec::new();
    for corners in mesh.index.chunks_exact(3) {
        let mut triangle = [mapped[corners[0] as usize], mapped[corners[1] as usize], mapped[corners[2] as usize]];
        if placement.scale < 0.0 {
            triangle.swap(1, 2);
        }
        let [a, b, c] = triangle;
        let (pa, pb, pc) = (points[a], points[b], points[c]);
        if unit(cross(sub(pb, pa), sub(pc, pa))).is_none() {
            continue;
        }
        let mut key = triangle;
        key.sort_unstable();
        if seen.insert(key) {
            triangles.push(triangle);
        }
    }
    (points, triangles)
}

fn colour_style(entities: &mut Entities, solid: usize, colour: [f32; 3]) -> usize {
    let rgb = entities.add(format!("COLOUR_RGB('',{})", tuple(&colour.map(f64::from))));
    let area_colour = entities.add(format!("FILL_AREA_STYLE_COLOUR('',#{rgb})"));
    let fill = entities.add(format!("FILL_AREA_STYLE('',(#{area_colour}))"));
    let area = entities.add(format!("SURFACE_STYLE_FILL_AREA(#{fill})"));
    let side = entities.add(format!("SURFACE_SIDE_STYLE('',(#{area}))"));
    let usage = entities.add(format!("SURFACE_STYLE_USAGE(.BOTH.,#{side})"));
    let assignment = entities.add(format!("PRESENTATION_STYLE_ASSIGNMENT((#{usage}))"));
    entities.add(format!("STYLED_ITEM('color',(#{assignment}),#{solid})"))
}

fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\'', "''")
}

pub(super) fn step_text(meshes: &Meshes, placement: Placement, file_name: &str) -> Result<String, SaveError> {
    let finite = placement.scale.is_finite() && placement.offset.iter().all(|value| value.is_finite());
    if !finite {
        return Err(SaveError::NonFinite);
    }
    let stem = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);
    let (stem, file_name) = (quoted(stem), quoted(file_name));
    let mut entities = Entities { bodies: Vec::new() };
    entities.add("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#2)");
    entities.add("APPLICATION_CONTEXT('core data for automotive mechanical design processes')");
    entities.add("SHAPE_DEFINITION_REPRESENTATION(#4,#10)");
    entities.add("PRODUCT_DEFINITION_SHAPE('','',#5)");
    entities.add("PRODUCT_DEFINITION('design','',#6,#9)");
    entities.add("PRODUCT_DEFINITION_FORMATION('','',#7)");
    entities.add(format!("PRODUCT('{stem}','{stem}','',(#8))"));
    entities.add("PRODUCT_CONTEXT('',#2,'mechanical')");
    entities.add("PRODUCT_DEFINITION_CONTEXT('part definition',#2,'design')");
    let representation = entities.reserve();
    let origin = entities.add("CARTESIAN_POINT('',(0.,0.,0.))");
    let frame = entities.placement(origin, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let mut items = vec![frame];
    let mut styles = Vec::new();
    for mesh in meshes.by_colour.values() {
        let (points, triangles) = solid_triangles(mesh, placement);
        if triangles.is_empty() {
            continue;
        }
        let mut solid = Solid { entities: &mut entities, points: &points, corners: HashMap::new(), edges: HashMap::new() };
        let faces: Vec<usize> = triangles.iter().map(|triangle| solid.face(*triangle)).collect();
        let shell = entities.add(format!("CLOSED_SHELL('',({}))", list(&faces)));
        let brep = entities.add(format!("MANIFOLD_SOLID_BREP('',#{shell})"));
        items.push(brep);
        if let Some(colour) = mesh.colour {
            styles.push(colour_style(&mut entities, brep, colour));
        }
    }
    if items.len() == 1 {
        return Err(SaveError::NoSolid);
    }
    let context = entities.reserve();
    let length = entities.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )");
    let angle = entities.add("( NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.) )");
    let solid_angle = entities.add("( NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT() )");
    let uncertainty = entities.add(format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#{length},'distance_accuracy_value','confusion accuracy')"));
    entities.bodies[context - 1] = format!(
        "( GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{uncertainty})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{length},#{angle},#{solid_angle})) REPRESENTATION_CONTEXT('Context #1','3D Context with UNIT and UNCERTAINTY') )"
    )
    .into();
    entities.bodies[representation - 1] = format!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({}),#{context})", list(&items)).into();
    entities.add("PRODUCT_RELATED_PRODUCT_CATEGORY('part',$,(#7))");
    if !styles.is_empty() {
        entities.add(format!("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',({}),#{context})", list(&styles)));
    }
    let mut text = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('model of {stem}'),'2;1');\nFILE_NAME('{file_name}','2000-01-01T00:00:00',('Kelvin'),('Kelvin'),'Kelvin','Kelvin','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\n\nDATA;\n"
    );
    for (index, body) in entities.bodies.iter().enumerate() {
        text.push_str(&format!("#{} = {body};\n", index + 1));
    }
    text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    Ok(text)
}
