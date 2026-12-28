use std::collections::{BTreeMap, BTreeSet};

const THICKEST_PLATE_MM: f64 = 0.0015;
const SAME_PLANE_MM: f64 = 0.002;
const WIDEST_GAP_MM: f64 = 0.4;
const FEWEST_PLATES: usize = 8;

struct Statement<'a> {
    id: u64,
    body: &'a str,
}

struct Model<'a> {
    head: &'a str,
    tail: &'a str,
    statements: Vec<Statement<'a>>,
    index: BTreeMap<u64, usize>,
}

fn split(text: &str) -> Option<Model<'_>> {
    let start = text.find("\nDATA;")? + "\nDATA;".len();
    let end = text.rfind("ENDSEC;").filter(|end| *end >= start)?;
    let data = &text[start..end];
    let mut statements = Vec::new();
    let mut quoted = false;
    let mut from = 0;
    for (at, byte) in data.bytes().enumerate() {
        match byte {
            b'\'' => quoted = !quoted,
            b';' if !quoted => {
                let statement = data[from..at].trim();
                from = at + 1;
                let (id, body) = statement.strip_prefix('#')?.split_once('=')?;
                statements.push(Statement { id: id.trim().parse().ok()?, body: body.trim() });
            }
            _ => {}
        }
    }
    if !data[from..].trim().is_empty() {
        return None;
    }
    let index = statements.iter().enumerate().map(|(at, statement)| (statement.id, at)).collect();
    Some(Model { head: &text[..start], tail: &text[end..], statements, index })
}

fn references(body: &str) -> Vec<(usize, usize, u64)> {
    let bytes = body.as_bytes();
    let mut found = Vec::new();
    let mut quoted = false;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\'' => quoted = !quoted,
            b'#' if !quoted => {
                let end = at + 1 + bytes[at + 1..].iter().take_while(|byte| byte.is_ascii_digit()).count();
                if let Ok(id) = body[at + 1..end].parse() {
                    found.push((at, end, id));
                }
                at = end;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    found
}

impl Model<'_> {
    fn body(&self, id: u64) -> &str {
        self.index.get(&id).map_or("", |&at| self.statements[at].body)
    }

    fn reach(&self, from: impl IntoIterator<Item = u64>, skip: &BTreeSet<u64>) -> BTreeSet<u64> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<u64> = from.into_iter().collect();
        while let Some(id) = stack.pop() {
            if !skip.contains(&id) && seen.insert(id) {
                stack.extend(references(self.body(id)).into_iter().map(|(_, _, id)| id));
            }
        }
        seen
    }

    fn point(&self, id: u64) -> Option<[f64; 3]> {
        let body = self.body(id).strip_prefix("CARTESIAN_POINT")?;
        let inner = &body[body.rfind("',")? + 2..];
        let mut values = inner.split(['(', ')', ',']).map(str::trim).filter(|value| !value.is_empty()).map(str::parse::<f64>);
        Some([values.next()?.ok()?, values.next()?.ok()?, values.next()?.ok()?])
    }

    fn vertex_box(&self, solid: u64) -> Option<([f64; 3], [f64; 3])> {
        let mut found: Option<([f64; 3], [f64; 3])> = None;
        for id in self.reach([solid], &BTreeSet::new()) {
            if !self.body(id).starts_with("VERTEX_POINT") {
                continue;
            }
            let point = references(self.body(id)).first().and_then(|&(_, _, id)| self.point(id))?;
            let bounds = found.get_or_insert((point, point));
            for axis in 0..3 {
                bounds.0[axis] = bounds.0[axis].min(point[axis]);
                bounds.1[axis] = bounds.1[axis].max(point[axis]);
            }
        }
        found
    }
}

#[derive(Debug, Clone, Copy)]
struct Plate {
    solid: u64,
    flat: usize,
    low: [f64; 3],
    high: [f64; 3],
}

impl Plate {
    fn near(&self, other: &Plate) -> bool {
        self.flat == other.flat
            && (self.low[self.flat] - other.low[self.flat]).abs() <= SAME_PLANE_MM
            && (0..3).filter(|axis| *axis != self.flat).all(|axis| (self.low[axis] - other.high[axis]).max(other.low[axis] - self.high[axis]) <= WIDEST_GAP_MM)
    }
}

fn mark_solids(model: &Model) -> (BTreeSet<u64>, usize) {
    let solids: Vec<u64> = model.statements.iter().filter(|statement| statement.body.starts_with("MANIFOLD_SOLID_BREP")).map(|statement| statement.id).collect();
    let mut plates: Vec<Plate> = solids
        .iter()
        .filter_map(|&solid| {
            let (low, high) = model.vertex_box(solid)?;
            let flat = (0..3).find(|&axis| high[axis] - low[axis] <= THICKEST_PLATE_MM)?;
            Some(Plate { solid, flat, low, high })
        })
        .collect();
    let mut marked = BTreeSet::new();
    while let Some(first) = plates.pop() {
        let mut cluster = vec![first];
        let mut next = 0;
        while next < cluster.len() {
            let current = cluster[next];
            let (near, far): (Vec<Plate>, Vec<Plate>) = plates.into_iter().partition(|plate| current.near(plate));
            cluster.extend(near);
            plates = far;
            next += 1;
        }
        if cluster.len() >= FEWEST_PLATES {
            marked.extend(cluster.iter().map(|plate| plate.solid));
        }
    }
    (marked, solids.len())
}

