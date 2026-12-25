// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_entity.cpp (ODB_MATRIX_ENTITY).

use std::collections::{BTreeMap, BTreeSet};

use crate::pcb::board_stackup::synchronize_with_board;
use crate::pcb::export::layer_items::auxiliary_via_layers;
use crate::pcb::layer::*;
use crate::pcb::padstack::{is_back_layer, is_front_layer, DrillProps};
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;

use super::util::{gen_legal_entity_name, TextWriter};
use super::{AuxLayerType, DrillSpan, Item, Odb};

const KEY_CORE: &str = "core";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerType {
    Undefined,
    Signal,
    Dielectric,
    SolderMask,
    SolderPaste,
    SilkScreen,
    Drill,
    Document,
    Component,
}

impl LayerType {
    fn name(self) -> &'static str {
        match self {
            LayerType::Undefined => "UNDEFINED",
            LayerType::Signal => "SIGNAL",
            LayerType::Dielectric => "DIELECTRIC",
            LayerType::SolderMask => "SOLDER_MASK",
            LayerType::SolderPaste => "SOLDER_PASTE",
            LayerType::SilkScreen => "SILK_SCREEN",
            LayerType::Drill => "DRILL",
            LayerType::Document => "DOCUMENT",
            LayerType::Component => "COMPONENT",
        }
    }
}

struct MatrixLayer {
    span: Option<(String, String)>,
    backdrill: bool,
    dielectric_core: Option<bool>,
    row: u32,
    name: String,
    misc: bool,
    layer_type: LayerType,
}

impl MatrixLayer {
    fn new(row: u32, name: &str) -> MatrixLayer {
        MatrixLayer {
            span: None,
            backdrill: false,
            dielectric_core: None,
            row,
            name: gen_legal_entity_name(name),
            misc: false,
            layer_type: LayerType::Undefined,
        }
    }
}

pub struct Matrix {
    layers: Vec<MatrixLayer>,
}

impl Matrix {
    fn ensure_unique_layer_names(&mut self) {
        let mut name_to_indices: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, layer) in self.layers.iter().enumerate() {
            name_to_indices.entry(layer.name.clone()).or_default().push(index);
        }
        for indices in name_to_indices.values().filter(|indices| indices.len() > 1) {
            for (count, &index) in indices.iter().enumerate() {
                let suffix = format!("_{}", count + 1);
                let mut name = format!("{}{suffix}", self.layers[index].name);
                if name.len() > 64 {
                    let mut base = self.layers[index].name.clone();
                    if suffix.len() < base.len() {
                        base.truncate(64 - suffix.len());
                        name = format!("{base}{suffix}");
                    }
                }
                self.layers[index].name = name;
            }
        }
    }

    pub fn generate_file(&self) -> String {
        let mut out = String::new();
        let mut writer = TextWriter::new(&mut out);
        writer.begin_array("STEP");
        writer.write_equation_line("COL", 1);
        writer.write_equation_line("NAME", "PCB");
        writer.end_array();
        for layer in &self.layers {
            writer.begin_array("LAYER");
            writer.write_equation_line("ROW", layer.row);
            writer.write_equation_line("CONTEXT", if layer.misc { "MISC" } else { "BOARD" });
            writer.write_equation_line("TYPE", layer.layer_type.name());
            if layer.backdrill {
                writer.write_equation_line("ADD_TYPE", "BACKDRILL");
            }
            writer.write_equation_line("NAME", layer.name.to_uppercase());
            writer.write_equation_line("OLD_NAME", "");
            writer.write_equation_line("POLARITY", "POSITIVE");
            if let Some(core) = layer.dielectric_core {
                writer.write_equation_line("DIELECTRIC_TYPE", if core { "CORE" } else { "PREPREG" });
            }
            if let Some((start, end)) = &layer.span {
                writer.write_equation_line("START_NAME", start.to_uppercase());
                writer.write_equation_line("END_NAME", end.to_uppercase());
            }
            writer.write_equation_line("COLOR", "0");
            writer.end_array();
        }
        out
    }
}

fn backdrill_span(drill: &DrillProps) -> Option<DrillSpan> {
    (drill.start != UNDEFINED_LAYER && drill.end != UNDEFINED_LAYER && (drill.size.x > 0 || drill.size.y > 0))
        .then_some(DrillSpan { start: drill.start, end: drill.end, is_backdrill: true, is_non_plated: true })
}

