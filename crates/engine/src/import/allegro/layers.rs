// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: the class:subclass tables, layerInfoDisplayName,
// layerIsZone and ALLEGRO::LAYER_MAPPER, with the default layer mapping handler of PCB_IO_ALLEGRO.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::geom::stl_unordered_map::{fnv1a_append_bytes, StlUnorderedMap};
use crate::import::common::board::set_layer_name;
use crate::import::common::layer_mapping::{all_layers_mask, InputLayerDesc, LayerMapping};
use crate::pcb::board::Board;
use crate::pcb::layer::*;

use super::block_types::{Block, Data, LayerList, LayerNames};
use super::structs::{layer_class as class, subclass as sub, LayerInfo};

const MAX_USER_DEFINED_LAYERS: i32 = 45;

fn hash_class(code: &u8) -> u64 {
    fnv1a_append_bytes(14695981039346656037, &[*code])
}

const LAYER_KI_MAP: [(u8, u8, PcbLayerId); 23] = [
    (class::BOARD_GEOMETRY, sub::BGEOM_OUTLINE, EDGE_CUTS),
    (class::BOARD_GEOMETRY, sub::BGEOM_DESIGN_OUTLINE, EDGE_CUTS),
    (class::BOARD_GEOMETRY, sub::BGEOM_SILKSCREEN_TOP, F_SILKS),
    (class::BOARD_GEOMETRY, sub::BGEOM_SILKSCREEN_BOTTOM, B_SILKS),
    (class::BOARD_GEOMETRY, sub::BGEOM_SOLDERMASK_TOP, F_MASK),
    (class::BOARD_GEOMETRY, sub::BGEOM_SOLDERMASK_BOTTOM, B_MASK),
    (class::COMPONENT_VALUE, sub::ASSEMBLY_BOTTOM, B_FAB),
    (class::COMPONENT_VALUE, sub::ASSEMBLY_TOP, F_FAB),
    (class::DEVICE_TYPE, sub::ASSEMBLY_BOTTOM, B_FAB),
    (class::DEVICE_TYPE, sub::ASSEMBLY_TOP, F_FAB),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_SILKSCREEN_BOTTOM, B_SILKS),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_SILKSCREEN_TOP, F_SILKS),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_ASSEMBLY_BOTTOM, B_FAB),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_ASSEMBLY_TOP, F_FAB),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_PLACE_BOUND_BOTTOM, B_CRTYD),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_PLACE_BOUND_TOP, F_CRTYD),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_PASTEMASK_BOTTOM, B_PASTE),
    (class::PACKAGE_GEOMETRY, sub::PGEOM_PASTEMASK_TOP, F_PASTE),
    (class::REF_DES, sub::SILKSCREEN_BOTTOM, B_SILKS),
    (class::REF_DES, sub::SILKSCREEN_TOP, F_SILKS),
    (class::REF_DES, sub::ASSEMBLY_BOTTOM, B_FAB),
    (class::REF_DES, sub::ASSEMBLY_TOP, F_FAB),
    (class::MANUFACTURING, sub::MFR_AUTOSILK_BOTTOM, B_SILKS),
];

fn static_layer(info: LayerInfo) -> Option<PcbLayerId> {
    if info.class == class::MANUFACTURING && info.subclass == sub::MFR_AUTOSILK_TOP {
        return Some(F_SILKS);
    }
    LAYER_KI_MAP.iter().find(|(c, s, _)| *c == info.class && *s == info.subclass).map(|(_, _, layer)| *layer)
}

fn static_layer_infos() -> Vec<(LayerInfo, PcbLayerId)> {
    let mut list: Vec<(LayerInfo, PcbLayerId)> = LAYER_KI_MAP.iter().map(|(c, s, layer)| (LayerInfo { class: *c, subclass: *s }, *layer)).collect();
    list.push((LayerInfo { class: class::MANUFACTURING, subclass: sub::MFR_AUTOSILK_TOP }, F_SILKS));
    list
}

