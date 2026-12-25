// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_eda_data.cpp.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use rayon::prelude::*;

use crate::core::pcb_item::move_footprint;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint_bbox::{footprint_bbox, BoardVisibility};
use crate::pcb::connectivity::pad_flash_layer;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::footprint_rotate::{rotate_footprint, set_footprint_orientation};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::shape::FillType;
use crate::pcb::trigo::{ANGLE_0, ANGLE_180};
use crate::pcb::units::mm_to_iu;

use super::super::hash_eda::{footprint_digest, HASH_POS, REL_COORD};
use super::super::DateTime;
use super::attribute::{write_record_attributes, AttrManager, RecordAttributes};
use super::features::SurfaceData;
use super::util::{remove_whitespace, Units};
use crate::pcb::footprint_hull::bounding_hull;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureIdType {
    Copper,
    Hole,
}

#[derive(Debug, Clone, Copy)]
pub enum SubnetKind {
    Via,
    Trace,
    Plane,
    Toeprint { bottom: bool, comp_num: usize, toep_num: usize },
}

struct Subnet {
    index: usize,
    kind: SubnetKind,
    feature_ids: Vec<(FeatureIdType, usize, usize)>,
}

struct Net {
    index: usize,
    name: String,
    attributes: RecordAttributes,
    subnets: Vec<Subnet>,
}

#[derive(Debug, Clone, Copy)]
pub struct SubnetRef {
    net: usize,
    subnet: usize,
}

pub struct Outline(Option<SurfaceData>);

impl Outline {
    fn write(&self, out: &mut String, units: &Units) {
        let Some(surfaces) = &self.0 else { return };
        out.push_str("CT\n");
        surfaces.write(out, units);
        out.push_str("CE\n");
    }
}

pub struct Pin {
    pub index: usize,
    pub name: String,
    center: V2,
    pin_type: &'static str,
    etype: &'static str,
    mtype: &'static str,
    outlines: Vec<Outline>,
}

pub struct Package {
    pub index: usize,
    name: String,
    pitch: u64,
    xmin: i64,
    ymin: i64,
    xmax: i64,
    ymax: i64,
    outlines: Vec<Outline>,
    pub pins: Vec<Pin>,
}

pub struct EdaData {
    nets_map: BTreeMap<i32, usize>,
    nets: Vec<Net>,
    packages: Vec<Package>,
    footprint_packages: Vec<usize>,
    layers_map: HashMap<String, usize>,
    layers: Vec<String>,
    attributes: AttrManager,
}

fn effective_polygon(board: &Board, pad: &Pad) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    let layer = pad.padstack.effective_layer_for(F_CU);
    let max_error = board.design.max_error;
    pad.transform_shape_to_polygon(&mut set, layer, 0, max_error, ErrorLoc::Inside, max_error);
    set
}

fn normalized_footprint(board: &Board, footprint: &Footprint) -> Footprint {
    let mut fp = footprint.clone();
    let delta = V2::ZERO - fp.pos;
    move_footprint(&mut fp, delta);
    if footprint.is_flipped() {
        flip_footprint(board, &mut fp);
        rotate_footprint(&mut fp, ANGLE_180, board.design.max_error);
        flip_footprint(board, &mut fp);
    }
    set_footprint_orientation(&mut fp, ANGLE_0, board.design.max_error);
    fp
}