enum Pruned {
    Rewritten(String),
    Emptied,
}

fn depth_at(body: &str, at: usize) -> i32 {
    let mut quoted = false;
    let mut depth = 0;
    for byte in body.bytes().take(at) {
        match byte {
            b'\'' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth -= 1,
            _ => {}
        }
    }
    depth
}

fn without_references(body: &str, dead: &BTreeSet<u64>) -> Option<Pruned> {
    let mut text = body.to_string();
    for (start, end, _) in references(body).into_iter().rev().filter(|(_, _, id)| dead.contains(id)) {
        if depth_at(&text, start) < 2 {
            return None;
        }
        let before = text[..start].trim_end();
        let after = text[end..].trim_start();
        let (cut_from, cut_to) = if after.starts_with(',') && before.ends_with(['(', ',']) {
            (start, text.len() - after.len() + 1)
        } else if before.ends_with(',') && after.starts_with(')') {
            (before.len() - 1, end)
        } else if before.ends_with('(') && after.starts_with(')') {
            return Some(Pruned::Emptied);
        } else {
            return None;
        };
        text.replace_range(cut_from..cut_to, "");
    }
    Some(Pruned::Rewritten(text))
}

fn removed(model: &Model, marked: &BTreeSet<u64>) -> Option<(BTreeSet<u64>, BTreeMap<u64, String>)> {
    let others: Vec<u64> = model
        .statements
        .iter()
        .filter(|statement| statement.body.starts_with("MANIFOLD_SOLID_BREP") && !marked.contains(&statement.id))
        .map(|statement| statement.id)
        .collect();
    let shared = model.reach(others, &BTreeSet::new());
    let mut dead: BTreeSet<u64> = model.reach(marked.iter().copied(), &shared);
    let owned = dead.clone();
    let mut rewritten = BTreeMap::new();
    loop {
        let mut changed = false;
        for statement in &model.statements {
            if dead.contains(&statement.id) {
                continue;
            }
            let body = rewritten.get(&statement.id).map_or(statement.body, String::as_str);
            let found = references(body);
            if !found.iter().any(|(_, _, id)| dead.contains(id)) {
                continue;
            }
            let styling = body.starts_with("STYLED_ITEM") || body.starts_with("OVER_RIDING_STYLED_ITEM");
            match if styling { Some(Pruned::Emptied) } else { without_references(body, &dead) } {
                Some(Pruned::Rewritten(text)) => {
                    rewritten.insert(statement.id, text);
                }
                Some(Pruned::Emptied) => {
                    dead.insert(statement.id);
                }
                None => return None,
            }
            changed = true;
        }
        if !changed {
            break;
        }
    }
    let orphans = model.reach(dead.difference(&owned).copied(), &BTreeSet::new());
    let roots: Vec<u64> = model.statements.iter().map(|statement| statement.id).filter(|id| !dead.contains(id) && !orphans.contains(id)).collect();
    let mut kept = BTreeSet::new();
    let mut stack = roots;
    while let Some(id) = stack.pop() {
        if !dead.contains(&id) && kept.insert(id) {
            let body = rewritten.get(&id).map_or_else(|| model.body(id), String::as_str);
            stack.extend(references(body).into_iter().map(|(_, _, id)| id));
        }
    }
    dead.extend(orphans.into_iter().filter(|id| !kept.contains(id)));
    Some((dead, rewritten))
}