fn optional_fixed_name(info: LayerInfo) -> Option<&'static str> {
    let name = match (info.class, info.subclass) {
        (class::PACKAGE_GEOMETRY, sub::PGEOM_DISPLAY_TOP) => "DISPLAY_TOP",
        (class::PACKAGE_GEOMETRY, sub::PGEOM_DISPLAY_BOTTOM) => "DISPLAY_BOTTOM",
        (class::PACKAGE_GEOMETRY, sub::PGEOM_BODY_CENTER) => "BODY_CENTER",
        (class::BOARD_GEOMETRY, sub::BGEOM_DIMENSION) => "DIMENSION",
        (class::DRAWING_FORMAT, sub::DFMT_OUTLINE) => "PAGE_OUTLINE",
        (class::COMPONENT_VALUE, sub::DISPLAY_BOTTOM) => "DISPLAY_BOTTOM",
        (class::COMPONENT_VALUE, sub::DISPLAY_TOP) => "DISPLAY_TOP",
        (class::COMPONENT_VALUE, sub::SILKSCREEN_BOTTOM) => "COMPVAL_TYPE_BOTTOM",
        (class::COMPONENT_VALUE, sub::SILKSCREEN_TOP) => "COMPVAL_TYPE_TOP",
        (class::DEVICE_TYPE, sub::DISPLAY_BOTTOM) => "DISPLAY_BOTTOM",
        (class::DEVICE_TYPE, sub::DISPLAY_TOP) => "DISPLAY_TOP",
        (class::DEVICE_TYPE, sub::SILKSCREEN_BOTTOM) => "DEVICE_TYPE_BOTTOM",
        (class::DEVICE_TYPE, sub::SILKSCREEN_TOP) => "DEVICE_TYPE_TOP",
        (class::TOLERANCE, sub::DISPLAY_BOTTOM) => "DISPLAY_BOTTOM",
        (class::TOLERANCE, sub::DISPLAY_TOP) => "DISPLAY_TOP",
        (class::TOLERANCE, sub::SILKSCREEN_BOTTOM) => "TOLERANCE_BOTTOM",
        (class::TOLERANCE, sub::SILKSCREEN_TOP) => "TOLERANCE_TOP",
        (class::USER_PART_NUMBER, sub::DISPLAY_BOTTOM) => "DISPLAY_BOTTOM",
        (class::USER_PART_NUMBER, sub::DISPLAY_TOP) => "DISPLAY_TOP",
        (class::USER_PART_NUMBER, sub::SILKSCREEN_BOTTOM) => "USER_PART_NUM_BOTTOM",
        (class::USER_PART_NUMBER, sub::SILKSCREEN_TOP) => "USER_PART_NUM_TOP",
        (class::MANUFACTURING, sub::MFR_XSECTION_CHART) => "XSECTION_CHART",
        _ => return None,
    };
    Some(name)
}

fn class_name(code: u8) -> Option<&'static str> {
    Some(match code {
        class::BOARD_GEOMETRY => "Board Geometry",
        class::COMPONENT_VALUE => "Component Value",
        class::DEVICE_TYPE => "Device Type",
        class::DRAWING_FORMAT => "Drawing Format",
        class::ETCH => "Etch",
        class::MANUFACTURING => "Manufacturing",
        class::PACKAGE_GEOMETRY => "Package Geometry",
        class::PACKAGE_KEEPIN => "Package Keepin",
        class::PACKAGE_KEEPOUT => "Package Keepout",
        class::PIN => "Pin",
        class::REF_DES => "Ref Des",
        class::ROUTE_KEEPIN => "Route Keepin",
        class::ROUTE_KEEPOUT => "Route Keepout",
        class::TOLERANCE => "Tolerance",
        class::USER_PART_NUMBER => "User Part Number",
        class::VIA_CLASS => "Via Class",
        class::VIA_KEEPOUT => "Via Keepout",
        class::ANTI_ETCH => "Anti Etch",
        class::BOUNDARY => "Boundary",
        class::CONSTRAINTS_REGION => "Constraints Region",
        _ => return None,
    })
}

