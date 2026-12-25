type Point = [f64; 3];
type Matrix = [[f64; 4]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Vertex,
    Edge,
    Wire,
    Face,
    Shell,
    Solid,
    Compound,
}

struct Record {
    kind: Kind,
    point: Point,
    line_edge: bool,
    children: Vec<(usize, bool, usize)>,
}

pub struct BrepSolid {
    pub min: Point,
    pub max: Point,
    pub area: Option<f64>,
    pub volume: Option<f64>,
    pub closed: bool,
    pub flat: bool,
}

pub struct Brep {
    pub solids: Vec<BrepSolid>,
}

fn numbers(line: &str) -> Vec<f64> {
    line.split_whitespace().filter_map(|word| word.parse().ok()).collect()
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut result = [[0.0; 4]; 3];
    for row in 0..3 {
        for column in 0..4 {
            result[row][column] = (0..3).map(|k| a[row][k] * b[k][column]).sum::<f64>() + if column == 3 { a[row][3] } else { 0.0 };
        }
    }
    result
}

fn apply(matrix: &Matrix, point: Point) -> Point {
    [0, 1, 2].map(|row| matrix[row][0] * point[0] + matrix[row][1] * point[1] + matrix[row][2] * point[2] + matrix[row][3])
}

fn locations(lines: &[&str], start: usize) -> Result<(Vec<Matrix>, usize), String> {
    let count: usize = lines[start].split_whitespace().nth(1).and_then(|word| word.parse().ok()).ok_or("Locations has no count")?;
    let mut table: Vec<Matrix> = Vec::new();
    let mut at = start + 1;
    for _ in 0..count {
        let first = numbers(lines[at]);
        if first.first() == Some(&1.0) {
            let mut matrix = IDENTITY;
            for row in 0..3 {
                let values = numbers(lines[at + 1 + row]);
                matrix[row].copy_from_slice(&values[..4]);
            }
            table.push(matrix);
            at += 4;
        } else {
            let mut matrix = IDENTITY;
            for pair in first[1..].chunks_exact(2) {
                let base = table.get(pair[0] as usize - 1).ok_or("a composite location refers to a later location")?;
                for _ in 0..pair[1].abs() as usize {
                    matrix = multiply(&matrix, base);
                }
            }
            table.push(matrix);
            at += 1;
        }
    }
    Ok((table, at))
}

fn parse(text: &str) -> Result<(Vec<Record>, Vec<Matrix>, bool), String> {
    let lines: Vec<&str> = text.lines().collect();
    let locations_at = lines.iter().position(|line| line.starts_with("Locations ")).ok_or("no Locations section")?;
    let (table, _) = locations(&lines, locations_at)?;
    let curves_at = lines.iter().position(|line| line.starts_with("Curves ")).ok_or("no Curves section")?;
    let curve_count: usize = lines[curves_at].split_whitespace().nth(1).and_then(|word| word.parse().ok()).ok_or("Curves has no count")?;
    let all_lines = lines[curves_at + 1..curves_at + 1 + curve_count].iter().all(|line| line.split_whitespace().next() == Some("1"));
    let shapes_at = lines.iter().position(|line| line.starts_with("TShapes ")).ok_or("no TShapes section")?;
    let total: usize = lines[shapes_at].split_whitespace().nth(1).and_then(|word| word.parse().ok()).ok_or("TShapes has no count")?;
    let mut records: Vec<Record> = Vec::with_capacity(total);
    let mut at = shapes_at + 1;
    while records.len() < total {
        let kind = match lines.get(at).map(|line| line.trim_end()) {
            Some("Ve") => Kind::Vertex,
            Some("Ed") => Kind::Edge,
            Some("Wi") => Kind::Wire,
            Some("Fa") => Kind::Face,
            Some("Sh") => Kind::Shell,
            Some("So") => Kind::Solid,
            Some("Co") => Kind::Compound,
            other => return Err(format!("unexpected line {other:?} in TShapes at {at}")),
        };
        let start = at + 1;
        let mut flags_at = start;
        while !(lines[flags_at].len() == 7 && lines[flags_at].bytes().all(|byte| byte == b'0' || byte == b'1')) {
            flags_at += 1;
        }
        let mut record = Record { kind, point: [0.0; 3], line_edge: false, children: Vec::new() };
        if kind == Kind::Vertex {
            let values = numbers(lines[start + 1]);
            record.point = [values[0], values[1], values[2]];
        }
        if kind == Kind::Edge {
            record.line_edge = lines[start + 1..flags_at].first().is_some_and(|line| line.split_whitespace().next() == Some("1"));
        }
        at = flags_at + 1;
        let mut tokens: Vec<&str> = Vec::new();
        loop {
            let line = lines[at];
            at += 1;
            tokens.extend(line.split_whitespace());
            if line.trim_end().ends_with('*') {
                break;
            }
        }
        let mut words = tokens.into_iter();
        while let Some(word) = words.next() {
            if word == "*" {
                break;
            }
            let forward = !word.starts_with('-');
            let reference: usize = word.trim_start_matches(['+', '-']).parse().map_err(|_| format!("bad child {word}"))?;
            let location: usize = words.next().and_then(|word| word.parse().ok()).ok_or("a child has no location")?;
            record.children.push((total - reference, forward, location));
        }
        records.push(record);
    }
    Ok((records, table, all_lines))
}

