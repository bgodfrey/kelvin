// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/pcb_io_odbpp.cpp (SaveBoard, ExportODB, CreateEntity, GenerateFiles) and
// pcb_io_odbpp.h (ODB_DRILL_SPAN).

mod attribute;
mod component;
mod eda;
mod features;
mod items;
mod layer;
mod matrix;
mod netlist;
mod step;
mod util;

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use rayon::prelude::*;

use crate::jobs::OdbUnits;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::units::IU_PER_MM;

use super::layer_items::{AuxLayerType, AuxLayers, LayerItem as Item};
use super::DateTime;
use eda::{EdaData, SubnetRef};
use layer::LayerEntity;
use util::{TextWriter, Units};

const FONTS_STANDARD: &str = include_str!("fonts_standard");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DrillSpan {
    start: PcbLayerId,
    end: PcbLayerId,
    is_backdrill: bool,
    is_non_plated: bool,
}

impl DrillSpan {
    fn top_layer(&self) -> PcbLayerId {
        if self.start < self.end { self.start } else { self.end }
    }

    fn bottom_layer(&self) -> PcbLayerId {
        if self.start < self.end { self.end } else { self.start }
    }
}

impl Ord for DrillSpan {
    fn cmp(&self, other: &DrillSpan) -> Ordering {
        self.top_layer()
            .cmp(&other.top_layer())
            .then(self.bottom_layer().cmp(&other.bottom_layer()))
            .then(other.is_backdrill.cmp(&self.is_backdrill))
            .then(other.is_non_plated.cmp(&self.is_non_plated))
            .then(self.start.cmp(&other.start))
            .then(self.end.cmp(&other.end))
    }
}

impl PartialOrd for DrillSpan {
    fn partial_cmp(&self, other: &DrillSpan) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct Odb<'a> {
    board: &'a Board,
    connectivity: &'a ConnectivityData,
    units: Units,
    layer_name_list: Vec<(PcbLayerId, String)>,
    drill_layers: BTreeMap<DrillSpan, Vec<Item>>,
    drill_span_names: BTreeMap<DrillSpan, String>,
    auxiliary_layers: AuxLayers,
    slot_holes: BTreeMap<(PcbLayerId, PcbLayerId), Vec<(usize, usize)>>,
    pad_subnets: HashMap<(usize, usize), SubnetRef>,
    plane_subnets: HashMap<(PcbLayerId, usize), SubnetRef>,
    track_subnets: HashMap<usize, SubnetRef>,
    eda: EdaData,
    variant: String,
    net_order: Vec<i32>,
}

impl Odb<'_> {
    fn via_flash(&self, track: usize, layer: PcbLayerId) -> bool {
        self.connectivity.flash_layer(self.board, ItemRef::Track(track as u32), layer)
    }

    fn pad_flash(&self, footprint: usize, pad: usize, layer: PcbLayerId) -> bool {
        self.connectivity.flash_layer(self.board, ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 }, layer)
    }
}

#[derive(Default)]
pub struct OdbTree {
    pub directories: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
}

impl OdbTree {
    fn directory(&mut self, path: &str) {
        let mut prefix = String::new();
        for part in path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if !self.directories.contains(&prefix) {
                self.directories.push(prefix.clone());
            }
        }
    }

    fn file(&mut self, path: String, text: String) {
        self.files.push((path, text.into_bytes()));
    }

    pub fn walk_order(&self) -> Vec<(String, Option<&[u8]>)> {
        let mut entries: Vec<(String, Option<&[u8]>)> = self.directories.iter().map(|d| (format!("{d}/"), None)).collect();
        entries.extend(self.files.iter().map(|(path, data)| (path.clone(), Some(data.as_slice()))));
        let key = |path: &str| path.trim_end_matches('/').split('/').map(str::to_uppercase).collect::<Vec<_>>();
        entries.sort_by_key(|(path, _)| key(path));
        entries
    }
}

fn sorted_net_codes(board: &Board) -> Vec<i32> {
    let mut nets: Vec<(&str, i32)> = board.nets.iter().enumerate().map(|(code, name)| (name.as_str(), code as i32)).collect();
    nets.sort();
    nets.into_iter().map(|(_, code)| code).collect()
}

pub fn write_odb(
    board: &Board,
    connectivity: &ConnectivityData,
    units: OdbUnits,
    precision: i32,
    variant: &str,
    now: &DateTime,
) -> OdbTree {
    let units = match units {
        OdbUnits::Inch => Units { units_str: "INCH", scale: (1.0 / 25.4) / IU_PER_MM, symbol_scale: (1.0 / 25.4) / 1000.0, sigfig: precision.max(0) as usize },
        OdbUnits::Mm => Units { units_str: "MM", scale: 1.0 / IU_PER_MM, symbol_scale: 1.0 / 1000.0, sigfig: precision.max(0) as usize },
    };
    let mut odb = Odb {
        board,
        connectivity,
        units,
        layer_name_list: Vec::new(),
        drill_layers: BTreeMap::new(),
        drill_span_names: BTreeMap::new(),
        auxiliary_layers: AuxLayers::new(),
        slot_holes: BTreeMap::new(),
        pad_subnets: HashMap::new(),
        plane_subnets: HashMap::new(),
        track_subnets: HashMap::new(),
        eda: EdaData::new(),
        variant: variant.to_string(),
        net_order: sorted_net_codes(board),
    };
    let matrix = odb.init_matrix_layer_data();
    let mut layers: BTreeMap<String, LayerEntity> = odb.make_layer_entity();
    odb.init_eda_data(&mut layers);
    {
        let odb = &odb;
        let mut work: Vec<(&String, &mut LayerEntity)> = layers.iter_mut().collect();
        work.par_iter_mut().for_each(|(name, layer)| odb.init_layer_entity(name, layer));
    }
    for (name, layer) in layers.iter_mut() {
        for (subnet, kind, feature_id) in std::mem::take(&mut layer.feature_ids) {
            odb.eda.add_feature_id(subnet, kind, name, feature_id);
        }
    }
    let mut tree = OdbTree::default();
    tree.directory("fonts");
    tree.file("fonts/standard".into(), FONTS_STANDARD.into());
    tree.directory("input");
    tree.directory("matrix");
    tree.file("matrix/matrix".into(), matrix.generate_file());
    tree.directory("steps/pcb");
    odb.generate_step_files(&mut tree, &mut layers, now);
    tree.directory("misc");
    let mut info = String::new();
    let mut writer = TextWriter::new(&mut info);
    let stamp = format!("{:04}{:02}{:02}.{:02}{:02}{:02}", now.year, now.month, now.day, now.hour, now.minute, now.second);
    for (key, value) in [
        ("JOB_NAME", "job".to_string()),
        ("UNITS", units.units_str.to_string()),
        ("ODB_VERSION_MAJOR", "8".into()),
        ("ODB_VERSION_MINOR", "1".into()),
        ("ODB_SOURCE", "KiCad EDA".into()),
        ("CREATION_DATE", stamp.clone()),
        ("SAVE_DATE", stamp),
        ("SAVE_APP", format!("KiCad EDA {}", super::BUILD_VERSION)),
    ] {
        writer.write_equation_line(key, value);
    }
    tree.file("misc/info".into(), info);
    for name in ["symbols", "user", "wheels"] {
        tree.directory(name);
    }
    tree
}
