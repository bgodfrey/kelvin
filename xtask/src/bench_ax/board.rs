use std::fs;
use std::path::Path;

use kelvin_engine::sexpr::{self, Atom, List, Node};

pub struct Part {
    pub reference: String,
    pub value: String,
    pub fpid: String,
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub back: bool,
    pub path: String,
    pub pads: Vec<Pad>,
    pub reference_text: Option<Text>,
    pub models: Vec<String>,
    pub holes: usize,
    pub excluded_from_pos: bool,
    pub excluded_from_bom: bool,
}

pub struct Pad {
    pub number: String,
    pub net: String,
    pub x: f64,
    pub y: f64,
}

pub struct Text {
    pub layer: String,
    pub size: (f64, f64),
    pub thickness: f64,
    pub hidden: bool,
}

pub struct Track {
    pub net: String,
    pub layer: String,
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub mid: Option<(f64, f64)>,
}

pub struct Via {
    pub net: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub drill: f64,
}

pub struct Pcb {
    pub parts: Vec<Part>,
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub edges: Vec<((f64, f64), (f64, f64))>,
}

pub fn text_of(list: &List, index: usize) -> String {
    list.atom(index).map(|atom: &Atom| atom.text().into_owned()).unwrap_or_default()
}

pub fn number(list: &List, index: usize) -> f64 {
    list.atom(index).and_then(Atom::f64).unwrap_or(0.0)
}

pub fn point(list: Option<&List>) -> (f64, f64) {
    list.map_or((0.0, 0.0), |at| (number(at, 0), number(at, 1)))
}

pub type NetNames = std::collections::BTreeMap<String, String>;

pub fn net_names(root: &List) -> NetNames {
    root.children().filter(|item| item.name() == "net" && item.args().len() == 2).map(|net| (text_of(net, 0), text_of(net, 1))).collect()
}

pub fn net_name(item: &List, names: &NetNames) -> String {
    let Some(net) = item.child("net") else { return String::new() };
    if let Some(quoted) = net.args().iter().filter_map(Node::as_atom).find(|atom| atom.quoted) {
        return quoted.text().into_owned();
    }
    let number = text_of(net, 0);
    names.get(&number).cloned().unwrap_or(number)
}

pub fn property<'a>(list: &'a List, name: &str) -> Option<&'a List<'a>> {
    list.children().find(|child| child.name() == "property" && text_of(child, 0) == name)
}

pub fn rotate(point: (f64, f64), degrees: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (point.0 * cos + point.1 * sin, point.1 * cos - point.0 * sin)
}

pub fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))
}

pub fn parse_pcb(path: &Path) -> Result<Pcb, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    let names = net_names(&root);
    let mut pcb = Pcb { parts: Vec::new(), tracks: Vec::new(), vias: Vec::new(), edges: Vec::new() };
    for item in root.children() {
        match item.name() {
            "footprint" => pcb.parts.push(part(item, &names)),
            "segment" | "arc" => pcb.tracks.push(Track {
                net: net_name(item, &names),
                layer: item.child("layer").map(|layer| text_of(layer, 0)).unwrap_or_default(),
                start: point(item.child("start")),
                end: point(item.child("end")),
                mid: item.child("mid").map(|mid| point(Some(mid))),
            }),
            "via" => {
                let (x, y) = point(item.child("at"));
                let size = item.child("size").map_or(0.0, |size| number(size, 0));
                let drill = item.child("drill").map_or(0.0, |drill| number(drill, 0));
                pcb.vias.push(Via { net: net_name(item, &names), x, y, size, drill });
            }
            "gr_line" | "gr_arc" | "gr_rect" | "gr_circle" if item.child("layer").is_some_and(|l| text_of(l, 0) == "Edge.Cuts") => {
                pcb.edges.extend(edge_segments(item));
            }
            _ => {}
        }
    }
    Ok(pcb)
}

pub fn outline_aspect(pcb: &Pcb) -> f64 {
    let xs = pcb.edges.iter().flat_map(|(a, b)| [a.0, b.0]);
    let ys = pcb.edges.iter().flat_map(|(a, b)| [a.1, b.1]);
    let span = |values: &mut dyn Iterator<Item = f64>| values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let ((x0, x1), (y0, y1)) = (span(&mut { xs }), span(&mut { ys }));
    (x1 - x0) / (y1 - y0)
}

