// Port of KiCad 10.0.8 plugins/3d/oce/loadmodel.cpp (processLabel: the location of each label of an assembly), read from
// the entities of the file because truck-stepio ignores assemblies: each REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION
// places a child representation in its parent by an ITEM_DEFINED_TRANSFORMATION between two AXIS2_PLACEMENT_3D. A writer
// may name the assembly first: the NEXT_ASSEMBLY_USAGE_OCCURRENCE tells which one it is, as STEPControl_ActorRead does.

use std::collections::{HashMap, HashSet};

use truck_stepio::r#in::ruststep::ast::{EntityInstance, Parameter, Record};

use super::records::{arguments, entities, entity, number, simple_records};

pub type Matrix = [[f64; 4]; 3];

pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

const DEPTH: usize = 32;

pub struct Placements {
    by_shell: HashMap<u64, Vec<Matrix>>,
}

fn vector(records: &HashMap<u64, &Record>, parameter: Option<&Parameter>) -> Option<[f64; 3]> {
    let direction = records.get(&entity(parameter?)?)?;
    let Some(Parameter::List(components)) = arguments(direction).get(1) else { return None };
    let [x, y, z] = components.as_slice() else { return None };
    Some([number(x)?, number(y)?, number(z)?])
}

fn normalised(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (length > 1e-12).then(|| v.map(|c| c / length))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn axis_placement(records: &HashMap<u64, &Record>, id: u64) -> Option<Matrix> {
    let record = records.get(&id).filter(|record| record.name == "AXIS2_PLACEMENT_3D")?;
    let arguments = arguments(record);
    let origin = vector(records, arguments.get(1))?;
    let z = normalised(vector(records, arguments.get(2)).unwrap_or([0.0, 0.0, 1.0]))?;
    let hint = vector(records, arguments.get(3)).unwrap_or(if z[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] });
    let along = dot(hint, z);
    let x = normalised([hint[0] - along * z[0], hint[1] - along * z[1], hint[2] - along * z[2]])?;
    let y = cross(z, x);
    Some([[x[0], y[0], z[0], origin[0]], [x[1], y[1], z[1], origin[1]], [x[2], y[2], z[2], origin[2]]])
}

fn assembly_first(instances: &[EntityInstance], records: &HashMap<u64, &Record>) -> HashSet<u64> {
    let argument = |id: u64, name: &str, index: usize| records.get(&id).filter(|record| record.name == name).and_then(|record| arguments(record).get(index)).and_then(entity);
    let defined = |shape: u64| argument(shape, "PRODUCT_DEFINITION_SHAPE", 2);
    let definitions: HashMap<u64, u64> = records
        .keys()
        .filter_map(|&id| {
            let representation = argument(id, "SHAPE_DEFINITION_REPRESENTATION", 1)?;
            Some((representation, defined(argument(id, "SHAPE_DEFINITION_REPRESENTATION", 0)?)?))
        })
        .collect();
    let relating: HashMap<u64, u64> = records
        .keys()
        .filter_map(|&id| {
            let relation = argument(id, "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION", 0)?;
            let occurrence = defined(argument(id, "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION", 1)?)?;
            Some((relation, argument(occurrence, "NEXT_ASSEMBLY_USAGE_OCCURRENCE", 3)?))
        })
        .collect();
    instances
        .iter()
        .filter_map(|instance| {
            let EntityInstance::Complex { id, subsuper } = instance else { return None };
            let first = subsuper.0.iter().find(|record| record.name == "REPRESENTATION_RELATIONSHIP").and_then(|record| arguments(record).get(2)).and_then(entity)?;
            (definitions.get(&first) == Some(relating.get(id)?)).then_some(*id)
        })
        .collect()
}

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 3];
    for row in 0..3 {
        for column in 0..4 {
            out[row][column] = (0..3).map(|k| a[row][k] * b[k][column]).sum::<f64>() + if column == 3 { a[row][3] } else { 0.0 };
        }
    }
    out
}

fn inverse(m: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = m[column][row];
        }
        out[row][3] = -(0..3).map(|k| m[k][row] * m[k][3]).sum::<f64>();
    }
    out
}