fn subclass_name(class_code: u8, code: u8) -> Option<Option<&'static str>> {
    let component_value = |code: u8| match code {
        sub::DISPLAY_BOTTOM => Some("Display Bottom"),
        sub::DISPLAY_TOP => Some("Display Top"),
        sub::SILKSCREEN_BOTTOM => Some("Silkscreen Bottom"),
        sub::SILKSCREEN_TOP => Some("Silkscreen Top"),
        sub::ASSEMBLY_BOTTOM => Some("Assembly Bottom"),
        sub::ASSEMBLY_TOP => Some("Assembly Top"),
        _ => None,
    };
    let keepout = |code: u8| match code {
        sub::KEEPOUT_ALL => Some("All"),
        sub::KEEPOUT_TOP => Some("Top"),
        sub::KEEPOUT_BOTTOM => Some("Bottom"),
        _ => None,
    };
    let keepin = |code: u8| if code == sub::KEEPIN_ALL { Some("All") } else { None };
    Some(match class_code {
        class::BOARD_GEOMETRY => match code {
            sub::BGEOM_OUTLINE => Some("Outline"),
            sub::BGEOM_CONSTRAINT_AREA => Some("Constraint Area"),
            sub::BGEOM_OFF_GRID_AREA => Some("Off Grid Area"),
            sub::BGEOM_SOLDERMASK_BOTTOM => Some("Soldermask Bottom"),
            sub::BGEOM_SOLDERMASK_TOP => Some("Soldermask Top"),
            sub::BGEOM_ASSEMBLY_DETAIL => Some("Assembly Detail"),
            sub::BGEOM_SILKSCREEN_BOTTOM => Some("Silkscreen Bottom"),
            sub::BGEOM_SILKSCREEN_TOP => Some("Silkscreen Top"),
            sub::BGEOM_SWITCH_AREA_BOTTOM => Some("Switch Area Bottom"),
            sub::BGEOM_SWITCH_AREA_TOP => Some("Switch Area Top"),
            sub::BGEOM_BOTH_ROOMS => Some("Both Rooms"),
            sub::BGEOM_BOTTOM_ROOM => Some("Bottom Room"),
            sub::BGEOM_TOP_ROOM => Some("Top Room"),
            sub::BGEOM_PLACE_GRID_BOTTOM => Some("Place Grid Bottom"),
            sub::BGEOM_PLACE_GRID_TOP => Some("Place Grid Top"),
            sub::BGEOM_DIMENSION => Some("Dimension"),
            sub::BGEOM_TOOLING_CORNERS => Some("Tooling Corners"),
            sub::BGEOM_ASSEMBLY_NOTES => Some("Assembly Notes"),
            sub::BGEOM_PLATING_BAR => Some("Plating Bar"),
            sub::BGEOM_DESIGN_OUTLINE => Some("Design Outline"),
            _ => None,
        },
        class::COMPONENT_VALUE | class::DEVICE_TYPE | class::REF_DES | class::TOLERANCE | class::USER_PART_NUMBER => component_value(code),
        class::DRAWING_FORMAT => match code {
            sub::DFMT_REVISION_DATA => Some("Revision Data"),
            sub::DFMT_REVISION_BLOCK => Some("Revision Block"),
            sub::DFMT_TITLE_DATA => Some("Title Data"),
            sub::DFMT_TITLE_BLOCK => Some("Title Block"),
            sub::DFMT_OUTLINE => Some("Outline"),
            _ => None,
        },
        class::PACKAGE_GEOMETRY => match code {
            sub::PGEOM_PASTEMASK_BOTTOM => Some("Pastemask Bottom"),
            sub::PGEOM_PASTEMASK_TOP => Some("Pastemask Top"),
            sub::PGEOM_DFA_BOUND_BOTTOM => Some("DFA Bound Bottom"),
            sub::PGEOM_DFA_BOUND_TOP => Some("DFA Bound Top"),
            sub::PGEOM_DISPLAY_BOTTOM => Some("Display Bottom"),
            sub::PGEOM_DISPLAY_TOP => Some("Display Top"),
            sub::PGEOM_SOLDERMASK_BOTTOM => Some("Soldermask Bottom"),
            sub::PGEOM_SOLDERMASK_TOP => Some("Soldermask Top"),
            sub::PGEOM_BODY_CENTER => Some("Body Center"),
            sub::PGEOM_SILKSCREEN_BOTTOM => Some("Silkscreen Bottom"),
            sub::PGEOM_SILKSCREEN_TOP => Some("Silkscreen Top"),
            sub::PGEOM_PAD_STACK_NAME => Some("Pad Stack Name"),
            sub::PGEOM_PIN_NUMBER => Some("Pin Number"),
            sub::PGEOM_PLACE_BOUND_BOTTOM => Some("Place Bound Bottom"),
            sub::PGEOM_PLACE_BOUND_TOP => Some("Place Bound Top"),
            sub::PGEOM_ASSEMBLY_BOTTOM => Some("Assembly Bottom"),
            sub::PGEOM_ASSEMBLY_TOP => Some("Assembly Top"),
            _ => None,
        },
        class::MANUFACTURING => match code {
            sub::MFR_XSECTION_CHART => Some("X-Section Chart"),
            sub::MFR_NO_PROBE_BOTTOM => Some("No Probe Bottom"),
            sub::MFR_NO_PROBE_TOP => Some("No Probe Top"),
            sub::MFR_AUTOSILK_BOTTOM => Some("AutoSilk Bottom"),
            sub::MFR_AUTOSILK_TOP => Some("AutoSilk Top"),
            sub::MFR_PROBE_BOTTOM => Some("Probe Bottom"),
            sub::MFR_PROBE_TOP => Some("Probe Top"),
            sub::MFR_NCDRILL_FIGURE => Some("NC Drill Figure"),
            sub::MFR_NCDRILL_LEGEND => Some("NC Drill Legend"),
            sub::MFR_NO_GLOSS_INTERNAL => Some("No Gloss Internal"),
            sub::MFR_NO_GLOSS_BOTTOM => Some("No Gloss Bottom"),
            sub::MFR_NO_GLOSS_TOP => Some("No Gloss Top"),
            sub::MFR_NO_GLOSS_ALL => Some("No Gloss All"),
            sub::MFR_PHOTOPLOT_OUTLINE => Some("Photoplot Outline"),
            _ => None,
        },
        class::ANALYSIS => match code {
            sub::ANALYSIS_PCB_TEMPERATURE => Some("PCB Temperature"),
            sub::ANALYSIS_HIGH_ISOCONTOUR => Some("High IsoContour"),
            sub::ANALYSIS_MEDIUM3_ISOCONTOUR => Some("Medium3 IsoContour"),
            sub::ANALYSIS_MEDIUM2_ISOCONTOUR => Some("Medium2 IsoContour"),
            sub::ANALYSIS_MEDIUM1_ISOCONTOUR => Some("Medium1 IsoContour"),
            sub::ANALYSIS_LOW_ISOCONTOUR => Some("Low IsoContour"),
            _ => None,
        },
        class::CONSTRAINTS_REGION => if code == sub::CREG_ALL { Some("All") } else { None },
        class::PACKAGE_KEEPIN | class::ROUTE_KEEPIN => keepin(code),
        class::PACKAGE_KEEPOUT | class::ROUTE_KEEPOUT | class::VIA_KEEPOUT => keepout(code),
        _ => return None,
    })
}