impl Odb<'_> {
    fn push_matrix_layer(&mut self, layers: &mut Vec<MatrixLayer>, matrix: MatrixLayer, layer: PcbLayerId) {
        self.layer_name_list.push((layer, matrix.name.clone()));
        layers.push(matrix);
    }

    fn add_matrix_layer_field(&mut self, layers: &mut Vec<MatrixLayer>, mut matrix: MatrixLayer, layer: PcbLayerId) -> bool {
        matrix.layer_type = match layer {
            F_PASTE | B_PASTE => LayerType::SolderPaste,
            F_SILKS | B_SILKS => LayerType::SilkScreen,
            F_MASK | B_MASK => LayerType::SolderMask,
            B_CRTYD | F_CRTYD | EDGE_CUTS | B_FAB | F_FAB | F_ADHES | B_ADHES | DWGS_USER | CMTS_USER | ECO1_USER | ECO2_USER | MARGIN => {
                matrix.misc = true;
                LayerType::Document
            }
            _ if layer.0 >= USER_1.0 && (layer.0 - USER_1.0) % 2 == 0 && layer.0 <= USER_1.0 + 2 * 44 => {
                matrix.misc = true;
                LayerType::Document
            }
            _ if layer.is_copper() => LayerType::Signal,
            _ => return false,
        };
        self.push_matrix_layer(layers, matrix, layer);
        true
    }

    pub(super) fn init_matrix_layer_data(&mut self) -> Matrix {
        let board = self.board;
        let stackup = synchronize_with_board(board);
        let mut layers = Vec::new();
        let mut row = 1;
        let mut added_layers = BTreeSet::new();
        self.add_comp_matrix_layer(&mut layers, &mut row, false, false);
        for item in &stackup.items {
            for _ in 0..item.sublayers.len() {
                let mut name = String::new();
                if item.layer.0 >= 0 {
                    name = board.layer_name(item.layer);
                }
                if name.is_empty() && item.item_type == StackupItemType::Dielectric {
                    name = format!("DIELECTRIC_{}", item.dielectric_layer_id);
                }
                let mut matrix = MatrixLayer::new(row, &name);
                row += 1;
                if item.item_type == StackupItemType::Dielectric {
                    matrix.dielectric_core = Some(item.type_name == KEY_CORE);
                    matrix.layer_type = LayerType::Dielectric;
                    self.push_matrix_layer(&mut layers, matrix, UNDEFINED_LAYER);
                    continue;
                }
                added_layers.insert(item.layer);
                if !self.add_matrix_layer_field(&mut layers, matrix, item.layer) {
                    row -= 1;
                }
            }
        }
        for layer in board.enabled_layers.seq() {
            if added_layers.contains(&layer) {
                continue;
            }
            let matrix = MatrixLayer::new(row, &board.layer_name(layer));
            row += 1;
            added_layers.insert(layer);
            if !self.add_matrix_layer_field(&mut layers, matrix, layer) {
                row -= 1;
            }
        }
        let has_bottom_component = self.add_drill_matrix_layer(&mut layers, &mut row);
        self.add_auxilliary_matrix_layer(&mut layers, &mut row);
        self.add_comp_matrix_layer(&mut layers, &mut row, true, has_bottom_component);
        let mut matrix = Matrix { layers };
        matrix.ensure_unique_layer_names();
        matrix
    }

    fn add_comp_matrix_layer(&mut self, layers: &mut Vec<MatrixLayer>, row: &mut u32, bottom: bool, has_bottom_component: bool) {
        let mut matrix = MatrixLayer::new(*row, "COMP_+_TOP");
        *row += 1;
        matrix.layer_type = LayerType::Component;
        if !bottom {
            self.push_matrix_layer(layers, matrix, UNDEFINED_LAYER);
        } else if has_bottom_component {
            matrix.name = gen_legal_entity_name("COMP_+_BOT");
            self.push_matrix_layer(layers, matrix, UNDEFINED_LAYER);
        }
    }

    fn add_drill_matrix_layer(&mut self, layers: &mut Vec<MatrixLayer>, row: &mut u32) -> bool {
        let board = self.board;
        self.drill_layers.clear();
        self.slot_holes.clear();
        self.drill_span_names.clear();
        let (mut has_pth_layer, mut has_npth_layer, mut has_bottom_component) = (false, false, false);
        for (index, track) in board.tracks.iter().enumerate() {
            let BoardTrack::Via(via) = track else { continue };
            has_pth_layer = true;
            let plated = DrillSpan { start: via.top_layer(), end: via.bottom_layer(), is_backdrill: false, is_non_plated: false };
            self.drill_layers.entry(plated).or_default().push(Item::Track(index));
            let mut added = BTreeSet::new();
            for drill in [&via.padstack.secondary_drill, &via.padstack.tertiary_drill] {
                if let Some(span) = backdrill_span(drill) {
                    if added.insert(span) {
                        self.drill_layers.entry(span).or_default().push(Item::Track(index));
                    }
                }
            }
        }
        for (fi, fp) in board.footprints.iter().enumerate() {
            if fp.is_flipped() {
                has_bottom_component = true;
            }
            for (pi, pad) in fp.pads.iter().enumerate() {
                if pad.attribute == PadAttrib::Pth {
                    has_pth_layer = true;
                }
                if pad.attribute == PadAttrib::Npth {
                    has_npth_layer = true;
                }
                let drill = pad.padstack.drill.size;
                let has_hole = drill.x > 0 && drill.y > 0;
                if has_hole && drill.x != drill.y {
                    self.slot_holes.entry((F_CU, B_CU)).or_default().push((fi, pi));
                } else if has_hole {
                    let span = DrillSpan { start: F_CU, end: B_CU, is_backdrill: false, is_non_plated: pad.attribute == PadAttrib::Npth };
                    self.drill_layers.entry(span).or_default().push(Item::Pad(fi, pi));
                }
            }
        }
        if has_npth_layer {
            self.drill_layers.entry(DrillSpan { start: F_CU, end: B_CU, is_backdrill: false, is_non_plated: true }).or_default();
        }
        if has_pth_layer {
            self.drill_layers.entry(DrillSpan { start: F_CU, end: B_CU, is_backdrill: false, is_non_plated: false }).or_default();
        }
        let mut backdrill_index = 1;
        let spans: Vec<DrillSpan> = self.drill_layers.keys().copied().collect();
        for span in spans {
            let name = if span.is_backdrill {
                let name = format!("drill{backdrill_index}");
                backdrill_index += 1;
                name
            } else {
                let plated = if span.is_non_plated { "non-plated" } else { "plated" };
                format!("drill_{plated}_{}-{}", board.layer_name(span.top_layer()), board.layer_name(span.bottom_layer()))
            };
            let legal = gen_legal_entity_name(&name);
            self.drill_span_names.insert(span, legal.clone());
            let mut matrix = MatrixLayer::new(*row, &legal);
            *row += 1;
            matrix.layer_type = LayerType::Drill;
            matrix.span = Some((gen_legal_entity_name(&board.layer_name(span.start)), gen_legal_entity_name(&board.layer_name(span.end))));
            matrix.backdrill = span.is_backdrill;
            self.push_matrix_layer(layers, matrix, UNDEFINED_LAYER);
        }
        has_bottom_component
    }

    pub(super) fn auxiliary_layer_name(&self, kind: AuxLayerType, first: PcbLayerId, second: PcbLayerId) -> Option<String> {
        let feature = match kind {
            AuxLayerType::Tenting => "tenting",
            AuxLayerType::Covering => "covering",
            AuxLayerType::Plugging => "plugging",
            AuxLayerType::Filling => "filling",
            AuxLayerType::Capping => "capping",
        };
        if second != UNDEFINED_LAYER {
            Some(format!("{feature}_{}-{}", self.board.layer_name(first), self.board.layer_name(second)))
        } else if is_front_layer(first) {
            Some(format!("{feature}_front"))
        } else if is_back_layer(first) {
            Some(format!("{feature}_back"))
        } else {
            None
        }
    }

    fn add_auxilliary_matrix_layer(&mut self, layers: &mut Vec<MatrixLayer>, row: &mut u32) {
        self.auxiliary_layers = auxiliary_via_layers(self.board);
        let keys: Vec<_> = self.auxiliary_layers.keys().copied().collect();
        for (kind, first, second) in keys {
            let Some(name) = self.auxiliary_layer_name(kind, first, second) else { continue };
            let mut matrix = MatrixLayer::new(*row, &name);
            *row += 1;
            matrix.layer_type = LayerType::Document;
            if second != UNDEFINED_LAYER {
                let board = self.board;
                matrix.span = Some((gen_legal_entity_name(&board.layer_name(first)), gen_legal_entity_name(&board.layer_name(second))));
                self.push_matrix_layer(layers, matrix, UNDEFINED_LAYER);
            } else {
                self.push_matrix_layer(layers, matrix, first);
            }
        }
    }
}
