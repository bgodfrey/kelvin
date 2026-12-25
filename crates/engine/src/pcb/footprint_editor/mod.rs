// Port of KiCad 10.0.8 pcbnew/footprint_editor_settings.cpp (the design settings that the footprint editor uses),
// FOOTPRINT_EDIT_FRAME::updateEnabledLayers (pcbnew/footprint_edit_frame.cpp), PCB_BASE_FRAME::CreateNewFootprint
// (pcbnew/footprint_libraries_utils.cpp), FOOTPRINT::GetNextPadNumber (pcbnew/footprint.cpp),
// BOARD_DESIGN_SETTINGS::GetLayerClass and SetDefaultMasterPad (pcbnew/board_design_settings.cpp), and
// PAD::ImportSettingsFrom (pcbnew/pad.cpp).

pub mod checker;
pub mod pad_numbering;

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::settings::footprint_editor_settings::{FootprintEditorSettings, new_footprint_editor_settings};

use super::board::Board;
use super::footprint::{Footprint, LibId, StackupMode};
use super::item::Drawing;
use super::layer::{
    B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU,
    F_FAB, F_MASK, F_PASTE, F_SILKS, IN1_CU, Lset, MARGIN, PcbLayerId, USER_1,
};
use super::pad::{Pad, PadAttrib};
use super::padstack::{DrillShape, PadShape};
use super::text::{FieldId, Text};
use super::trigo::ANGLE_90;
use super::units::mm_to_iu;

pub const LAYER_CLASS_SILK: usize = 0;
pub const LAYER_CLASS_COPPER: usize = 1;
pub const LAYER_CLASS_EDGES: usize = 2;
pub const LAYER_CLASS_COURTYARD: usize = 3;
pub const LAYER_CLASS_FAB: usize = 4;
pub const LAYER_CLASS_OTHERS: usize = 5;