pub fn layer_info_display_name(info: LayerInfo) -> String {
    let class_text = class_name(info.class).map_or_else(|| format!("Class_{:02X}", info.class), str::to_string);
    let subclass_text = match subclass_name(info.class, info.subclass) {
        Some(Some(name)) => name.to_string(),
        _ => format!("Subclass_{:02X}", info.subclass),
    };
    format!("{class_text}/{subclass_text}")
}

pub fn layer_is_zone(info: LayerInfo) -> bool {
    matches!(
        info.class,
        class::CONSTRAINTS_REGION | class::BOUNDARY | class::PACKAGE_KEEPIN | class::ROUTE_KEEPIN | class::PACKAGE_KEEPOUT | class::ROUTE_KEEPOUT | class::VIA_KEEPOUT
    )
}

pub fn try_layer_from_block(block: &Block) -> Option<LayerInfo> {
    match &block.data {
        Data::Rect0E(rect) => Some(rect.layer),
        Data::Graphic(graphic) => Some(graphic.layer),
        Data::Rect24(rect) => Some(rect.layer),
        Data::Shape(shape) => Some(shape.layer),
        _ => None,
    }
}

fn nth_copper_layer(number: usize, total: usize) -> PcbLayerId {
    if number == 0 {
        F_CU
    } else if number + 1 == total {
        B_CU
    } else {
        PcbLayerId(2 * (number as i32 + 1))
    }
}