pub fn apply(m: &Matrix, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|row| m[row][0] * p[0] + m[row][1] * p[1] + m[row][2] * p[2] + m[row][3])
}

impl Placements {
    pub fn read(instances: &[EntityInstance]) -> Placements {
        let records = simple_records(instances);
        let mut solids: HashMap<u64, Vec<u64>> = HashMap::new();
        for (id, record) in &records {
            if !record.name.ends_with("SHAPE_REPRESENTATION") {
                continue;
            }
            let Some(items) = arguments(record).get(1) else { continue };
            let shells = entities(items)
                .into_iter()
                .filter_map(|item| records.get(&item))
                .flat_map(|item| match item.name.as_str() {
                    "MANIFOLD_SOLID_BREP" => arguments(item).get(1).and_then(entity).into_iter().collect(),
                    "SHELL_BASED_SURFACE_MODEL" => arguments(item).get(1).map(entities).unwrap_or_default(),
                    _ => Vec::new(),
                })
                .collect();
            solids.insert(*id, shells);
        }
        let mut children: HashMap<u64, Vec<(u64, Matrix)>> = HashMap::new();
        let mut is_child = HashSet::new();
        let reversed = assembly_first(instances, &records);
        for instance in instances {
            let EntityInstance::Complex { id, subsuper } = instance else { continue };
            let find = |name: &str| subsuper.0.iter().find(|record| record.name == name).map(arguments);
            let (Some([_, _, child, parent]), Some([transformation])) = (find("REPRESENTATION_RELATIONSHIP"), find("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")) else { continue };
            let (Some(child), Some(parent), Some(transformation)) = (entity(child), entity(parent), entity(transformation)) else { continue };
            let Some(transformation) = records.get(&transformation).filter(|record| record.name == "ITEM_DEFINED_TRANSFORMATION") else { continue };
            let [_, _, from, to] = arguments(transformation) else { continue };
            let (Some(from), Some(to)) = (entity(from).and_then(|id| axis_placement(&records, id)), entity(to).and_then(|id| axis_placement(&records, id))) else { continue };
            let (child, parent, from, to) = if reversed.contains(id) { (parent, child, to, from) } else { (child, parent, from, to) };
            children.entry(parent).or_default().push((child, multiply(&to, &inverse(&from))));
            is_child.insert(child);
        }
        for (_, record) in &records {
            if record.name != "SHAPE_REPRESENTATION_RELATIONSHIP" {
                continue;
            }
            let [_, _, first, second] = arguments(record) else { continue };
            let (Some(first), Some(second)) = (entity(first), entity(second)) else { continue };
            let (parent, child) = if solids.contains_key(&second) || !solids.contains_key(&first) { (first, second) } else { (second, first) };
            children.entry(parent).or_default().push((child, IDENTITY));
            is_child.insert(child);
        }
        let mut by_shell = HashMap::new();
        let mut roots: Vec<u64> = children.keys().filter(|parent| !is_child.contains(parent)).copied().collect();
        roots.sort();
        for root in roots {
            walk(root, &IDENTITY, &solids, &children, &mut by_shell, 0);
        }
        Placements { by_shell }
    }

    pub fn of_shell(&self, shell: u64) -> Vec<Matrix> {
        self.by_shell.get(&shell).cloned().unwrap_or_else(|| vec![IDENTITY])
    }
}

fn walk(rep: u64, matrix: &Matrix, solids: &HashMap<u64, Vec<u64>>, children: &HashMap<u64, Vec<(u64, Matrix)>>, out: &mut HashMap<u64, Vec<Matrix>>, depth: usize) {
    if depth > DEPTH {
        return;
    }
    for shell in solids.get(&rep).into_iter().flatten() {
        let placed = out.entry(*shell).or_default();
        if !placed.contains(matrix) {
            placed.push(*matrix);
        }
    }
    let mut ordered: Vec<&(u64, Matrix)> = children.get(&rep).into_iter().flatten().collect();
    ordered.sort_by_key(|(child, _)| *child);
    for (child, placement) in ordered {
        walk(*child, &multiply(matrix, placement), solids, children, out, depth + 1);
    }
}