fn edge_segments(item: &List) -> Vec<((f64, f64), (f64, f64))> {
    let start = point(item.child("start"));
    let end = point(item.child("end"));
    match item.name() {
        "gr_rect" => {
            let corners = [start, (end.0, start.1), end, (start.0, end.1)];
            (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).collect()
        }
        "gr_arc" => polyline(&arc_points(start, point(item.child("mid")), end)),
        "gr_circle" => {
            let radius = ((end.0 - start.0).powi(2) + (end.1 - start.1).powi(2)).sqrt();
            let points: Vec<_> = (0..=64).map(|i| {
                let angle = f64::from(i) / 64.0 * std::f64::consts::TAU;
                (start.0 + radius * angle.cos(), start.1 + radius * angle.sin())
            }).collect();
            polyline(&points)
        }
        _ => vec![(start, end)],
    }
}

fn polyline(points: &[(f64, f64)]) -> Vec<((f64, f64), (f64, f64))> {
    points.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

pub fn arc_points(start: (f64, f64), mid: (f64, f64), end: (f64, f64)) -> Vec<(f64, f64)> {
    let (ax, ay, bx, by, cx, cy) = (start.0, start.1, mid.0, mid.1, end.0, end.1);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-12 {
        return vec![start, end];
    }
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let radius = ((ax - ux).powi(2) + (ay - uy).powi(2)).sqrt();
    let angle = |p: (f64, f64)| (p.1 - uy).atan2(p.0 - ux);
    let (a0, am, a1) = (angle(start), angle(mid), angle(end));
    let tau = std::f64::consts::TAU;
    let ccw = |from: f64, to: f64| (to - from).rem_euclid(tau);
    let sweep = if ccw(a0, am) <= ccw(a0, a1) { ccw(a0, a1) } else { ccw(a0, a1) - tau };
    let steps = 32;
    (0..=steps).map(|i| {
        let a = a0 + sweep * f64::from(i) / f64::from(steps);
        (ux + radius * a.cos(), uy + radius * a.sin())
    }).collect()
}

pub fn track_length(track: &Track) -> f64 {
    let points = match track.mid {
        Some(mid) => arc_points(track.start, mid, track.end),
        None => vec![track.start, track.end],
    };
    points.windows(2).map(|pair| distance(pair[0], pair[1])).sum()
}

pub fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

pub fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0) };
    distance(p, (a.0 + t * dx, a.1 + t * dy))
}

fn part(item: &List, names: &NetNames) -> Part {
    let (x, y) = point(item.child("at"));
    let rot = item.child("at").map_or(0.0, |at| number(at, 2));
    let pads = item
        .children()
        .filter(|child| child.name() == "pad")
        .map(|pad| {
            let offset = rotate(point(pad.child("at")), rot);
            Pad { number: text_of(pad, 0), net: net_name(pad, names), x: x + offset.0, y: y + offset.1 }
        })
        .collect();
    let reference_text = property(item, "Reference").map(|field| {
        let font = field.child("effects").and_then(|effects| effects.child("font"));
        let size = font.and_then(|font| font.child("size")).map_or((0.0, 0.0), |size| (number(size, 0), number(size, 1)));
        let thickness = font.and_then(|font| font.child("thickness")).map_or(0.0, |t| number(t, 0));
        let hidden = field.child("hide").is_some_and(|hide| text_of(hide, 0) != "no");
        Text { layer: field.child("layer").map(|l| text_of(l, 0)).unwrap_or_default(), size, thickness, hidden }
    });
    Part {
        reference: property(item, "Reference").map(|p| text_of(p, 1)).unwrap_or_default(),
        value: property(item, "Value").map(|p| text_of(p, 1)).unwrap_or_default(),
        fpid: text_of(item, 0),
        x,
        y,
        rot,
        back: item.child("layer").is_some_and(|l| text_of(l, 0) == "B.Cu"),
        path: item.child("path").map(|p| text_of(p, 0)).unwrap_or_default(),
        pads,
        reference_text,
        models: item.children().filter(|child| child.name() == "model").map(|model| text_of(model, 0)).collect(),
        holes: item.children().filter(|child| child.name() == "pad" && child.child("drill").is_some_and(|drill| drill.args().iter().filter_map(Node::as_atom).any(|a| a.f64().is_some_and(|v| v > 0.0)))).count(),
        excluded_from_pos: attribute(item, "exclude_from_pos_files"),
        excluded_from_bom: attribute(item, "exclude_from_bom"),
    }
}