struct Walk<'a> {
    records: &'a [Record],
    table: &'a [Matrix],
    min: Point,
    max: Point,
    area: f64,
    volume: f64,
    planar: bool,
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Walk<'_> {
    fn child_matrix(&self, parent: &Matrix, location: usize) -> Matrix {
        if location == 0 { *parent } else { multiply(parent, &self.table[location - 1]) }
    }

    fn vertex(&self, id: usize, matrix: &Matrix) -> Point {
        apply(matrix, self.records[id].point)
    }

    fn edge_ends(&self, id: usize, matrix: &Matrix) -> (Point, Point) {
        let ends = &self.records[id].children;
        (self.vertex(ends[0].0, &self.child_matrix(matrix, ends[0].2)), self.vertex(ends[1].0, &self.child_matrix(matrix, ends[1].2)))
    }

    fn grow(&mut self, point: Point) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(point[axis]);
            self.max[axis] = self.max[axis].max(point[axis]);
        }
    }

    fn face(&mut self, id: usize, matrix: &Matrix, flip: bool) {
        let mut total = [0.0; 3];
        let mut first_point = None;
        for &(wire, _, wire_location) in &self.records[id].children {
            let wire_matrix = self.child_matrix(matrix, wire_location);
            let mut points: Vec<Point> = Vec::new();
            for &(edge, forward, edge_location) in &self.records[wire].children {
                let edge_matrix = self.child_matrix(&wire_matrix, edge_location);
                let (a, b) = self.edge_ends(edge, &edge_matrix);
                self.grow(a);
                self.grow(b);
                if !self.records[edge].line_edge {
                    self.planar = false;
                }
                points.push(if forward { a } else { b });
            }
            first_point = first_point.or(points.first().copied());
            for index in 0..points.len() {
                let c = cross(points[index], points[(index + 1) % points.len()]);
                for axis in 0..3 {
                    total[axis] += c[axis] / 2.0;
                }
            }
        }
        if flip {
            total = total.map(|value| -value);
        }
        let area = (total[0] * total[0] + total[1] * total[1] + total[2] * total[2]).sqrt();
        self.area += area;
        if let Some(point) = first_point {
            self.volume += (total[0] * point[0] + total[1] * point[1] + total[2] * point[2]) / 3.0;
        }
    }

    fn shell(&mut self, id: usize, matrix: &Matrix) {
        for &(face, forward, location) in &self.records[id].children {
            let face_matrix = self.child_matrix(matrix, location);
            self.face(face, &face_matrix, !forward);
        }
    }
}

fn solids_of(records: &[Record], table: &[Matrix], id: usize, matrix: &Matrix, all_lines: bool, out: &mut Vec<BrepSolid>) {
    let record = &records[id];
    match record.kind {
        Kind::Compound => {
            for &(child, _, location) in &record.children {
                let child_matrix = if location == 0 { *matrix } else { multiply(matrix, &table[location - 1]) };
                solids_of(records, table, child, &child_matrix, all_lines, out);
            }
        }
        Kind::Face => {
            let mut walk = Walk { records, table, min: [f64::MAX; 3], max: [f64::MIN; 3], area: 0.0, volume: 0.0, planar: all_lines };
            walk.face(id, matrix, false);
            out.push(BrepSolid { min: walk.min, max: walk.max, area: walk.planar.then_some(walk.area), volume: None, closed: false, flat: true });
        }
        Kind::Solid | Kind::Shell => {
            let mut walk = Walk { records, table, min: [f64::MAX; 3], max: [f64::MIN; 3], area: 0.0, volume: 0.0, planar: all_lines };
            let closed = record.kind == Kind::Solid;
            let shells: Vec<(usize, Matrix)> = if closed {
                record.children.iter().map(|&(shell, _, location)| (shell, walk.child_matrix(matrix, location))).collect()
            } else {
                vec![(id, *matrix)]
            };
            for (shell, shell_matrix) in shells {
                walk.shell(shell, &shell_matrix);
            }
            let (area, volume) = (walk.area, walk.volume.abs());
            out.push(BrepSolid { min: walk.min, max: walk.max, area: walk.planar.then_some(area), volume: (walk.planar && closed).then_some(volume), closed, flat: false });
        }
        _ => {}
    }
}

pub fn read_brep(text: &str) -> Result<Brep, String> {
    let (records, table, all_lines) = parse(text)?;
    let root = records.len().checked_sub(1).ok_or("the BREP has no shapes")?;
    let mut solids = Vec::new();
    solids_of(&records, &table, root, &IDENTITY, all_lines, &mut solids);
    Ok(Brep { solids })
}

pub fn brep_in_xao(text: &str) -> Result<&str, String> {
    let start = text.find("<![CDATA[").ok_or("the XAO has no CDATA section")? + 9;
    let end = text[start..].find("]]>").ok_or("the XAO CDATA section does not end")? + start;
    Ok(&text[start..end])
}

pub fn xao_groups(text: &str) -> Vec<(String, usize)> {
    let mut groups = Vec::new();
    for part in text.split("<group ").skip(1) {
        let name = part.split("name=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or("").to_string();
        let count = part.split("count=\"").nth(1).and_then(|rest| rest.split('"').next()).and_then(|word| word.parse().ok()).unwrap_or(0);
        groups.push((name, count));
    }
    groups
}
