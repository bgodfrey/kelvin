// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stitch.cpp.
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{V2, shape_poly_set::ShapePolySet};
use crate::kiid::Kiid;
use crate::pcb::units::mm_to_iu;
use crate::sexpr::List;

use super::view::{apply, coordinates, tree};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Area {
    pub id: Kiid,
    pub net: String,
    pub pitch: i32,
    pub size: Option<(i32, i32)>,
    pub members: BTreeMap<Kiid, V2>,
    pub locked: bool,
    pub linked: bool,
    pub guarded: Option<String>,
    outline: Vec<V2>,
    origin: V2,
    staggered: bool,
    cells: BTreeSet<V2>,
    pub positions: BTreeSet<V2>,
    pub poisson_seed: Option<u32>,
}

fn id(item: &List) -> Option<Kiid> {
    Kiid::parse(&item.child("uuid")?.atom(0)?.text())
}

fn via_positions(root: &List) -> BTreeMap<Kiid, V2> {
    root.children().filter(|l| l.name() == "via").filter_map(|v| Some((id(v)?, coordinates(v.child("at")?)?))).collect()
}

fn members(item: &List) -> BTreeSet<Kiid> {
    item.child("members").into_iter().flat_map(List::args).filter_map(|n| Kiid::parse(&n.as_atom()?.text())).collect()
}

impl Area {
    pub(super) fn parse(item: &List) -> Option<Self> {
        if item.name() != "generated" || item.child("type")?.atom(0)?.raw != "via_stitch" {
            return None;
        }
        let text = |name| Some(item.child(name)?.atom(0)?.text().into_owned());
        let seed = item.child("seed").map_or(Some(0), |l| l.atom(0)?.i64())?;
        if !(i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&seed) {
            return None;
        }
        let length = |name| item.child(name).and_then(|l| l.atom(0)?.f64()).map(mm_to_iu).unwrap_or(0);
        let pitch = length("pitch");
        let layout = item.child("layout").map_or(Some(0), |l| l.atom(0)?.i64())?;
        if !(0..=2).contains(&layout) {
            return None;
        }
        let guarded = match item.child("mode").map_or(Some(0), |l| l.atom(0)?.i64())? {
            0 => None,
            1 => Some(text("guarded_net_name")?),
            _ => return None,
        };
        let outline: Vec<_> = item.child("outline")?.child("pts")?.children().map(coordinates).collect::<Option<_>>()?;
        if pitch <= 0 || outline.len() < 3 {
            return None;
        }
        let mut excluded = BTreeSet::new();
        let mut positions = BTreeSet::new();
        if let Some(cells) = item.child("excluded_grid_cells") {
            for ij in cells.child("cells")?.children() {
                excluded.insert(V2::new(ij.atom(0)?.i64()?.try_into().ok()?, ij.atom(1)?.i64()?.try_into().ok()?));
            }
        }
        if let Some(points) = item.child("excluded_positions") {
            for xy in points.child("pts")?.children() {
                positions.insert(coordinates(xy)?);
            }
        }
        let size = if let Some(templates) = item.child("templates") {
            if templates.children().count() != 1 {
                return None;
            }
            let via = templates.child("template")?.child("via")?;
            if via.args().iter().any(|node| node.as_atom().is_some()) || via.child("padstack").is_some() {
                return None;
            }
            let layers = via.child("layers")?;
            if layers.atom(0)?.text() != "F.Cu" || layers.atom(1)?.text() != "B.Cu" {
                return None;
            }
            Some((mm_to_iu(via.child("size")?.atom(0)?.f64()?), mm_to_iu(via.child("drill")?.atom(0)?.f64()?)))
        } else {
            None
        };
        Some(Self {
            linked: false,
            size,
            id: id(item)?,
            net: text("net_name")?,
            pitch,
            guarded,
            outline,
            cells: excluded,
            positions,
            poisson_seed: (layout == 2).then_some(seed as u32),
            origin: V2::new(length("origin_offset_x"), length("origin_offset_y")),
            staggered: layout == 1,
            locked: text("locked").as_deref() == Some("yes"),
            members: BTreeMap::new(),
        })
    }