fn nth_user_layer(number: i32) -> PcbLayerId {
    PcbLayerId(USER_1.0 + 2 * number.min(MAX_USER_DEFINED_LAYERS - 1))
}

fn is_user_layer(layer: PcbLayerId) -> bool {
    layer == DWGS_USER || layer == CMTS_USER || layer == ECO1_USER || layer == ECO2_USER || (layer.0 >= USER_1.0 && !layer.is_copper())
}

pub fn set_user_defined_layer_count(board: &mut Board, count: i32) {
    let mut enabled = board.enabled_layers.without(Lset::user_defined_layers());
    for index in 0..count.max(0) {
        let layer = PcbLayerId(USER_1.0 + 2 * index);
        if layer.0 >= PCB_LAYER_ID_COUNT {
            break;
        }
        enabled.set(layer);
    }
    board.enabled_layers = enabled;
}

fn optional_layer(name: String, auto_map_layer: PcbLayerId) -> InputLayerDesc {
    InputLayerDesc { name, permitted_layers: all_layers_mask(), auto_map_layer, required: false }
}

pub struct LayerMapper {
    lists: Vec<Vec<String>>,
    list_by_key: HashMap<u32, usize>,
    class_lists: StlUnorderedMap<u8, usize>,
    custom_layer_to_ki: HashMap<LayerInfo, PcbLayerId>,
    mapped_optional: Vec<(String, PcbLayerId)>,
    static_overrides: HashMap<LayerInfo, PcbLayerId>,
    custom_dialog_names: Vec<(LayerInfo, String)>,
    unknown_layers: HashSet<LayerInfo>,
    user_layers_used: i32,
    user_defined_layer_count: i32,
    unmapped_layer: PcbLayerId,
    pub layer_mapping: LayerMapping,
}

impl LayerMapper {
    pub fn new() -> LayerMapper {
        LayerMapper {
            lists: Vec::new(),
            list_by_key: HashMap::new(),
            class_lists: StlUnorderedMap::new(hash_class),
            custom_layer_to_ki: HashMap::new(),
            mapped_optional: Vec::new(),
            static_overrides: HashMap::new(),
            custom_dialog_names: Vec::new(),
            unknown_layers: HashSet::new(),
            user_layers_used: 0,
            user_defined_layer_count: 4,
            unmapped_layer: CMTS_USER,
            layer_mapping: LayerMapping::default(),
        }
    }