fn build_package(board: &Board, fp: &Footprint, package_index: usize) -> Package {
    let mut name = remove_whitespace(&fp.fpid.item);
    if name.is_empty() {
        name = "__".into();
    }
    let bbox = footprint_bbox(board, &BoardVisibility::default(), fp, true);
    let mut pitch = if fp.pads.len() < 2 { mm_to_iu(1.0) as u64 } else { u64::MAX };
    for (i, pad1) in fp.pads.iter().enumerate() {
        for pad2 in &fp.pads[i + 1..] {
            pitch = pitch.min((pad1.pos - pad2.pos).euclidean_norm() as u64);
        }
    }
    let front = courtyard(fp, F_CRTYD);
    let back = courtyard(fp, B_CRTYD);
    let outline = if back.outline_count() > 0 {
        back
    } else if front.outline_count() > 0 {
        front
    } else {
        bounding_hull(board, fp).unwrap_or_default()
    };
    let outlines = (0..outline.outline_count()).map(|index| Outline(SurfaceData::new(outline.cpolygon(index), FillType::FilledShape))).collect();
    let pins = fp.pads.iter().enumerate().map(|(index, pad)| make_pin(board, fp, pad, index)).collect();
    Package {
        index: package_index,
        name,
        pitch,
        xmin: i64::from(bbox.position().x),
        ymin: i64::from(bbox.position().y),
        xmax: i64::from(bbox.end().x),
        ymax: i64::from(bbox.end().y),
        outlines,
        pins,
    }
}

fn make_pin(board: &Board, fp: &Footprint, pad: &Pad, index: usize) -> Pin {
    let mut name = remove_whitespace(&pad.number);
    if pad.attribute == PadAttrib::Npth {
        name = format!("NPTH{index}");
    } else if name.is_empty() {
        name = format!("PAD{index}");
    }
    let has_hole = pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0;
    let on_copper = pad.is_on_copper_layer();
    let etype = match pad.attribute {
        PadAttrib::Npth => "M",
        _ if on_copper => "E",
        _ => "U",
    };
    let mtype = if (has_hole && on_copper) || pad.attribute == PadAttrib::Pth {
        "T"
    } else if has_hole && pad.attribute == PadAttrib::Npth {
        "H"
    } else if pad.attribute == PadAttrib::Smd {
        "S"
    } else {
        "U"
    };
    let polygons = effective_polygon(board, pad);
    let outlines =
        if polygons.outline_count() > 0 { vec![Outline(SurfaceData::new(polygons.cpolygon(0), FillType::FilledShape))] } else { Vec::new() };
    Pin {
        index,
        name,
        center: pad.fp_relative_position(Some(&fp.frame())),
        pin_type: if has_hole { "T" } else { "S" },
        etype,
        mtype,
        outlines,
    }
}

impl EdaData {
    pub fn new() -> EdaData {
        let none = Net { index: 0, name: "$NONE$".into(), attributes: RecordAttributes::new(), subnets: Vec::new() };
        EdaData {
            nets_map: BTreeMap::from([(0, 0)]),
            nets: vec![none],
            packages: Vec::new(),
            footprint_packages: Vec::new(),
            layers_map: HashMap::new(),
            layers: Vec::new(),
            attributes: AttrManager::default(),
        }
    }

    pub fn add_net(&mut self, code: i32, name: &str) {
        if self.nets_map.contains_key(&code) {
            return;
        }
        let index = self.nets.len();
        self.nets_map.insert(code, index);
        self.nets.push(Net { index, name: remove_whitespace(name), attributes: RecordAttributes::new(), subnets: Vec::new() });
    }

    pub fn net_index(&self, code: i32) -> usize {
        self.nets[self.nets_map[&code]].index
    }

    pub fn add_subnet(&mut self, code: i32, kind: SubnetKind) -> SubnetRef {
        let net = self.nets_map[&code];
        let subnets = &mut self.nets[net].subnets;
        let subnet = subnets.len();
        subnets.push(Subnet { index: subnet, kind, feature_ids: Vec::new() });
        SubnetRef { net, subnet }
    }

    pub fn subnet_index(&self, subnet: SubnetRef) -> usize {
        self.nets[subnet.net].subnets[subnet.subnet].index
    }

    fn get_lyr_idx(&mut self, layer: &str) -> usize {
        if let Some(&index) = self.layers_map.get(layer) {
            return index;
        }
        let index = self.layers_map.len();
        self.layers_map.insert(layer.to_string(), index);
        self.layers.push(layer.to_string());
        index
    }