    pub fn via_id(&self, point: V2) -> Kiid {
        Kiid::from_name(&format!("via_stitch/{}/{}/{}", self.id, point.x, point.y))
    }

    pub fn polygon(&self) -> ShapePolySet {
        let mut polygon = ShapePolySet::default();
        polygon.new_outline();
        for &p in &self.outline {
            polygon.append(p, 0, -1);
        }
        polygon
    }

    pub fn grid(&self, polygon: &ShapePolySet, limit: usize) -> Option<Vec<V2>> {
        let bounds = polygon.bbox(0);
        let pitch = i64::from(self.pitch);
        let row = |y| (i64::from(y) - i64::from(self.origin.y)).div_euclid(pitch);
        let col = |x| (i64::from(x) - i64::from(self.origin.x)).div_euclid(pitch);
        if (row(bounds.bottom()) - row(bounds.y()) + 1).checked_mul(col(bounds.right()) - col(bounds.x()) + 1)? > limit as i64 {
            return None;
        }
        let mut points = Vec::new();
        for j in row(bounds.y())..=row(bounds.bottom()) {
            let shift = if self.staggered && j % 2 != 0 { pitch / 2 } else { 0 };
            for i in col(bounds.x())..=col(bounds.right()) {
                if self.cells.contains(&V2::new(i as i32, j as i32)) {
                    continue;
                }
                let x = i64::from(self.origin.x) + i * pitch + shift;
                let y = i64::from(self.origin.y) + j * pitch;
                let p = V2::new(x.try_into().ok()?, y.try_into().ok()?);
                if polygon.contains(p, -1, 0, false) {
                    points.push(p);
                }
            }
        }
        Some(points)
    }
}

pub(super) fn read(root: &List) -> Vec<Area> {
    if root.child("generated").is_none() {
        return Vec::new();
    }
    let vias = via_positions(root);
    root.children()
        .filter_map(|item| {
            let mut area = Area::parse(item)?;
            let key = format!("Kelvin.Stitch.{}", area.id);
            area.linked = root.children().any(|l| l.name() == "property" && l.atom(0).is_some_and(|a| a.text() == key));
            for key in members(item) {
                area.members.insert(key, *vias.get(&key)?);
            }
            Some(area)
        })
        .collect()
}

pub(super) fn write(source: String, areas: &[Area]) -> String {
    if areas.is_empty() && !source.contains("Kelvin.Stitch.") {
        return source;
    }
    let root = tree(&source).expect("a merged board is balanced");
    let vias = via_positions(&root);
    let mut edits = Vec::new();
    let mut linked = BTreeMap::new();
    for property in root.children().filter(|l| l.name() == "property") {
        if let Some(generator) = new_generator(property, &root, &vias, &source) {
            let Some(key) = property.atom(0).and_then(|a| a.text().strip_prefix("Kelvin.Stitch.").and_then(Kiid::parse)) else { continue };
            if let Some(area) = areas.iter().find(|a| a.id == key) {
                if area.linked {
                    linked.insert(key, generator);
                }
            } else {
                edits.push((property.span.end..property.span.end, format!(" {generator}")));
            }
        }
    }
    for item in root.children().filter(|item| item.name() == "generated") {
        let Some(area) = areas.iter().find(|a| Some(a.id) == id(item)) else { continue };
        if area.locked {
            continue;
        }
        if area.linked {
            let Some(generator) = linked.get(&area.id) else {
                if !root.children().any(|l| l.name() == "property" && l.atom(0).is_some_and(|a| a.text() == format!("Kelvin.Stitch.{}", area.id))) {
                    edits.push((item.span.clone(), String::new()));
                }
                continue;
            };
            if let (Some(old), Ok(next)) = (item.child("outline"), tree(generator)) {
                if let Some(outline) = next.child("outline") {
                    edits.push((old.span.clone(), generator[outline.span.clone()].to_owned()));
                }
            }
        }
        let old = members(item);
        let current: BTreeSet<_> = vias
            .iter()
            .filter_map(|(&key, &p)| {
                (area.members.get(&key) == Some(&p) || key == area.via_id(p) || (area.linked && key == Kiid::from_name(&format!("Kelvin.Stitch.{}/{}/{}", area.id, p.x, p.y))))
                    .then_some(key)
            })
            .collect();
        if old == current {
            continue;
        }
        let end = item.span.end - 1;
        let span = item.child("members").map_or(end..end, |l| l.span.clone());
        let ids: String = current.into_iter().map(|key| format!(" \"{key}\"")).collect();
        edits.push((span, format!("(members{ids})")));
    }
    apply(&source, edits)
}

