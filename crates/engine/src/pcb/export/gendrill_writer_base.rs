// Port of KiCad 10.0.8 pcbnew/exporters/gendrill_writer_base.cpp and gendrill_writer_base.h (the drill map, which needs a plotter, is not ported).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::geom::stl_sort;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::{board_stackup, layer_distance};
use crate::pcb::layer::*;
use crate::pcb::pad::{PadAttrib, PadProp};
use crate::pcb::padstack::{is_front_layer, DrillProps, DrillShape, Padstack, PostMachiningMode};
use crate::pcb::setup::Stackup;
use crate::pcb::track::{BoardTrack, Via, is_copper_layer_lower_than};
use crate::pcb::trigo::{EdaAngle, ANGLE_0};
use crate::pcb::units::{IU_PER_MILS, IU_PER_MM};
use crate::plot::PlotFormat;

use super::{BoardFile, DateTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoleAttribute {
    Unknown,
    ViaThrough,
    ViaBuried,
    ViaBackdrill,
    Pad,
    PadCastellated,
    PadPressfit,
    Mechanical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ipc4761Feature {
    Filled,
    Capped,
    PluggedFront,
    PluggedBack,
    CoveredFront,
    CoveredBack,
    TentedFront,
    TentedBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleParent {
    Via(usize),
    Pad { footprint: usize, pad: usize },
}

#[derive(Debug, Clone)]
pub struct DrillTool {
    pub diameter: i32,
    pub total_count: i32,
    pub oval_count: i32,
    pub hole_not_plated: bool,
    pub hole_attribute: HoleAttribute,
    pub is_backdrill: bool,
    pub has_post_machining: bool,
    pub min_stub_length: Option<i32>,
    pub max_stub_length: Option<i32>,
}

impl DrillTool {
    fn new(diameter: i32, not_plated: bool) -> DrillTool {
        DrillTool {
            diameter,
            total_count: 0,
            oval_count: 0,
            hole_not_plated: not_plated,
            hole_attribute: HoleAttribute::Unknown,
            is_backdrill: false,
            has_post_machining: false,
            min_stub_length: None,
            max_stub_length: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HoleInfo {
    pub item_parent: HoleParent,
    pub hole_diameter: i32,
    pub tool_reference: i32,
    pub hole_size: V2,
    pub hole_orient: EdaAngle,
    pub hole_shape: i32,
    pub hole_pos: V2,
    pub hole_bottom_layer: PcbLayerId,
    pub hole_top_layer: PcbLayerId,
    pub hole_not_plated: bool,
    pub hole_attribute: HoleAttribute,
    pub hole_filled: bool,
    pub hole_capped: bool,
    pub hole_top_covered: bool,
    pub hole_bot_covered: bool,
    pub hole_top_plugged: bool,
    pub hole_bot_plugged: bool,
    pub hole_top_tented: bool,
    pub hole_bot_tented: bool,
    pub is_backdrill: bool,
    pub front_post_machining: Option<PostMachiningMode>,
    pub front_post_machining_size: i32,
    pub front_post_machining_depth: i32,
    pub front_post_machining_angle: i32,
    pub back_post_machining: Option<PostMachiningMode>,
    pub back_post_machining_size: i32,
    pub back_post_machining_depth: i32,
    pub back_post_machining_angle: i32,
    pub drill_start: PcbLayerId,
    pub drill_end: PcbLayerId,
    pub stub_length: Option<i32>,
}

impl HoleInfo {
    fn new(item_parent: HoleParent) -> HoleInfo {
        HoleInfo {
            item_parent,
            hole_diameter: 0,
            tool_reference: 0,
            hole_size: V2::default(),
            hole_orient: ANGLE_0,
            hole_shape: 0,
            hole_pos: V2::default(),
            hole_bottom_layer: B_CU,
            hole_top_layer: F_CU,
            hole_not_plated: false,
            hole_attribute: HoleAttribute::Unknown,
            hole_filled: false,
            hole_capped: false,
            hole_top_covered: false,
            hole_bot_covered: false,
            hole_top_plugged: false,
            hole_bot_plugged: false,
            hole_top_tented: false,
            hole_bot_tented: false,
            is_backdrill: false,
            front_post_machining: None,
            front_post_machining_size: 0,
            front_post_machining_depth: 0,
            front_post_machining_angle: 0,
            back_post_machining: None,
            back_post_machining_size: 0,
            back_post_machining_depth: 0,
            back_post_machining_angle: 0,
            drill_start: UNDEFINED_LAYER,
            drill_end: UNDEFINED_LAYER,
            stub_length: None,
        }
    }

    pub fn is_via(&self) -> bool {
        matches!(self.item_parent, HoleParent::Via(_))
    }
}

pub type DrillLayerPair = (PcbLayerId, PcbLayerId);

pub const THROUGH_PAIR: DrillLayerPair = (F_CU, B_CU);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrillSpan {
    pub start_layer: PcbLayerId,
    pub end_layer: PcbLayerId,
    pub is_backdrill: bool,
    pub is_non_plated_file: bool,
}

impl DrillSpan {
    pub fn new(start_layer: PcbLayerId, end_layer: PcbLayerId, is_backdrill: bool, is_non_plated_file: bool) -> DrillSpan {
        DrillSpan { start_layer, end_layer, is_backdrill, is_non_plated_file }
    }

    pub fn top_layer(&self) -> PcbLayerId {
        if is_copper_layer_lower_than(self.start_layer, self.end_layer) { self.end_layer } else { self.start_layer }
    }

    pub fn bottom_layer(&self) -> PcbLayerId {
        if is_copper_layer_lower_than(self.start_layer, self.end_layer) { self.start_layer } else { self.end_layer }
    }

    pub fn pair(&self) -> DrillLayerPair {
        (self.top_layer(), self.bottom_layer())
    }

    fn sort_key(&self) -> (PcbLayerId, PcbLayerId, bool, bool, PcbLayerId, PcbLayerId) {
        (self.top_layer(), self.bottom_layer(), !self.is_backdrill, !self.is_non_plated_file, self.start_layer, self.end_layer)
    }
}

impl PartialOrd for DrillSpan {
    fn partial_cmp(&self, other: &DrillSpan) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for DrillSpan {
    fn cmp(&self, other: &DrillSpan) -> std::cmp::Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeFile {
    PthFile,
    NpthFile,
    MixedFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZerosFmt {
    DecimalFormat,
    SuppressLeading,
    SuppressTrailing,
    KeepZeros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrillPrecision {
    pub lhs: i32,
    pub rhs: i32,
}

impl DrillPrecision {
    pub fn precision_string(&self) -> String {
        format!("{}:{}", self.lhs, self.rhs)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolSummary {
    Plated,
    Unplated,
    Backdrill,
}

fn side_flag(front: Option<bool>, back: Option<bool>, side: PcbLayerId) -> bool {
    if is_front_layer(side) {
        front.unwrap_or(false)
    } else if side.is_back() {
        back.unwrap_or(false)
    } else {
        false
    }
}

pub fn is_tented(padstack: &Padstack, side: PcbLayerId) -> bool {
    side_flag(padstack.front_mask, padstack.back_mask, side)
}

pub fn is_covered(padstack: &Padstack, side: PcbLayerId) -> bool {
    side_flag(padstack.front_covering, padstack.back_covering, side)
}

pub fn is_plugged(padstack: &Padstack, side: PcbLayerId) -> bool {
    side_flag(padstack.front_plugging, padstack.back_plugging, side)
}

pub fn diameter_in_inches(ius: f64) -> f64 {
    ius * 0.001 / IU_PER_MILS
}

pub fn diameter_in_mm(ius: f64) -> f64 {
    ius / IU_PER_MM
}

pub struct GendrillWriterBase<'a> {
    pub pcb: &'a Board,
    pub board_file: BoardFile,
    pub drill_file_extension: String,
    pub units_metric: bool,
    pub zero_format: ZerosFmt,
    pub precision: DrillPrecision,
    pub conversion_units: f64,
    pub offset: V2,
    pub merge_pth_npth: bool,
    pub map_file_fmt: PlotFormat,
    pub hole_list_buffer: Vec<HoleInfo>,
    pub tool_list_buffer: Vec<DrillTool>,
    stackup: Stackup,
}

impl<'a> GendrillWriterBase<'a> {
    pub fn new(pcb: &'a Board, board_file: BoardFile) -> GendrillWriterBase<'a> {
        GendrillWriterBase {
            pcb,
            board_file,
            drill_file_extension: String::new(),
            units_metric: true,
            zero_format: ZerosFmt::DecimalFormat,
            precision: DrillPrecision { lhs: 2, rhs: 4 },
            conversion_units: 1.0,
            offset: V2::default(),
            merge_pth_npth: false,
            map_file_fmt: PlotFormat::Pdf,
            hole_list_buffer: Vec::new(),
            tool_list_buffer: Vec::new(),
            stackup: board_stackup(pcb),
        }
    }

    pub fn holes_count(&self) -> usize {
        self.hole_list_buffer.len()
    }

    pub fn via(&self, index: usize) -> &Via {
        match &self.pcb.tracks[index] {
            BoardTrack::Via(via) => via,
            BoardTrack::Track(_) => unreachable!("a via hole names a via"),
        }
    }

    pub fn build_holes_list(&mut self, span: &DrillSpan, generate_npth_list: bool) {
        self.hole_list_buffer.clear();
        self.tool_list_buffer.clear();
        let pcb = self.pcb;
        let compute_stub_length = |start: PcbLayerId, end: PcbLayerId| -> Option<i32> {
            if start == UNDEFINED_LAYER || end == UNDEFINED_LAYER {
                return None;
            }
            Some(layer_distance(&self.stackup, start, end))
        };
        let mut holes = Vec::new();
        if !generate_npth_list {
            for (index, track) in pcb.tracks.iter().enumerate() {
                let BoardTrack::Via(via) = track else { continue };
                let padstack = &via.padstack;
                if span.is_backdrill {
                    let mut try_emit_backdrill = |drill: &DrillProps| {
                        if drill.start == UNDEFINED_LAYER || drill.end == UNDEFINED_LAYER {
                            return;
                        }
                        let drill_span = DrillSpan::new(drill.start, drill.end, true, false);
                        if drill_span.pair() != span.pair() {
                            return;
                        }
                        if drill.start != span.start_layer || drill.end != span.end_layer {
                            return;
                        }
                        if drill.size.x <= 0 && drill.size.y <= 0 {
                            return;
                        }
                        let mut hole = HoleInfo::new(HoleParent::Via(index));
                        hole.hole_attribute = HoleAttribute::ViaBackdrill;
                        hole.tool_reference = -1;
                        hole.hole_not_plated = true;
                        hole.hole_pos = via.pos;
                        hole.hole_top_layer = span.top_layer();
                        hole.hole_bottom_layer = span.bottom_layer();
                        let mut diameter = drill.size.x;
                        if drill.size.y > 0 {
                            diameter = if diameter > 0 { diameter.min(drill.size.y) } else { drill.size.y };
                        }
                        hole.hole_diameter = diameter;
                        hole.hole_size = drill.size;
                        if drill.shape != DrillShape::Circle && drill.size.x != drill.size.y {
                            hole.hole_shape = 1;
                        }
                        hole.hole_filled = drill.is_filled.unwrap_or(false);
                        hole.hole_capped = drill.is_capped.unwrap_or(false);
                        hole.hole_top_covered = is_covered(padstack, hole.hole_top_layer);
                        hole.hole_bot_covered = is_covered(padstack, hole.hole_bottom_layer);
                        hole.hole_top_plugged = is_plugged(padstack, hole.hole_top_layer);
                        hole.hole_bot_plugged = is_plugged(padstack, hole.hole_bottom_layer);
                        hole.hole_top_tented = is_tented(padstack, hole.hole_top_layer);
                        hole.hole_bot_tented = is_tented(padstack, hole.hole_bottom_layer);
                        hole.is_backdrill = true;
                        hole.drill_start = drill.start;
                        hole.drill_end = drill.end;
                        hole.stub_length = compute_stub_length(drill.start, drill.end);
                        holes.push(hole);
                    };
                    try_emit_backdrill(&padstack.secondary_drill);
                    try_emit_backdrill(&padstack.tertiary_drill);
                    continue;
                }
                let hole_sz = via.drill_value(&self.pcb.legacy, self.pcb.net_name(via.net));
                if hole_sz == 0 {
                    continue;
                }
                let (top_layer, bottom_layer) = via.layer_pair();
                if (top_layer, bottom_layer) != span.pair() && (bottom_layer, top_layer) != span.pair() {
                    continue;
                }
                let mut hole = HoleInfo::new(HoleParent::Via(index));
                hole.hole_attribute = if span.pair() == THROUGH_PAIR { HoleAttribute::ViaThrough } else { HoleAttribute::ViaBuried };
                hole.tool_reference = -1;
                hole.hole_diameter = hole_sz;
                hole.hole_size = V2 { x: hole_sz, y: hole_sz };
                hole.hole_pos = via.pos;
                hole.hole_top_layer = top_layer;
                hole.hole_bottom_layer = bottom_layer;
                hole.hole_filled = padstack.drill.is_filled.unwrap_or(false);
                hole.hole_capped = padstack.drill.is_capped.unwrap_or(false);
                hole.hole_top_covered = is_covered(padstack, top_layer);
                hole.hole_bot_covered = is_covered(padstack, bottom_layer);
                hole.hole_top_plugged = is_plugged(padstack, top_layer);
                hole.hole_bot_plugged = is_plugged(padstack, bottom_layer);
                hole.hole_top_tented = is_tented(padstack, top_layer);
                hole.hole_bot_tented = is_tented(padstack, bottom_layer);
                let (front, back) = (&padstack.front_post_machining, &padstack.back_post_machining);
                hole.front_post_machining = front.mode;
                hole.front_post_machining_size = front.size;
                hole.front_post_machining_depth = front.depth;
                hole.front_post_machining_angle = front.angle;
                hole.back_post_machining = back.mode;
                hole.back_post_machining_size = back.size;
                hole.back_post_machining_depth = back.depth;
                hole.back_post_machining_angle = back.angle;
                hole.drill_start = padstack.drill.start;
                hole.drill_end = bottom_layer;
                holes.push(hole);
            }
        }
        if !span.is_backdrill && span.pair() == THROUGH_PAIR {
            for (fp_index, footprint) in pcb.footprints.iter().enumerate() {
                for (pad_index, pad) in footprint.pads.iter().enumerate() {
                    if !self.merge_pth_npth {
                        if !generate_npth_list && pad.attribute == PadAttrib::Npth {
                            continue;
                        }
                        if generate_npth_list && pad.attribute != PadAttrib::Npth {
                            continue;
                        }
                    }
                    let drill = &pad.padstack.drill;
                    if drill.size.x == 0 {
                        continue;
                    }
                    let mut hole = HoleInfo::new(HoleParent::Pad { footprint: fp_index, pad: pad_index });
                    hole.hole_not_plated = pad.attribute == PadAttrib::Npth;
                    hole.hole_attribute = if hole.hole_not_plated {
                        HoleAttribute::Mechanical
                    } else if pad.property == PadProp::Castellated {
                        HoleAttribute::PadCastellated
                    } else if pad.property == PadProp::Pressfit {
                        HoleAttribute::PadPressfit
                    } else {
                        HoleAttribute::Pad
                    };
                    hole.tool_reference = -1;
                    hole.hole_orient = pad.padstack.orientation;
                    hole.hole_diameter = drill.size.x.min(drill.size.y);
                    if drill.shape != DrillShape::Circle && drill.size.x != drill.size.y {
                        hole.hole_shape = 1;
                    }
                    hole.hole_size = drill.size;
                    hole.hole_pos = pad.pos;
                    hole.hole_bottom_layer = B_CU;
                    hole.hole_top_layer = F_CU;
                    holes.push(hole);
                }
            }
        }
        stl_sort::sort_by(&mut holes, cmp_hole_sorting);
        self.hole_list_buffer = holes;
        self.build_tool_list();
    }

    fn build_tool_list(&mut self) {
        let mut last_hole = -1;
        let mut last_notplated_opt = false;
        let mut last_attribute = HoleAttribute::Unknown;
        let mut new_tool = DrillTool::new(0, false);
        for hole in &mut self.hole_list_buffer {
            if hole.hole_diameter != last_hole || hole.hole_not_plated != last_notplated_opt || hole.hole_attribute != last_attribute {
                new_tool.diameter = hole.hole_diameter;
                new_tool.hole_not_plated = hole.hole_not_plated;
                new_tool.hole_attribute = hole.hole_attribute;
                self.tool_list_buffer.push(new_tool.clone());
                last_hole = new_tool.diameter;
                last_notplated_opt = new_tool.hole_not_plated;
                last_attribute = new_tool.hole_attribute;
            }
            let jj = self.tool_list_buffer.len();
            if jj == 0 {
                continue;
            }
            hole.tool_reference = jj as i32;
            let tool = self.tool_list_buffer.last_mut().expect("a tool was pushed");
            tool.total_count += 1;
            if hole.hole_shape != 0 {
                tool.oval_count += 1;
            }
            if hole.is_backdrill {
                tool.is_backdrill = true;
                if let Some(stub) = hole.stub_length {
                    if tool.min_stub_length.is_none_or(|min| stub < min) {
                        tool.min_stub_length = Some(stub);
                    }
                    if tool.max_stub_length.is_none_or(|max| stub > max) {
                        tool.max_stub_length = Some(stub);
                    }
                }
            }
            if hole.front_post_machining.is_some() || hole.back_post_machining.is_some() || hole.is_backdrill {
                tool.has_post_machining = true;
            }
        }
    }

    pub fn get_unique_layer_pairs(&self) -> Vec<DrillSpan> {
        let mut unique = BTreeSet::new();
        for track in &self.pcb.tracks {
            let BoardTrack::Via(via) = track else { continue };
            let (top_layer, bottom_layer) = via.layer_pair();
            if (top_layer, bottom_layer) != THROUGH_PAIR {
                unique.insert(DrillSpan::new(top_layer, bottom_layer, false, false));
            }
            for drill in [&via.padstack.secondary_drill, &via.padstack.tertiary_drill] {
                if drill.start == UNDEFINED_LAYER || drill.end == UNDEFINED_LAYER {
                    continue;
                }
                if drill.size.x <= 0 && drill.size.y <= 0 {
                    continue;
                }
                unique.insert(DrillSpan::new(drill.start, drill.end, true, false));
            }
        }
        let mut spans = vec![DrillSpan::new(F_CU, B_CU, false, false)];
        spans.extend(unique.into_iter().filter(|span| span.is_backdrill || span.pair() != THROUGH_PAIR));
        spans
    }

    pub fn layer_name(&self, layer: PcbLayerId) -> String {
        match layer {
            F_CU => "front".to_string(),
            B_CU => "back".to_string(),
            _ => format!("in{}", (layer.0 - B_CU.0) / 2),
        }
    }

    pub fn layer_pair_name(&self, pair: DrillLayerPair) -> String {
        format!("{}-{}", self.layer_name(pair.0), self.layer_name(pair.1))
    }

    fn cu_ui_order(&self) -> Vec<PcbLayerId> {
        Lset::all_cu_mask(self.pcb.copper_layer_count).cu_stack()
    }

    pub fn base_drill_file_name(&self, span: &DrillSpan, npth: bool, merge_pth_npth: bool) -> String {
        let layer_index = |layer: PcbLayerId| -> usize {
            let order = self.cu_ui_order();
            order.iter().position(|l| *l == layer).map_or(order.len() + 1, |index| index + 1)
        };
        let extend = if span.is_backdrill {
            format!("_Backdrills_Drill_{}_{}", layer_index(span.start_layer), layer_index(span.end_layer))
        } else if npth {
            "-NPTH".to_string()
        } else if span.pair() == THROUGH_PAIR {
            if merge_pth_npth { String::new() } else { "-PTH".to_string() }
        } else {
            format!("-{}", self.layer_pair_name(span.pair()))
        };
        format!("{}{extend}.{}", self.board_file.name(), self.drill_file_extension)
    }

    pub fn get_protection_file_name(&self, span: &DrillSpan, feature: Ipc4761Feature) -> String {
        let pair = span.pair();
        let extend = match feature {
            Ipc4761Feature::Filled => format!("-filling-{}", self.layer_pair_name(pair)),
            Ipc4761Feature::Capped => format!("-capping-{}", self.layer_pair_name(pair)),
            Ipc4761Feature::CoveredBack => format!("-covering-{}", self.layer_name(pair.1)),
            Ipc4761Feature::CoveredFront => format!("-covering-{}", self.layer_name(pair.0)),
            Ipc4761Feature::PluggedBack => format!("-plugging-{}", self.layer_name(pair.1)),
            Ipc4761Feature::PluggedFront => format!("-plugging-{}", self.layer_name(pair.0)),
            Ipc4761Feature::TentedBack => format!("-tenting-{}", self.layer_name(pair.1)),
            Ipc4761Feature::TentedFront => format!("-tenting-{}", self.layer_name(pair.0)),
        };
        format!("{}{extend}.{}", self.board_file.name(), self.drill_file_extension)
    }

    pub fn build_file_function_attribute_string(&self, span: &DrillSpan, hole_type: TypeFile, compat_nc_drill: bool) -> String {
        let mut text = if compat_nc_drill { "; #@! ".to_string() } else { "%".to_string() };
        text.push_str("TF.FileFunction,");
        if span.is_backdrill || hole_type == TypeFile::NpthFile {
            text.push_str("NonPlated,");
        } else if hole_type == TypeFile::MixedFile {
            text.push_str("MixedPlating,");
        } else {
            text.push_str("Plated,");
        }
        let count = self.pcb.copper_layer_count;
        let number = |layer: PcbLayerId| -> i32 {
            match layer {
                F_CU => 1,
                B_CU => count,
                _ => (layer.0 - B_CU.0) / 2 + 1,
            }
        };
        let (mut layer1, mut layer2) = (number(span.pair().0), number(span.pair().1));
        if layer1 > layer2 {
            std::mem::swap(&mut layer1, &mut layer2);
        }
        let _ = write!(text, "{layer1},{layer2}");
        let (toplayer, bottomlayer) = (1, count);
        if span.is_backdrill {
            text.push_str(",Blind");
        } else if hole_type == TypeFile::NpthFile {
            text.push_str(",NPTH");
        } else if hole_type == TypeFile::MixedFile {
        } else if layer1 == toplayer && layer2 == bottomlayer {
            text.push_str(",PTH");
        } else if layer1 == toplayer || layer2 == bottomlayer {
            text.push_str(",Blind");
        } else {
            text.push_str(",Buried");
        }
        if compat_nc_drill {
            return text;
        }
        let has_oblong = self.hole_list_buffer.iter().any(|hole| hole.hole_shape != 0);
        let has_drill = self.hole_list_buffer.iter().any(|hole| hole.hole_shape == 0);
        if has_oblong && has_drill {
            text.push_str(",Mixed");
        } else if has_drill {
            text.push_str(",Drill");
        } else if has_oblong {
            text.push_str(",Rout");
        }
        text.push_str("*%");
        text
    }

    pub fn gen_drill_report(&mut self, drill_file_name: &dyn Fn(&Self, &DrillSpan, bool, bool) -> String) -> String {
        const SEPARATOR: &str = "    =============================================================\n";
        let mut out = String::new();
        let hole_sets = self.get_unique_layer_pairs();
        let _ = writeln!(out, "Drill report for {}", self.board_file.full_name());
        let _ = write!(out, "Created on {}\n\n", DateTime::now().iso8601());
        out.push_str("Copper Layer Stackup:\n");
        out.push_str(SEPARATOR);
        for (index, layer) in self.cu_ui_order().into_iter().enumerate() {
            let _ = writeln!(out, "    L{:<2}:  {:<25} {}", index + 1, self.pcb.layer_name(layer), self.layer_name(layer));
        }
        out.push_str("\n\n");
        let merge = self.merge_pth_npth;
        for span in &hole_sets {
            self.build_holes_list(span, false);
            let _ = writeln!(out, "Drill file '{}' contains", drill_file_name(self, span, false, merge));
            if span.pair() == THROUGH_PAIR && !span.is_backdrill {
                out.push_str("    plated through holes:\n");
                out.push_str(SEPARATOR);
                let total = self.print_tool_summary(&mut out, ToolSummary::Plated);
                let _ = writeln!(out, "    Total plated holes count {total}");
            } else if span.is_backdrill {
                let _ = writeln!(out, "    backdrill span: '{}' to '{}':", self.pcb.layer_name(span.start_layer), self.pcb.layer_name(span.end_layer));
                out.push_str(SEPARATOR);
                let total = self.print_tool_summary(&mut out, ToolSummary::Backdrill);
                let _ = writeln!(out, "    Total backdrilled holes count {total}");
            } else {
                let kind = if span.pair().0 == F_CU || span.pair().1 == B_CU { "blind" } else { "buried" };
                let _ = writeln!(
                    out,
                    "    holes connecting layer pair: '{} and {}' ({kind} vias):",
                    self.pcb.layer_name(span.pair().0),
                    self.pcb.layer_name(span.pair().1)
                );
                out.push_str(SEPARATOR);
                let total = self.print_tool_summary(&mut out, ToolSummary::Plated);
                let _ = writeln!(out, "    Total plated holes count {total}");
            }
            out.push_str("\n\n");
        }
        let build_npth_list = !merge;
        let npth_span = DrillSpan::new(F_CU, B_CU, false, build_npth_list);
        self.build_holes_list(&npth_span, build_npth_list);
        if merge {
            out.push_str("Not plated through holes are merged with plated holes\n");
        } else {
            let _ = writeln!(out, "Drill file '{}' contains", drill_file_name(self, &npth_span, true, merge));
        }
        out.push_str("    unplated through holes:\n");
        out.push_str(SEPARATOR);
        let total = self.print_tool_summary(&mut out, ToolSummary::Unplated);
        let _ = writeln!(out, "    Total unplated holes count {total}");
        out
    }

    fn print_tool_summary(&self, out: &mut String, summary: ToolSummary) -> i32 {
        let mut total_hole_count = 0;
        for (index, tool) in self.tool_list_buffer.iter().enumerate() {
            let bucket = if tool.is_backdrill {
                ToolSummary::Backdrill
            } else if tool.hole_not_plated {
                ToolSummary::Unplated
            } else {
                ToolSummary::Plated
            };
            if bucket != summary {
                continue;
            }
            let diameter = f64::from(tool.diameter);
            let _ = write!(out, "    T{}  {:.3}mm  {:.4}\"  ", index + 1, diameter_in_mm(diameter), diameter_in_inches(diameter));
            if tool.total_count == 1 && tool.oval_count == 0 {
                out.push_str("(1 hole");
            } else if tool.total_count == 1 {
                out.push_str("(1 hole)  (with 1 slot");
            } else if tool.oval_count == 0 {
                let _ = write!(out, "({} holes)", tool.total_count);
            } else if tool.oval_count == 1 {
                let _ = write!(out, "({} holes)  (with 1 slot", tool.total_count);
            } else {
                let _ = write!(out, "({} holes)  (with {} slots", tool.total_count, tool.oval_count);
            }
            if tool.hole_attribute == HoleAttribute::PadCastellated {
                out.push_str(", castellated");
            }
            if tool.hole_attribute == HoleAttribute::PadPressfit {
                out.push_str(", press-fit");
            }
            out.push_str(")\n");
            total_hole_count += tool.total_count;
        }
        out.push('\n');
        total_hole_count
    }
}

fn cmp_hole_sorting(a: &HoleInfo, b: &HoleInfo) -> bool {
    if a.hole_not_plated != b.hole_not_plated {
        return b.hole_not_plated;
    }
    if a.hole_diameter != b.hole_diameter {
        return a.hole_diameter < b.hole_diameter;
    }
    if a.hole_attribute != b.hole_attribute {
        return a.hole_attribute < b.hole_attribute;
    }
    if a.hole_pos.x != b.hole_pos.x {
        return a.hole_pos.x < b.hole_pos.x;
    }
    a.hole_pos.y < b.hole_pos.y
}
