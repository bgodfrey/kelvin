// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: processPadStackLayers, processPadStacks,
// processSimpleLayers, assignLayers and processLayers.

use crate::pcb::layer::*;
use crate::pcb::padstack::PadShape;
use crate::pcb::units::ki_round;

use super::model::{contains, wx, Bytes, FabmasterLayer, Fabmaster, FmPad, FmPadLayer};
use super::read::{read_double, read_int, IoResult, Section};

const UNSELECTED_LAYER: i32 = -2;
const USER_9: i32 = USER_1.0 + 16;

impl Fabmaster {
    pub fn process_pad_stack_layers(&mut self, section: &Section) -> IoResult<()> {
        let cols = section.columns(["RECNUMBER", "LAYER"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [pad_num, pad_layer] = cols.map(|col| &cells[col]);
            if pad_layer == b"INTERNAL_PAD_DEF" || pad_layer == b"internal_pad_def" {
                continue;
            }
            if pad_layer.first() == Some(&b'~') {
                break;
            }
            let layer = self.layers.entry(pad_layer.clone()).or_default();
            if layer.id == 0 {
                layer.name = pad_layer.clone();
                layer.id = read_int(pad_num);
                layer.conductive = true;
            }
        }
        Ok(())
    }

    pub fn process_pad_stacks(&mut self, section: &Section, scale_factor: f64) -> IoResult<()> {
        let cols = section.columns(["PADNAME", "RECNUMBER", "LAYER", "VIAFLAG", "PADSHAPE1", "PADWIDTH", "PADHGHT", "PADXOFF", "PADYOFF", "PADSHAPENAME"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [pad_name, pad_num, pad_layer, _, pad_shape, pad_width, pad_height, pad_xoff, pad_yoff, pad_shapename] = cols.map(|col| &cells[col]);
            if pad_layer == b"INTERNAL_PAD_DEF" || pad_layer == b"internal_pad_def" {
                continue;
            }
            let recnum = ki_round(read_double(pad_num));
            let layer = self.layers.get(pad_layer).map(|layer| (layer.conductive, layer.layerid));
            let pad = self.pads.entry(pad_name.clone()).or_insert_with(|| FmPad::new(pad_name.clone()));
            if pad_layer == b"~DRILL" {
                let drill_hit = ki_round((read_double(pad_shape) * scale_factor).abs());
                let drill_x = ki_round((read_double(pad_width) * scale_factor).abs());
                let drill_y = ki_round((read_double(pad_height) * scale_factor).abs());
                if drill_hit == 0 {
                    pad.drill = false;
                    continue;
                }
                pad.drill = true;
                if drill_x == drill_y {
                    pad.drill_size_x = drill_hit;
                    pad.drill_size_y = drill_hit;
                } else {
                    pad.drill_size_x = drill_x;
                    pad.drill_size_y = drill_y;
                }
                if pad_shapename.first() == Some(&b'P') {
                    pad.plated = true;
                }
                continue;
            }
            if pad_shape.is_empty() {
                continue;
            }
            let w = read_double(pad_width) * scale_factor;
            let h = read_double(pad_height) * scale_factor;
            if w > 0.0 && layer.is_some_and(|(conductive, _)| conductive) {
                pad.copper_layers.insert(pad_layer.clone());
            }
            if w <= 0.0 {
                continue;
            }
            if let Some((_, layerid)) = layer {
                if layerid == F_CU.0 {
                    pad.top = true;
                } else if layerid == B_CU.0 {
                    pad.bottom = true;
                }
            }
            if w > f64::from(i32::MAX) || h > f64::from(i32::MAX) {
                self.log.error(&format!("Invalid pad size in row {at}."));
                continue;
            }
            if pad_layer == b"~TSM" || pad_layer == b"~BSM" || pad_layer == b"~TSP" || pad_layer == b"~BSP" {
                continue;
            }
            if pad_layer.first() == Some(&b'~') {
                continue;
            }
            let layer_x_offset = ki_round(read_double(pad_xoff) * scale_factor);
            let layer_y_offset = -ki_round(read_double(pad_yoff) * scale_factor);
            if recnum == 1 {
                pad.x_offset = layer_x_offset;
                pad.y_offset = layer_y_offset;
            }
            if w > 0.0 && h > 0.0 {
                let mut layer_data = FmPadLayer {
                    width: ki_round(w),
                    height: ki_round(h),
                    x_offset: layer_x_offset,
                    y_offset: layer_y_offset,
                    ..FmPadLayer::default()
                };
                match pad_shape.as_slice() {
                    b"CIRCLE" => {
                        layer_data.height = layer_data.width;
                        layer_data.shape = PadShape::Circle;
                    }
                    b"RECTANGLE" => layer_data.shape = PadShape::Rectangle,
                    b"ROUNDED_RECT" => layer_data.shape = PadShape::RoundRect,
                    b"SQUARE" => {
                        layer_data.shape = PadShape::Rectangle;
                        layer_data.height = layer_data.width;
                    }
                    b"OBLONG" | b"OBLONG_X" | b"OBLONG_Y" => layer_data.shape = PadShape::Oval,
                    b"OCTAGON" => {
                        layer_data.shape = PadShape::Rectangle;
                        layer_data.is_octogon = true;
                    }
                    b"SHAPE" => {
                        layer_data.shape = PadShape::Custom;
                        layer_data.custom_name = pad_shapename.clone();
                    }
                    _ => {
                        let message =
                            format!("Unknown pad shape name '{}' on layer '{}' in row {at}.", wx(pad_shape), wx(pad_layer));
                        self.log.error(&message);
                        continue;
                    }
                }
                pad.layer_shapes.insert(pad_layer.clone(), layer_data.clone());
                if recnum == 1 {
                    pad.width = layer_data.width;
                    pad.height = layer_data.height;
                    pad.shape = layer_data.shape;
                    if layer_data.shape == PadShape::Custom {
                        pad.custom_name = pad_shapename.clone();
                    }
                }
            }
        }
        Ok(())
    }

    pub fn process_simple_layers(&mut self, section: &Section, _scale_factor: f64) -> IoResult<()> {
        let cols = section.columns(["CLASS", "SUBCLASS"])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [class, subclass] = cols.map(|col| &cells[col]);
            let layer = self.layers.entry(subclass.clone()).or_default();
            layer.name = subclass.clone();
            layer.conductive = class == b"ANTI ETCH" || class == b"ETCH";
        }
        Ok(())
    }

    pub fn assign_layers(&mut self) {
        let mut layer_order: Vec<(i32, Bytes)> = Vec::new();
        let mut next_user_layer = USER_1.0;
        let mut warnings = Vec::new();
        for (key, layer) in &mut self.layers {
            layer.layerid = UNSELECTED_LAYER;
            let name = layer.name.as_slice();
            let back = contains(name, b"B");
            if layer.conductive {
                layer_order.push((layer.id, key.clone()));
            } else if (contains(name, b"SILK") && !contains(name, b"AUTOSILK")) || contains(name, b"DISPLAY") {
                layer.layerid = if back { B_SILKS.0 } else { F_SILKS.0 };
            } else if contains(name, b"MASK") || contains(name, b"MSK") {
                layer.layerid = if back { B_MASK.0 } else { F_MASK.0 };
            } else if contains(name, b"PAST") {
                layer.layerid = if back { B_PASTE.0 } else { F_PASTE.0 };
            } else if contains(name, b"NCLEGEND") {
                layer.layerid = DWGS_USER.0;
            } else if !contains(name, b"AUTOSILK") {
                if next_user_layer <= USER_9 {
                    layer.layerid = next_user_layer;
                    next_user_layer += 2;
                } else {
                    warnings.push(format!("No user layer to put layer {}", wx(name)));
                }
            }
        }
        for warning in warnings {
            self.log.warning(&warning);
        }
        layer_order.sort_by_key(|(id, _)| *id);
        let count = layer_order.len();
        for (layeri, (_, key)) in layer_order.iter().enumerate() {
            let layer = self.layers.get_mut(key).expect("an ordered layer exists");
            layer.layerid = if layeri == 0 {
                F_CU.0
            } else if layeri == count - 1 {
                B_CU.0
            } else {
                layeri as i32 * 2 + 2
            };
        }
        for (name, layerid) in [("ASSEMBLY_TOP", F_FAB), ("ASSEMBLY_BOTTOM", B_FAB), ("PLACE_BOUND_TOP", F_CRTYD), ("PLACE_BOUND_BOTTOM", B_CRTYD)] {
            let key = name.as_bytes().to_vec();
            let layer = self.layers.entry(key.clone()).or_insert_with(|| FabmasterLayer { name: key, ..FabmasterLayer::default() });
            layer.layerid = layerid.0;
        }
    }

    pub fn process_layers(&mut self, section: &Section, _scale_factor: f64) -> IoResult<()> {
        let cols = section.columns([
            "LAYERSORT", "LAYERSUBCLASS", "LAYERARTWORK", "LAYERUSE", "LAYERCONDUCTOR", "LAYERDIELECTRICCONSTANT", "LAYERELECTRICALCONDUCTIVITY", "LAYERMATERIAL",
        ])?;
        for (at, cells) in section.rows() {
            if !self.row_fits(section, at, cells) {
                continue;
            }
            let [sort, subclass, _, _, conductor, _, _, material] = cols.map(|col| &cells[col]);
            if material == b"AIR" {
                continue;
            }
            let mut layer = FabmasterLayer::default();
            if subclass.is_empty() {
                let prefix: &[u8] = if conductor == b"NO" { b"Dielectric" } else { b"In.Cu" };
                layer.name = [prefix, sort].concat();
            }
            self.layers.entry(layer.name.clone()).or_insert(layer);
        }
        Ok(())
    }
}