    pub fn add_feature_id(&mut self, subnet: SubnetRef, kind: FeatureIdType, layer: &str, feature_id: usize) {
        let layer = self.get_lyr_idx(layer);
        self.nets[subnet.net].subnets[subnet.subnet].feature_ids.push((kind, layer, feature_id));
    }

    pub fn package_of(&self, footprint: usize) -> &Package {
        &self.packages[self.footprint_packages[footprint]]
    }

    pub fn add_packages(&mut self, board: &Board) {
        let digests: Vec<u128> = board
            .footprints
            .par_iter()
            .map(|footprint| {
                let fp = normalized_footprint(board, footprint);
                footprint_digest(board, &fp, HASH_POS | REL_COORD, |index, layer| pad_flash_layer(&fp.pads[index], layer, |_| false))
            })
            .collect();
        let mut package_of_digest: HashMap<u128, usize> = HashMap::new();
        let mut representatives: Vec<usize> = Vec::new();
        for (index, digest) in digests.into_iter().enumerate() {
            let package = *package_of_digest.entry(digest).or_insert_with(|| {
                representatives.push(index);
                representatives.len() - 1
            });
            self.footprint_packages.push(package);
        }
        self.packages = representatives
            .par_iter()
            .enumerate()
            .map(|(package_index, &index)| build_package(board, &normalized_footprint(board, &board.footprints[index]), package_index))
            .collect();
    }

    pub fn write(&self, out: &mut String, units: &Units, now: &DateTime) {
        out.push_str(&format!("# {}\n", now.iso8601()));
        out.push_str(&format!("HDR KiCad EDA {}\n", super::super::BUILD_VERSION));
        out.push_str(&format!("UNITS={}\n", units.units_str));
        out.push_str("LYR");
        for layer in &self.layers {
            out.push(' ');
            out.push_str(layer);
        }
        out.push('\n');
        self.attributes.write_attributes(out);
        for net in &self.nets {
            out.push_str(&format!("#NET {}\n", net.index));
            out.push_str(&format!("NET {}", net.name));
            write_record_attributes(out, &net.attributes);
            out.push('\n');
            for subnet in &net.subnets {
                out.push_str("SNT ");
                match subnet.kind {
                    SubnetKind::Via => out.push_str("VIA"),
                    SubnetKind::Trace => out.push_str("TRC"),
                    SubnetKind::Plane => out.push_str("PLN S E 0"),
                    SubnetKind::Toeprint { bottom, comp_num, toep_num } => {
                        out.push_str(&format!("TOP {} {comp_num} {toep_num}", if bottom { "B" } else { "T" }));
                    }
                }
                out.push('\n');
                for (kind, layer, feature) in &subnet.feature_ids {
                    let kind = if *kind == FeatureIdType::Copper { "C" } else { "H" };
                    out.push_str(&format!("FID {kind} {layer} {feature}\n"));
                }
            }
        }
        for (i, pkg) in self.packages.iter().enumerate() {
            out.push_str(&format!("# PKG {i}\n"));
            let value = |v: f64| units.data2string(v);
            out.push_str(&format!(
                "PKG {} {} {} {} {} {};\n",
                pkg.name,
                value(pkg.pitch as f64),
                value(pkg.xmin as f64),
                value(pkg.ymin as f64),
                value(pkg.xmax as f64),
                value(pkg.ymax as f64)
            ));
            for outline in &pkg.outlines {
                outline.write(out, units);
            }
            for pin in &pkg.pins {
                let _ = write!(out, "PIN {} {} ", pin.name, pin.pin_type);
                units.write_xy(out, pin.center);
                let _ = writeln!(out, " 0 {} {}", pin.etype, pin.mtype);
                for outline in &pin.outlines {
                    outline.write(out, units);
                }
            }
            out.push_str("#\n");
        }
    }
}