fn attribute(item: &List, word: &str) -> bool {
    item.child("attr").is_some_and(|attr| attr.args().iter().any(|a| a.as_atom().is_some_and(|a| a.raw == word)))
}

#[derive(Debug, PartialEq)]
pub struct PadShape {
    pub number: String,
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub drill: f64,
}

#[derive(Debug)]
pub struct Shape {
    pub pads: Vec<PadShape>,
    pub courtyard: Option<[f64; 4]>,
}

fn first_number(list: &List) -> f64 {
    list.args().iter().filter_map(Node::as_atom).find_map(Atom::f64).unwrap_or(0.0)
}

fn graphic_points(item: &List) -> Vec<(f64, f64)> {
    let mut points: Vec<(f64, f64)> = ["start", "end", "mid"].iter().filter_map(|name| item.child(name)).map(|at| point(Some(at))).collect();
    if let (Some(center), Some(end)) = (item.child("center"), item.child("end")) {
        let (c, e) = (point(Some(center)), point(Some(end)));
        let radius = distance(c, e);
        points = vec![(c.0 - radius, c.1 - radius), (c.0 + radius, c.1 + radius)];
    }
    if let Some(pts) = item.child("pts") {
        points.extend(pts.children().filter(|xy| xy.name() == "xy").map(|xy| (number(xy, 0), number(xy, 1))));
    }
    points
}

pub fn shape(footprint: &List) -> Shape {
    let mut pads: Vec<PadShape> = footprint
        .children()
        .filter(|child| child.name() == "pad")
        .map(|pad| PadShape {
            number: text_of(pad, 0),
            at: point(pad.child("at")),
            size: pad.child("size").map_or((0.0, 0.0), |size| (number(size, 0), number(size, 1))),
            drill: pad.child("drill").map_or(0.0, first_number),
        })
        .collect();
    pads.sort_by(|a, b| a.number.cmp(&b.number).then(a.at.0.total_cmp(&b.at.0)).then(a.at.1.total_cmp(&b.at.1)));
    let mut courtyard: Option<[f64; 4]> = None;
    let on_courtyard = |item: &List| item.name().starts_with("fp_") && item.child("layer").is_some_and(|layer| text_of(layer, 0).ends_with("CrtYd"));
    for (x, y) in footprint.children().filter(|item| on_courtyard(item)).flat_map(|item| graphic_points(item)) {
        let b = courtyard.get_or_insert([x, y, x, y]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    Shape { pads, courtyard }
}

pub fn footprint_shape(path: &Path, reference: &str) -> Result<Option<Shape>, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(root.children().find(|item| item.name() == "footprint" && property(item, "Reference").is_some_and(|p| text_of(p, 1) == reference)).map(shape))
}

pub fn library_shape(path: &Path) -> Result<Shape, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(shape(&root))
}

pub fn same_shape(a: &Shape, b: &Shape) -> Result<(), String> {
    let near = |x: f64, y: f64| (x - y).abs() < 1e-3;
    if a.pads.len() != b.pads.len() {
        return Err(format!("{} pads, the library footprint has {}", a.pads.len(), b.pads.len()));
    }
    for (pa, pb) in a.pads.iter().zip(&b.pads) {
        let same = pa.number == pb.number && near(pa.at.0, pb.at.0) && near(pa.at.1, pb.at.1) && near(pa.size.0, pb.size.0) && near(pa.size.1, pb.size.1) && near(pa.drill, pb.drill);
        if !same {
            return Err(format!("pad {pa:?} differs from the library's {pb:?}"));
        }
    }
    match (a.courtyard, b.courtyard) {
        (Some(ca), Some(cb)) if ca.iter().zip(cb).all(|(x, y)| (x - y).abs() < 0.01) => Ok(()),
        (ca, cb) => Err(format!("courtyard {ca:?}, the library's {cb:?}")),
    }
}

pub struct BoardSetup {
    pub title: String,
    pub layers: Vec<String>,
    pub stack: Vec<(String, f64)>,
}