fn new_generator(property: &List, root: &List, vias: &BTreeMap<Kiid, V2>, source: &str) -> Option<String> {
    use crate::pcb::{out::quote, units::format_internal_units as iu};
    let key = property.atom(0)?.text();
    let generator = Kiid::parse(key.strip_prefix("Kelvin.Stitch.")?)?;
    let args: serde_json::Value = serde_json::from_str(&property.atom(1)?.text()).ok()?;
    let pitch = i32::try_from(args["spacing"].as_i64()?).ok()?;
    let diameter = i32::try_from(args["diameter"].as_i64()?).ok()?;
    let drill = i32::try_from(args["drill"].as_i64()?).ok()?;
    let net = quote(args["net"].as_str()?);
    let owned: Vec<_> = vias.iter().filter(|(id, p)| **id == Kiid::from_name(&format!("{key}/{}/{}", p.x, p.y))).collect();
    let members: String = owned.iter().map(|(id, _)| format!(" \"{id}\"")).collect();
    let (mode, outline) = match args["along"].as_str()? {
        "trace" => {
            let trace = Kiid::parse(args["trace"].as_str()?)?;
            let item = root.children().find(|l| matches!(l.name(), "segment" | "arc") && id(l) == Some(trace))?;
            let guarded = quote(&item.child("net")?.atom(0)?.text());
            let mut lo = coordinates(item.child("start")?)?;
            let mut hi = lo;
            for p in owned.iter().map(|(_, p)| **p).chain([coordinates(item.child("end")?)?]) {
                lo.x = lo.x.min(p.x);
                lo.y = lo.y.min(p.y);
                hi.x = hi.x.max(p.x);
                hi.y = hi.y.max(p.y);
            }
            let (x, y) = (iu(lo.x.saturating_sub(diameter / 2)), iu(lo.y.saturating_sub(diameter / 2)));
            let (u, v) = (iu(hi.x.saturating_add(diameter / 2)), iu(hi.y.saturating_add(diameter / 2)));
            (format!("(mode 1) (guarded_net_name {guarded})"), format!("(pts (xy {x} {y}) (xy {u} {y}) (xy {u} {v}) (xy {x} {v}))"))
        }
        "area" => {
            let zone = Kiid::parse(args["zone"].as_str()?)?;
            let item = root.children().find(|l| l.name() == "zone" && id(l) == Some(zone))?;
            if item.children().filter(|l| l.name() == "polygon").count() != 1 {
                return None;
            }
            ("(mode 0)".into(), source[item.child("polygon")?.child("pts")?.span.clone()].to_owned())
        }
        _ => return None,
    };
    let template = Kiid::from_name(&format!("{key}/template"));
    Some(format!(
        "(generated (uuid \"{generator}\") (type via_stitch) (name \"Via Stitching\") (layer \"F.Cu\") (pitch {}) (layout 0) {mode} (net_name {net}) (outline {outline}) (templates (template (name \"via\") (via (at 0 0) (size {}) (drill {}) (layers \"F.Cu\" \"B.Cu\") (free yes) (net {net}) (uuid \"{template}\")))) (members{members}))",
        iu(pitch),
        iu(diameter),
        iu(drill)
    ))
}