pub fn layer_class(layer: PcbLayerId) -> usize {
    if layer == F_SILKS || layer == B_SILKS {
        LAYER_CLASS_SILK
    } else if layer.is_copper() {
        LAYER_CLASS_COPPER
    } else if layer == EDGE_CUTS {
        LAYER_CLASS_EDGES
    } else if layer == F_CRTYD || layer == B_CRTYD {
        LAYER_CLASS_COURTYARD
    } else if layer == F_FAB || layer == B_FAB {
        LAYER_CLASS_FAB
    } else {
        LAYER_CLASS_OTHERS
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DefaultTextItem {
    pub text: String,
    pub visible: bool,
    pub layer: PcbLayerId,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorDesignSettings {
    pub line_thickness: [i32; 6],
    pub text_size: [V2; 6],
    pub text_thickness: [i32; 6],
    pub text_italic: [bool; 6],
    pub text_upright: [bool; 6],
    pub default_text_items: Vec<DefaultTextItem>,
    pub user_layer_count: i32,
    pub user_layer_names: BTreeMap<String, String>,
}

impl EditorDesignSettings {
    pub fn defaults() -> EditorDesignSettings {
        EditorDesignSettings::from_settings(&new_footprint_editor_settings().values)
    }

    pub fn from_settings(s: &FootprintEditorSettings) -> EditorDesignSettings {
        let constructor_size = V2::new(mm_to_iu(1.0), mm_to_iu(1.0));
        let size = |h: i32, v: i32| V2::new(h, v);
        let default_text_items = s
            .design_settings_default_footprint_text_items
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let entry = item.as_array()?;
                        let text = entry.first()?.as_str()?.to_string();
                        let visible = entry.get(1).and_then(|value| value.as_bool()).unwrap_or(true);
                        let layer = entry.get(2).and_then(|value| value.as_str()).and_then(PcbLayerId::name_to_layer).unwrap_or(F_FAB);
                        Some(DefaultTextItem { text, visible, layer })
                    })
                    .collect()
            })
            .unwrap_or_default();
        EditorDesignSettings {
            line_thickness: [
                s.design_settings_silk_line_width,
                s.design_settings_copper_line_width,
                s.design_settings_edge_line_width,
                s.design_settings_courtyard_line_width,
                s.design_settings_fab_line_width,
                s.design_settings_others_line_width,
            ],
            text_size: [
                size(s.design_settings_silk_text_size_h, s.design_settings_silk_text_size_v),
                size(s.design_settings_copper_text_size_h, s.design_settings_copper_text_size_v),
                constructor_size,
                constructor_size,
                size(s.design_settings_fab_text_size_h, s.design_settings_fab_text_size_v),
                size(s.design_settings_others_text_size_h, s.design_settings_others_text_size_v),
            ],
            text_thickness: [
                s.design_settings_silk_text_thickness,
                s.design_settings_copper_text_thickness,
                mm_to_iu(0.15),
                mm_to_iu(0.15),
                s.design_settings_fab_text_thickness,
                s.design_settings_others_text_thickness,
            ],
            text_italic: [
                s.design_settings_silk_text_italic,
                s.design_settings_copper_text_italic,
                false,
                false,
                s.design_settings_fab_text_italic,
                s.design_settings_others_text_italic,
            ],
            text_upright: [false; 6],
            default_text_items,
            user_layer_count: s.design_settings_user_layer_count,
            user_layer_names: s.design_settings_default_footprint_layer_names.clone(),
        }
    }

    pub fn line_thickness(&self, layer: PcbLayerId) -> i32 {
        self.line_thickness[layer_class(layer)]
    }

    pub fn text_size(&self, layer: PcbLayerId) -> V2 {
        self.text_size[layer_class(layer)]
    }

    pub fn text_thickness(&self, layer: PcbLayerId) -> i32 {
        self.text_thickness[layer_class(layer)]
    }

    pub fn text_italic(&self, layer: PcbLayerId) -> bool {
        self.text_italic[layer_class(layer)]
    }

    pub fn text_upright(&self, layer: PcbLayerId) -> bool {
        self.text_upright[layer_class(layer)]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorState {
    pub settings: EditorDesignSettings,
    pub pad_master: Pad,
}

impl Default for EditorState {
    fn default() -> EditorState {
        EditorState { settings: EditorDesignSettings::defaults(), pad_master: default_master_pad() }
    }
}

pub fn tech_and_user_layers() -> Lset {
    Lset::of(&[
        B_SILKS, B_MASK, B_ADHES, B_PASTE, B_CRTYD, B_FAB, F_SILKS, F_MASK, F_ADHES, F_PASTE, F_CRTYD, F_FAB, DWGS_USER, CMTS_USER, ECO1_USER,
        ECO2_USER, EDGE_CUTS, MARGIN,
    ])
}

pub fn user_defined_layers(count: i32) -> Lset {
    let mut set = Lset::EMPTY;
    for index in 0..count.max(0) {
        let layer = PcbLayerId(USER_1.0 + 2 * index);
        if Lset::user_defined_layers().contains(layer) {
            set.set(layer);
        }
    }
    set
}

pub fn holder_board(footprint: &Footprint, original: Option<&Footprint>, settings: &EditorDesignSettings) -> Board {
    let mut board = Board::default();
    let mut enabled = tech_and_user_layers();
    let copper = footprint.stackup_layers.and(Lset::all_cu());
    board.copper_layer_count = copper.count() as i32;
    match footprint.stackup_mode {
        StackupMode::ExpandInnerLayers => {
            enabled = enabled.or(Lset::of(&[F_CU, IN1_CU, B_CU]));
            board.layers[IN1_CU.0 as usize].user_name = "Inner layers".to_string();
        }
        StackupMode::CustomLayers => board.layers[IN1_CU.0 as usize].user_name.clear(),
    }
    enabled = enabled.or(footprint.stackup_layers);
    if let Some(original) = original {
        for layers in child_layers(original) {
            enabled = enabled.or(layers.and(Lset::user_defined_layers()));
        }
    }
    enabled = enabled.or(user_defined_layers(settings.user_layer_count));
    for layer in Lset::user_defined_layers().ui_order() {
        if let Some(name) = settings.user_layer_names.get(&layer.name()) {
            enabled = enabled.or(Lset::of(&[layer]));
            board.layers[layer.0 as usize].user_name = name.clone();
        }
    }
    board.enabled_layers = enabled;
    board.footprints.push(footprint.clone().into());
    board
}

fn child_layers(footprint: &Footprint) -> Vec<Lset> {
    let fields = footprint.fields.iter().map(|field| Lset::of(&[field.text.layer]));
    let pads = footprint.pads.iter().map(|pad| pad.padstack.layer_set);
    let drawings = footprint.drawings.iter().map(|drawing| drawing.layer_set());
    let zones = footprint.zones.iter().map(|zone| zone.layers);
    let points = footprint.points.iter().map(|point| Lset::of(&[point.layer]));
    fields.chain(pads).chain(drawings).chain(zones).chain(points).collect()
}

pub fn create_new_footprint(name: &str, attributes: i32, settings: &EditorDesignSettings) -> Footprint {
    let mut footprint = Footprint::new();
    footprint.fpid = LibId { library: String::new(), item: name.to_string() };
    footprint.attributes = attributes;
    let items = &settings.default_text_items;
    let reference = footprint.fields.iter().position(|field| field.id == FieldId::Reference).expect("mandatory fields exist");
    let value = footprint.fields.iter().position(|field| field.id == FieldId::Value).expect("mandatory fields exist");
    let mut y = 0;
    for (index, field) in [(0, reference), (1, value)] {
        let text = &mut footprint.fields[field].text;
        if let Some(item) = items.get(index) {
            text.base.text = item.text.clone();
            text.base.visible = item.visible;
            text.layer = item.layer;
        }
        let height = settings.text_size(text.layer).y;
        y += if index == 0 { -height / 2 } else { height / 2 };
        text.base.pos = V2::new(0, y);
        y += height;
    }
    for item in items.iter().skip(2) {
        let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
        text.base.text = item.text.clone();
        text.layer = item.layer;
        let height = settings.text_size(item.layer).y;
        y += height / 2;
        text.base.pos = V2::new(0, y);
        y += height;
        footprint.drawings.push(Drawing::Text(Box::new(text)));
    }
    if footprint.reference().is_empty() {
        footprint.fields[reference].text.base.text = name.to_string();
    }
    if footprint.value().is_empty() {
        footprint.fields[value].text.base.text = name.to_string();
    }
    let style = |text: &mut Text| {
        text.base.stroke_width = settings.text_thickness(text.layer);
        text.base.size = settings.text_size(text.layer);
        text.base.italic = settings.text_italic(text.layer);
        text.base.keep_upright = settings.text_upright(text.layer);
    };
    for field in &mut footprint.fields {
        style(&mut field.text);
    }
    for drawing in &mut footprint.drawings {
        if let Drawing::Text(text) = drawing {
            style(text);
        }
    }
    footprint
}

pub fn next_pad_number(footprint: &Footprint, last_pad_number: &str) -> String {
    let used: BTreeSet<&str> = footprint.pads.iter().map(|pad| pad.number.as_str()).collect();
    let prefix = crate::sch::connectivity::design::ref_des_prefix(last_pad_number);
    let mut number = trailing_int(last_pad_number);
    while used.contains(format!("{prefix}{number}").as_str()) {
        number += 1;
    }
    format!("{prefix}{number}")
}

pub fn trailing_int(text: &str) -> i32 {
    let (mut number, mut base) = (0i32, 1i32);
    for chr in text.chars().rev() {
        let Some(digit) = chr.to_digit(10).filter(|_| chr.is_ascii_digit()) else { break };
        number = number.wrapping_add((digit as i32).wrapping_mul(base));
        base = base.wrapping_mul(10);
    }
    number
}

pub fn default_master_pad() -> Pad {
    let mut pad = Pad::new(V2::default(), 2);
    let size = V2::new(mm_to_iu(2.54), mm_to_iu(1.27));
    let shape = &mut pad.padstack.copper_layer_mut(F_CU).shape;
    shape.size = size;
    shape.shape = PadShape::RoundRect;
    shape.round_rect_radius_ratio = (f64::from(mm_to_iu(1.27 * 0.15)) / f64::from(size.x.min(size.y))).clamp(0.0, 0.5);
    pad.padstack.drill.shape = DrillShape::Circle;
    pad.padstack.drill.size = V2::new(mm_to_iu(0.8), 0);
    pad.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
    pad.zone_layer_overrides.clear();
    pad
}

pub fn import_settings_from(pad: &mut Pad, master: &Pad) {
    let position = pad.pos;
    let (number, uuid, net) = (std::mem::take(&mut pad.number), pad.uuid, pad.net);
    pad.padstack = master.padstack.clone();
    pad.padstack.layer_set = master.padstack.layer_set;
    pad.set_attribute(master.attribute);
    pad.padstack.layer_set = master.padstack.layer_set;
    pad.property = master.property;
    pad.number = number;
    if !pad.can_have_number() {
        pad.number.clear();
    }
    pad.set_orientation(master.padstack.orientation);
    for layer in pad.padstack.unique_layers() {
        if master.shape(layer) == PadShape::Circle {
            let size = pad.size(layer);
            pad.padstack.set_size(V2::new(size.x, size.x), layer);
        }
    }
    if matches!(master.attribute, PadAttrib::Smd | PadAttrib::Conn) {
        pad.padstack.drill.size = V2::default();
    }
    pad.teardrop = master.teardrop.clone();
    pad.pos = position;
    pad.uuid = uuid;
    pad.net = net;
}