pub fn board_setup(path: &Path) -> Result<BoardSetup, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    let title = root.child("title_block").and_then(|block| block.child("title")).map(|title| text_of(title, 0)).unwrap_or_default();
    let layers = root.child("layers").into_iter().flat_map(kelvin_engine::sexpr::List::children)
        .map(|layer| text_of(layer, 0)).filter(|name| name.ends_with(".Cu")).collect();
    let stack = root.child("setup").and_then(|setup| setup.child("stackup"))
        .into_iter().flat_map(kelvin_engine::sexpr::List::children)
        .filter(|layer| layer.name() == "layer")
        .map(|layer| (text_of(layer, 0), layer.child("thickness").map_or(0.0, |t| number(t, 0))))
        .filter(|(name, _)| name.ends_with(".Cu") || name.starts_with("dielectric"))
        .collect();
    Ok(BoardSetup { title, layers, stack })
}

fn symbol_nodes<'a>(root: &'a List<'a>, name: &str) -> Vec<&'a List<'a>> {
    let exact: Vec<&List> = root.children().filter(|item| item.name() == "symbol" && text_of(item, 0) == name).collect();
    if exact.iter().any(|item| item.children().any(|child| child.name() == "pin")) {
        return exact;
    }
    let prefix = format!("{name}_");
    let units: Vec<&List> = exact.iter().flat_map(|item| item.children()).filter(|item| item.name() == "symbol" && text_of(item, 0).starts_with(&prefix)).collect();
    if units.is_empty() { exact } else { units }
}

pub fn symbol_pins(path: &Path, name: &str) -> Result<Vec<(String, String)>, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pins: Vec<(String, String)> = symbol_nodes(&root, name)
        .into_iter()
        .flat_map(|symbol| symbol.children().filter(|child| child.name() == "pin"))
        .map(|pin| {
            let number = pin.child("number").map(|n| text_of(n, 0)).unwrap_or_default();
            let label = pin.child("name").map(|n| text_of(n, 0)).unwrap_or_default();
            (number, label)
        })
        .collect();
    pins.sort_by(|a, b| a.0.parse::<usize>().unwrap_or(usize::MAX).cmp(&b.0.parse::<usize>().unwrap_or(usize::MAX)).then(a.0.cmp(&b.0)));
    Ok(pins)
}

pub fn symbol_pin_points(path: &Path, name: &str) -> Result<Vec<(String, f64, f64)>, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut points: Vec<(String, f64, f64)> = symbol_nodes(&root, name)
        .into_iter()
        .flat_map(|symbol| symbol.children().filter(|child| child.name() == "pin"))
        .map(|pin| {
            let number = pin.child("number").map(|n| text_of(n, 0)).unwrap_or_default();
            let (x, y) = point(pin.child("at"));
            (number, x, y)
        })
        .collect();
    points.sort_by(|a, b| a.0.parse::<usize>().unwrap_or(usize::MAX).cmp(&b.0.parse::<usize>().unwrap_or(usize::MAX)).then(a.0.cmp(&b.0)));
    Ok(points)
}

pub fn symbol_node(path: &Path, name: &str) -> Result<Option<String>, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(root.children().find(|item| item.name() == "symbol" && text_of(item, 0) == name).map(|item| source[item.span.clone()].to_string()))
}

pub struct Symbol {
    pub reference: String,
    pub uuid: String,
    pub x: f64,
    pub y: f64,
    pub instance_references: Vec<String>,
}

pub fn parse_symbols(path: &Path) -> Result<Vec<Symbol>, String> {
    let source = read(path)?;
    let root = sexpr::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(root
        .children()
        .filter(|item| item.name() == "symbol")
        .map(|item| {
            let (x, y) = point(item.child("at"));
            let instance_references = item
                .child("instances")
                .into_iter()
                .flat_map(kelvin_engine::sexpr::List::children)
                .flat_map(kelvin_engine::sexpr::List::children)
                .filter_map(|path| path.child("reference").map(|r| text_of(r, 0)))
                .collect();
            Symbol {
                reference: property(item, "Reference").map(|p| text_of(p, 1)).unwrap_or_default(),
                uuid: item.child("uuid").map(|u| text_of(u, 0)).unwrap_or_default(),
                x,
                y,
                instance_references,
            }
        })
        .collect())
}