    pub fn process_layer_list(&mut self, class_code: u8, key: u32, list: &LayerList, string: &dyn Fn(u32) -> String) {
        let index = match self.list_by_key.get(&key) {
            Some(index) => *index,
            None => {
                let names = match &list.names {
                    LayerNames::Ref(ids) => ids.iter().map(|id| string(*id)).collect(),
                    LayerNames::Inline(names) => names.iter().map(|name| super::db::wx(name)).collect(),
                };
                self.lists.push(names);
                self.list_by_key.insert(key, self.lists.len() - 1);
                self.lists.len() - 1
            }
        };
        *self.class_lists.entry(class_code, || 0) = index;
    }

    fn class_list(&self, class_code: u8) -> Option<usize> {
        self.class_lists.get(&class_code).copied()
    }

    pub fn finalize_layers(&mut self, board: &mut Board) {
        let Some(etch_list) = self.class_list(class::ETCH) else { return };
        let etch_layers = self.lists[etch_list].clone();
        let cu_count = etch_layers.len();
        board.set_copper_layer_count(cu_count as i32);
        let mut input_layers: Vec<InputLayerDesc> = Vec::new();
        for (index, name) in etch_layers.iter().enumerate() {
            input_layers.push(InputLayerDesc { name: name.clone(), permitted_layers: Lset::all_cu(), auto_map_layer: nth_copper_layer(index, cu_count), required: true });
        }
        let mut next_auto_user = 0;
        let class_lists: Vec<(u8, usize)> = self.class_lists.iter().map(|(code, index)| (*code, *index)).collect();
        for (class_code, list_index) in class_lists {
            if class_code == class::ETCH || list_index == etch_list {
                continue;
            }
            for (subclass_index, layer_name) in self.lists[list_index].clone().iter().enumerate() {
                let info = LayerInfo { class: class_code, subclass: subclass_index as u8 };
                if static_layer(info).is_some() {
                    continue;
                }
                let mut name = layer_info_display_name(info);
                if !layer_name.is_empty() {
                    name = layer_name.clone();
                }
                input_layers.push(optional_layer(name.clone(), nth_user_layer(next_auto_user)));
                next_auto_user += 1;
                self.custom_dialog_names.push((info, name));
            }
        }
        for (name, layer) in self.mapped_optional.clone() {
            input_layers.push(optional_layer(name, layer));
        }
        for (info, layer) in static_layer_infos() {
            input_layers.push(optional_layer(layer_info_display_name(info), layer));
        }
        let mut resolved: BTreeMap<Vec<u16>, (String, PcbLayerId)> = BTreeMap::new();
        for (name, layer) in self.layer_mapping.handle(&input_layers) {
            resolved.entry(name.encode_utf16().collect()).or_insert_with(|| (name.clone(), layer));
        }
        let lookup = |name: &str| resolved.get(&name.encode_utf16().collect::<Vec<u16>>()).map(|(_, layer)| *layer);
        for (index, name) in etch_layers.iter().enumerate() {
            let info = LayerInfo { class: class::ETCH, subclass: index as u8 };
            let layer = lookup(name).unwrap_or_else(|| nth_copper_layer(index, cu_count));
            self.custom_layer_to_ki.insert(info, layer);
            set_layer_name(board, layer, name);
        }
        for (info, _) in static_layer_infos() {
            if let Some(layer) = lookup(&layer_info_display_name(info)) && layer != UNDEFINED_LAYER {
                self.static_overrides.insert(info, layer);
            }
        }
        for (info, dialog_name) in self.custom_dialog_names.clone() {
            if let Some(layer) = lookup(&dialog_name) && layer != UNDEFINED_LAYER {
                self.custom_layer_to_ki.insert(info, layer);
                set_layer_name(board, layer, &dialog_name);
            }
        }
        let mut enabled = board.enabled_layers;
        let mut user_layers = 0;
        for (name, layer) in resolved.values() {
            if *layer != UNDEFINED_LAYER {
                enabled.set(*layer);
            }
            if is_user_layer(*layer) {
                user_layers += 1;
            }
            set_layer_name(board, *layer, name);
        }
        board.set_enabled_layers(enabled);
        set_user_defined_layer_count(board, user_layers);
        self.user_defined_layer_count = user_layers;
    }