pub fn without_source_mark(bytes: Vec<u8>, notes: &mut Vec<String>) -> Vec<u8> {
    let text: String = bytes.iter().map(|&byte| char::from(byte)).collect();
    let Some(model) = split(&text) else { return bytes };
    let (marked, solids) = mark_solids(&model);
    if marked.is_empty() || marked.len() == solids {
        return bytes;
    }
    let Some((dead, rewritten)) = removed(&model, &marked) else {
        notes.push("the 3D model keeps the source's logo: its solids could not be taken out safely".to_string());
        return bytes;
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(model.head);
    out.push('\n');
    for statement in model.statements.iter().filter(|statement| !dead.contains(&statement.id)) {
        let body = rewritten.get(&statement.id).map_or(statement.body, String::as_str);
        out.push_str(&format!("#{} = {body} ;\n", statement.id));
    }
    out.push_str(model.tail);
    notes.push("the source's logo is left out of the 3D model".to_string());
    out.chars().map(|byte| byte as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(solids: usize, plates: usize) -> String {
        let mut data = String::new();
        let mut items = Vec::new();
        let mut styles = String::new();
        let mut next = 10;
        for index in 0..solids + plates {
            let thick = if index < solids { 1.0 } else { 0.001 };
            let x = index as f64 * 0.2;
            let [a, b, c, d, solid, styled, representation] = [0, 1, 2, 3, 4, 5, 6].map(|step| next + step);
            data.push_str(&format!("#{a} = CARTESIAN_POINT ( 'NONE', ( {x:.3}, 0.000, 1.000 ) ) ;\n#{b} = VERTEX_POINT ( 'NONE', #{a} ) ;\n"));
            data.push_str(&format!("#{c} = CARTESIAN_POINT ( 'NONE', ( {:.3}, 0.100, {:.3} ) ) ;\n#{d} = VERTEX_POINT ( 'NONE', #{c} ) ;\n", x + 0.1, 1.0 + thick));
            data.push_str(&format!("#{solid} = MANIFOLD_SOLID_BREP ( 'S;{index}', ( #{b}, #{d} ) ) ;\n"));
            styles.push_str(&format!("#{styled} = STYLED_ITEM ( 'NONE', ( #1 ), #{solid} ) ;\n#{representation} = MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION ( '', ( #{styled} ), #2 ) ;\n"));
            items.push(format!("#{solid}"));
            next += 10;
        }
        format!("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1 = COLOUR_RGB ( '', 1.0, 1.0, 1.0 ) ;\n#2 = REPRESENTATION_CONTEXT ( 'a', 'b' ) ;\n#3 = ADVANCED_BREP_SHAPE_REPRESENTATION ( 'part', ( {} ), #2 ) ;\n{data}{styles}ENDSEC;\nEND-ISO-10303-21;\n", items.join(", "))
    }

        #[test]
    fn step_marks_without_source_mark() {
        let cases: &[(&str, fn())] = &[
            ("a_row_of_thin_solids_leaves_the_file_with_nothing_dangling", || {
        let mut notes = Vec::new();
        let out = String::from_utf8(without_source_mark(step(2, 9).into_bytes(), &mut notes)).unwrap();
        assert_eq!(out.matches("= MANIFOLD_SOLID_BREP").count(), 2);
        assert_eq!(out.matches("= STYLED_ITEM").count(), 2);
        assert_eq!(out.matches("= MECHANICAL_DESIGN").count(), 2);
        let model = split(&out).unwrap();
        for statement in &model.statements {
            for (_, _, id) in references(statement.body) {
                assert!(model.index.contains_key(&id), "#{} points at the removed #{id}", statement.id);
            }
        }
        assert!(notes[0].contains("logo is left out"), "{notes:?}");
    }),
            ("names_in_another_encoding_keep_their_bytes", || {
        let mut bytes = step(2, 9).into_bytes();
        let at = bytes.windows(6).position(|window| window == b"'part'").unwrap();
        bytes.splice(at + 1..at + 5, [0xba, 0xda, 0xc9, 0xab]);
        let out = without_source_mark(bytes, &mut Vec::new());
        assert!(out.windows(6).any(|window| window == b"'\xba\xda\xc9\xab'"));
        assert!(!out.windows(4).any(|window| window == b"S;10"));
    }),
            ("a_few_thin_solids_stay", || {
        let text = step(2, 3).into_bytes();
        assert_eq!(without_source_mark(text.clone(), &mut Vec::new()), text);
    }),
            ("a_compact_lceda_model_becomes_vrml_with_scaled_points_materials_and_face_groups", || {
    let model = "v 2.54 0 0\n\
v 0 2.54 0\n\
v 0 0 2.54\n\
v 1.27 1.27 0\n\
newmtl red\n\
Kd 1 0 0\n\
Ks 0.5 0.5 0.5\n\
endmtl\n\
newmtl green\n\
Kd 0 1 0\n\
endmtl\n\
usemtl red\n\
f 1 2 3\n\
f 1 2 4\n\
usemtl green\n\
f -1 -2 -3\n";
    let vrml = crate::parts::lceda::compact_to_vrml(model, "the test model").expect("the compact model converts");
    assert!(vrml.starts_with("#VRML V2.0 utf8\n"));
    assert_eq!(vrml.matches("Shape {").count(), 2);
    assert!(vrml.contains("diffuseColor 1 0 0\n      specularColor 0.5 0.5 0.5\n"));
    assert!(vrml.contains("diffuseColor 0 1 0\n      specularColor 0 0 0\n"));
    assert!(vrml.contains("      point [\n        1 0 0,\n        0 1 0,\n        0 0 1,\n        0.5 0.5 0,\n      ]\n"));
    assert!(vrml.contains("      0, 1, 2, -1, 0, 1, 3, -1,\n"));
    assert!(vrml.contains("      point [\n        0.5 0.5 0,\n        0 0 1,\n        0 1 0,\n      ]\n"));
    assert!(vrml.contains("      0, 1, 2, -1,\n"));
    assert!(crate::parts::lceda::compact_to_vrml("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n", "the bad model").is_err());
    assert!(crate::parts::lceda::compact_to_vrml("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2\n", "the short model").is_err());
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

    
}