    pub fn get_layer(&mut self, board: &mut Board, info: LayerInfo) -> PcbLayerId {
        if let Some(layer) = self.custom_layer_to_ki.get(&info) {
            return *layer;
        }
        if let Some(layer) = self.static_overrides.get(&info) {
            return *layer;
        }
        if let Some(list_index) = self.class_list(info.class) {
            let etch_list = self.class_list(class::ETCH);
            let list_len = self.lists[list_index].len();
            if etch_list == Some(list_index) && usize::from(info.subclass) < list_len {
                let layer = nth_copper_layer(usize::from(info.subclass), list_len);
                self.custom_layer_to_ki.insert(info, layer);
                return layer;
            }
            if usize::from(info.subclass) < list_len {
                let name = self.lists[list_index][usize::from(info.subclass)].clone();
                return self.map_custom_layer(board, info, &name);
            }
        }
        if let Some(name) = optional_fixed_name(info) {
            return self.map_custom_layer(board, info, name);
        }
        if let Some(layer) = static_layer(info) {
            return layer;
        }
        self.unknown_layers.insert(info);
        self.unmapped_layer
    }

    pub fn get_place_bounds(&mut self, board: &mut Board, top: bool) -> PcbLayerId {
        self.map_custom_layer_by_name(board, if top { "PLACE_BOUND_TOP" } else { "PLACE_BOUND_BOTTOM" })
    }

    pub fn map_custom_layer(&mut self, board: &mut Board, info: LayerInfo, name: &str) -> PcbLayerId {
        if let Some((_, layer)) = self.mapped_optional.iter().find(|(existing, _)| existing == name) {
            let layer = *layer;
            self.custom_layer_to_ki.insert(info, layer);
            return layer;
        }
        let layer = self.add_user_layer(board, name);
        self.custom_layer_to_ki.insert(info, layer);
        self.mapped_optional.push((name.to_string(), layer));
        layer
    }

    fn map_custom_layer_by_name(&mut self, board: &mut Board, name: &str) -> PcbLayerId {
        if let Some((_, layer)) = self.mapped_optional.iter().find(|(existing, _)| existing == name) {
            return *layer;
        }
        let layer = self.add_user_layer(board, name);
        self.mapped_optional.push((name.to_string(), layer));
        layer
    }

    fn add_user_layer(&mut self, board: &mut Board, name: &str) -> PcbLayerId {
        let layer = nth_user_layer(self.user_layers_used);
        self.user_layers_used += 1;
        self.user_defined_layer_count += 1;
        set_user_defined_layer_count(board, self.user_defined_layer_count);
        set_layer_name(board, layer, name);
        layer
    }

    pub fn rule_area_layers(&mut self, board: &mut Board, info: LayerInfo) -> Lset {
        match info.class {
            class::ROUTE_KEEPOUT | class::VIA_KEEPOUT | class::PACKAGE_KEEPOUT => match info.subclass {
                sub::KEEPOUT_ALL => Lset::all_cu(),
                sub::KEEPOUT_TOP => Lset::of(&[F_CU]),
                sub::KEEPOUT_BOTTOM => Lset::of(&[B_CU]),
                _ => Lset::of(&[self.get_layer(board, info)]),
            },
            class::ROUTE_KEEPIN | class::PACKAGE_KEEPIN => {
                if info.subclass == sub::KEEPOUT_ALL {
                    Lset::all_cu()
                } else {
                    Lset::of(&[self.get_layer(board, info)])
                }
            }
            _ => Lset::of(&[self.get_layer(board, info)]),
        }
    }
}
