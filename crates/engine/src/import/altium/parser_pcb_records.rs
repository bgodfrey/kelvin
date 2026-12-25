// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_parser_pcb.cpp: the records that are binary.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::{
    altium_layer_from_name, altium_versioned_layer, expect_subrecord_length_at_least, layer, pad_mode, record, text_type,
    AltiumRegionKind, AltiumVertice, ALTIUM_COMPONENT_NONE, ALTIUM_KEEPOUT_ALL, ALTIUM_POLYGON_NONE,
};
use super::props_utils::{convert_to_kicad_unit, read_bool, read_double, read_int, read_kicad_unit, read_string};
use super::Log;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2;

fn check_record(reader: &mut AltiumBinaryParser, expected: i32, message: &str) -> Result<(), IoError> {
    if i32::from(reader.read_u8()) != expected {
        return Err(IoError::new(message.to_string()));
    }
    Ok(())
}

fn parsed(reader: &AltiumBinaryParser, message: &str) -> Result<(), IoError> {
    if reader.has_parsing_error() {
        return Err(IoError::new(message.to_string()));
    }
    Ok(())
}

fn keepout_restrictions(reader: &mut AltiumBinaryParser, remaining: usize, is_keepout: bool) -> u8 {
    if remaining >= 10 {
        reader.read_u8()
    } else if is_keepout {
        ALTIUM_KEEPOUT_ALL
    } else {
        0
    }
}

#[derive(Debug, Clone)]
pub struct AArc6 {
    pub is_locked: bool,
    pub is_keepout: bool,
    pub is_polygonoutline: bool,
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub net: u16,
    pub component: u16,
    pub polygon: u16,
    pub subpolyindex: u16,
    pub keepoutrestrictions: u8,
    pub unionindex: u32,
    pub center: V2,
    pub radius: u32,
    pub startangle: f64,
    pub endangle: f64,
    pub width: i32,
}

impl AArc6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AArc6, IoError> {
        check_record(reader, record::ARC, "Arcs6 stream has invalid recordtype")?;
        reader.read_and_set_subrecord_length();
        let layer_v6 = u32::from(reader.read_u8());
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let is_keepout = flags2 == 2;
        let net = reader.read_u16();
        let polygon = reader.read_u16();
        let component = reader.read_u16();
        reader.skip(4);
        let center = reader.read_vector2i_pos();
        let radius = reader.read_kicad_unit() as u32;
        let startangle = reader.read_f64();
        let endangle = reader.read_f64();
        let width = reader.read_kicad_unit();
        let subpolyindex = reader.read_u16();
        let remaining = reader.get_remaining_subrecord_bytes();
        let (mut unionindex, mut layer_v7) = (0, layer::UNKNOWN);
        if remaining >= 9 {
            reader.skip(1);
            unionindex = reader.read_u32();
            layer_v7 = reader.read_u32();
        }
        let keepoutrestrictions = keepout_restrictions(reader, remaining, is_keepout);
        reader.skip_subrecord();
        parsed(reader, "Arcs6 stream was not parsed correctly")?;
        Ok(AArc6 {
            is_locked: flags1 & 0x04 == 0,
            is_keepout,
            is_polygonoutline: flags1 & 0x02 != 0,
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            net,
            component,
            polygon,
            subpolyindex,
            keepoutrestrictions,
            unionindex,
            center,
            radius,
            startangle,
            endangle,
            width,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct AComponentBody6 {
    pub component: u16,
    pub body_name: String,
    pub kind: i32,
    pub subpolyindex: i32,
    pub unionindex: i32,
    pub arc_resolution: i32,
    pub is_shape_based: bool,
    pub cavity_height: i32,
    pub standoff_height: i32,
    pub overall_height: i32,
    pub body_projection: i32,
    pub body_color_3d: i32,
    pub body_opacity_3d: f64,
    pub identifier: String,
    pub texture: String,
    pub model_id: String,
    pub model_checksum: String,
    pub model_is_embedded: bool,
    pub model_name: String,
    pub model_type: i32,
    pub model_source: i32,
    pub model_snap_count: i32,
    pub model_position: [f64; 3],
    pub model_rotation: [f64; 3],
    pub rotation: f64,
}

impl AComponentBody6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AComponentBody6, IoError> {
        check_record(reader, record::MODEL, "ComponentsBodies6 stream has invalid recordtype")?;
        reader.read_and_set_subrecord_length();
        reader.skip(7);
        let component = reader.read_u16();
        reader.skip(9);
        let props = reader.read_properties();
        if props.is_empty() {
            return Err(IoError::new("ComponentsBodies6 stream has no properties"));
        }
        let unit = |key: &str| f64::from(read_kicad_unit(&props, key, "0mil"));
        let body = AComponentBody6 {
            component,
            model_name: read_string(&props, "MODEL.NAME", ""),
            model_id: read_string(&props, "MODELID", ""),
            model_is_embedded: read_bool(&props, "MODEL.EMBED", false),
            model_position: [unit("MODEL.2D.X"), -unit("MODEL.2D.Y"), unit("MODEL.3D.DZ")],
            model_rotation: [
                read_double(&props, "MODEL.3D.ROTX", 0.0),
                read_double(&props, "MODEL.3D.ROTY", 0.0),
                read_double(&props, "MODEL.3D.ROTZ", 0.0),
            ],
            rotation: read_double(&props, "MODEL.2D.ROTATION", 0.0),
            body_opacity_3d: read_double(&props, "BODYOPACITY3D", 1.0),
            body_projection: read_int(&props, "BODYPROJECTION", 0),
            ..AComponentBody6::default()
        };
        reader.skip_subrecord();
        parsed(reader, "Components6 stream was not parsed correctly")?;
        Ok(body)
    }
}

#[derive(Debug, Clone)]
pub struct APad6SizeAndShape {
    pub holeshape: u8,
    pub slotsize: i32,
    pub slotrotation: f64,
    pub inner_size: [V2; 29],
    pub inner_shape: [u8; 29],
    pub holeoffset: [V2; 32],
    pub alt_shape: [u8; 32],
    pub cornerradius: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct APad6 {
    pub is_locked: bool,
    pub is_tent_top: bool,
    pub is_tent_bottom: bool,
    pub is_test_fab_top: bool,
    pub is_test_fab_bottom: bool,
    pub name: String,
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub net: u16,
    pub component: u16,
    pub position: V2,
    pub topsize: V2,
    pub midsize: V2,
    pub botsize: V2,
    pub holesize: i32,
    pub topshape: u8,
    pub midshape: u8,
    pub botshape: u8,
    pub padmode: u8,
    pub direction: f64,
    pub plated: bool,
    pub pastemaskexpansionmode: i32,
    pub pastemaskexpansionmanual: i32,
    pub soldermaskexpansionmode: i32,
    pub soldermaskexpansionmanual: i32,
    pub holerotation: f64,
    pub tolayer: u32,
    pub fromlayer: u32,
    pub pad_to_die_length: i32,
    pub pad_to_die_delay: i32,
    pub size_and_shape: Option<Box<APad6SizeAndShape>>,
}

impl APad6 {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<APad6, IoError> {
        check_record(reader, record::PAD, "Pads6 stream has invalid recordtype")?;
        let subrecord1 = reader.read_and_set_subrecord_length();
        if subrecord1 == 0 {
            return Err(IoError::new("Pads6 stream has no subrecord1 data"));
        }
        let name = reader.read_wx_string();
        if reader.get_remaining_subrecord_bytes() != 0 {
            return Err(IoError::new("Pads6 stream has invalid subrecord1 length"));
        }
        reader.skip_subrecord();
        for _ in 2..=4 {
            reader.read_and_set_subrecord_length();
            reader.skip_subrecord();
        }
        let subrecord5 = reader.read_and_set_subrecord_length();
        expect_subrecord_length_at_least("Pads6", "subrecord5", 110, subrecord5)?;
        let layer_v6 = u32::from(reader.read_u8());
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let net = reader.read_u16();
        reader.skip(2);
        let component = reader.read_u16();
        reader.skip(4);
        let position = reader.read_vector2i_pos();
        let topsize = reader.read_vector2i_size();
        let midsize = reader.read_vector2i_size();
        let botsize = reader.read_vector2i_size();
        let holesize = reader.read_kicad_unit();
        let topshape = reader.read_u8();
        let midshape = reader.read_u8();
        let botshape = reader.read_u8();
        let direction = reader.read_f64();
        let plated = reader.read_u8() != 0;
        reader.skip(1);
        let padmode = reader.read_u8();
        reader.skip(23);
        let pastemaskexpansionmanual = reader.read_kicad_unit();
        let soldermaskexpansionmanual = reader.read_kicad_unit();
        reader.skip(7);
        let pastemaskexpansionmode = i32::from(reader.read_u8());
        let soldermaskexpansionmode = i32::from(reader.read_u8());
        reader.skip(3);
        let (mut pad_to_die_length, mut pad_to_die_delay) = (0, 0);
        let holerotation = if subrecord5 == 110 {
            let unknown = reader.read_kicad_unit();
            if unknown != 0 {
                return Err(IoError::new(format!("Pads6 stream subrecord5 + 106 has value {unknown}, which is unexpected")));
            }
            0.0
        } else {
            expect_subrecord_length_at_least("Pads6", "subrecord5", 114, subrecord5)?;
            reader.read_f64()
        };
        let (mut tolayer, mut fromlayer) = (layer::UNKNOWN, layer::UNKNOWN);
        if subrecord5 >= 120 {
            tolayer = u32::from(reader.read_u8());
            reader.skip(2);
            fromlayer = u32::from(reader.read_u8());
        }
        if subrecord5 >= 202 {
            reader.skip(40);
            pad_to_die_length = reader.read_kicad_unit();
            reader.skip(32);
            pad_to_die_delay = ki_round(reader.read_f64() * 1e18);
        }
        reader.skip_subrecord();
        let subrecord6 = reader.read_and_set_subrecord_length();
        let mut size_and_shape = None;
        if subrecord6 >= 596 {
            let mut inner_size = [V2::default(); 29];
            for size in &mut inner_size {
                size.x = reader.read_kicad_unit_x();
            }
            for size in &mut inner_size {
                size.y = reader.read_kicad_unit_y();
            }
            let mut inner_shape = [0u8; 29];
            for shape in &mut inner_shape {
                *shape = reader.read_u8();
            }
            reader.skip(1);
            let holeshape = reader.read_u8();
            let slotsize = reader.read_kicad_unit();
            let slotrotation = reader.read_f64();
            let mut holeoffset = [V2::default(); 32];
            for pt in &mut holeoffset {
                pt.x = reader.read_kicad_unit_x();
            }
            for pt in &mut holeoffset {
                pt.y = reader.read_kicad_unit_y();
            }
            reader.skip(1);
            let mut alt_shape = [0u8; 32];
            for shape in &mut alt_shape {
                *shape = reader.read_u8();
            }
            let mut cornerradius = [0u8; 32];
            for radius in &mut cornerradius {
                *radius = reader.read_u8();
            }
            size_and_shape = Some(Box::new(APad6SizeAndShape {
                holeshape,
                slotsize,
                slotrotation,
                inner_size,
                inner_shape,
                holeoffset,
                alt_shape,
                cornerradius,
            }));
        } else if subrecord6 != 0 {
            log.push(format!("Pads6 stream has unexpected length for subrecord 6: {subrecord6}."));
        }
        reader.skip_subrecord();
        parsed(reader, "Pads6 stream was not parsed correctly")?;
        Ok(APad6 {
            is_locked: flags1 & 0x04 == 0,
            is_tent_top: flags1 & 0x20 != 0,
            is_tent_bottom: flags1 & 0x40 != 0,
            is_test_fab_top: flags1 & 0x80 != 0,
            is_test_fab_bottom: flags2 & 0x01 != 0,
            name,
            layer_v6,
            layer_v7: layer::UNKNOWN,
            layer: altium_versioned_layer(layer_v6, layer::UNKNOWN),
            net,
            component,
            position,
            topsize,
            midsize,
            botsize,
            holesize,
            topshape,
            midshape,
            botshape,
            padmode,
            direction,
            plated,
            pastemaskexpansionmode,
            pastemaskexpansionmanual,
            soldermaskexpansionmode,
            soldermaskexpansionmanual,
            holerotation,
            tolayer,
            fromlayer,
            pad_to_die_length,
            pad_to_die_delay,
            size_and_shape,
        })
    }
}

#[derive(Debug, Clone)]
pub struct AVia6 {
    pub is_locked: bool,
    pub is_tent_top: bool,
    pub is_tent_bottom: bool,
    pub is_test_fab_top: bool,
    pub is_test_fab_bottom: bool,
    pub net: u16,
    pub component: u16,
    pub position: V2,
    pub pos_tolerance: i32,
    pub neg_tolerance: i32,
    pub diameter: i32,
    pub holesize: i32,
    pub thermal_relief_airgap: i32,
    pub thermal_relief_conductorcount: u32,
    pub thermal_relief_conductorwidth: i32,
    pub soldermask_expansion_front: i32,
    pub soldermask_expansion_back: i32,
    pub soldermask_expansion_manual: bool,
    pub soldermask_expansion_linked: bool,
    pub soldermask_expansion_from_hole: bool,
    pub layer_start: u32,
    pub layer_end: u32,
    pub viamode: u8,
    pub diameter_by_layer: [i32; 32],
}

impl AVia6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AVia6, IoError> {
        check_record(reader, record::VIA, "Vias6 stream has invalid recordtype")?;
        let subrecord1 = reader.read_and_set_subrecord_length();
        reader.skip(1);
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let mut via = AVia6 {
            is_locked: flags1 & 0x04 == 0,
            is_tent_top: flags1 & 0x20 != 0,
            is_tent_bottom: flags1 & 0x40 != 0,
            is_test_fab_top: flags1 & 0x80 != 0,
            is_test_fab_bottom: flags2 & 0x01 != 0,
            net: 0,
            component: ALTIUM_COMPONENT_NONE,
            position: V2::default(),
            pos_tolerance: 2147483640,
            neg_tolerance: 2147483640,
            diameter: 0,
            holesize: 0,
            thermal_relief_airgap: 0,
            thermal_relief_conductorcount: 0,
            thermal_relief_conductorwidth: 0,
            soldermask_expansion_front: 0,
            soldermask_expansion_back: 0,
            soldermask_expansion_manual: false,
            soldermask_expansion_linked: false,
            soldermask_expansion_from_hole: false,
            layer_start: 0,
            layer_end: 0,
            viamode: pad_mode::SIMPLE,
            diameter_by_layer: [0; 32],
        };
        via.net = reader.read_u16();
        reader.skip(2);
        via.component = reader.read_u16();
        reader.skip(4);
        via.position = reader.read_vector2i_pos();
        via.diameter = reader.read_kicad_unit();
        via.holesize = reader.read_kicad_unit();
        via.layer_start = u32::from(reader.read_u8());
        via.layer_end = u32::from(reader.read_u8());
        if subrecord1 > 74 {
            reader.read_u8();
            via.thermal_relief_airgap = reader.read_kicad_unit();
            via.thermal_relief_conductorcount = u32::from(reader.read_u8());
            reader.skip(1);
            via.thermal_relief_conductorwidth = reader.read_kicad_unit();
            reader.read_kicad_unit();
            reader.read_kicad_unit();
            reader.skip(4);
            via.soldermask_expansion_front = reader.read_kicad_unit();
            via.soldermask_expansion_back = via.soldermask_expansion_front;
            reader.skip(8);
            via.soldermask_expansion_manual = reader.read_u8() & 0x02 != 0;
            via.soldermask_expansion_from_hole = reader.read_u8() & 0x01 != 0;
            reader.skip(6);
            via.viamode = reader.read_u8();
            for diameter in &mut via.diameter_by_layer {
                *diameter = reader.read_kicad_unit();
            }
        }
        if subrecord1 >= 246 {
            reader.skip(38);
            via.soldermask_expansion_linked = reader.read_u8() & 0x01 != 0;
            via.soldermask_expansion_back = reader.read_kicad_unit();
            if via.soldermask_expansion_linked {
                via.soldermask_expansion_back = via.soldermask_expansion_front;
            }
        }
        if subrecord1 >= 307 {
            reader.skip(45);
            via.pos_tolerance = reader.read_kicad_unit();
            via.neg_tolerance = reader.read_kicad_unit();
        }
        reader.skip_subrecord();
        parsed(reader, "Vias6 stream was not parsed correctly")?;
        Ok(via)
    }
}

#[derive(Debug, Clone)]
pub struct ATrack6 {
    pub is_locked: bool,
    pub is_keepout: bool,
    pub is_polygonoutline: bool,
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub net: u16,
    pub component: u16,
    pub polygon: u16,
    pub subpolyindex: u16,
    pub keepoutrestrictions: u8,
    pub unionindex: u32,
    pub start: V2,
    pub end: V2,
    pub width: i32,
}

impl ATrack6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<ATrack6, IoError> {
        check_record(reader, record::TRACK, "Tracks6 stream has invalid recordtype")?;
        reader.read_and_set_subrecord_length();
        let layer_v6 = u32::from(reader.read_u8());
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let is_keepout = flags2 == 2;
        let net = reader.read_u16();
        let polygon = reader.read_u16();
        let component = reader.read_u16();
        reader.skip(4);
        let start = reader.read_vector2i_pos();
        let end = reader.read_vector2i_pos();
        let width = reader.read_kicad_unit();
        let subpolyindex = reader.read_u16();
        reader.skip(1);
        let remaining = reader.get_remaining_subrecord_bytes();
        let (mut unionindex, mut layer_v7) = (0, layer::UNKNOWN);
        if remaining >= 9 {
            unionindex = reader.read_u32();
            reader.skip(1);
            layer_v7 = reader.read_u32();
        }
        let keepoutrestrictions = keepout_restrictions(reader, remaining, is_keepout);
        reader.skip_subrecord();
        parsed(reader, "Tracks6 stream was not parsed correctly")?;
        Ok(ATrack6 {
            is_locked: flags1 & 0x04 == 0,
            is_keepout,
            is_polygonoutline: flags1 & 0x02 != 0,
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            net,
            component,
            polygon,
            subpolyindex,
            keepoutrestrictions,
            unionindex,
            start,
            end,
            width,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrokeFontType {
    Default,
    SansSerif,
    Serif,
    Other(u16),
}

#[derive(Debug, Clone)]
pub struct AText6 {
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub component: u16,
    pub position: V2,
    pub height: i32,
    pub rotation: f64,
    pub strokewidth: i32,
    pub strokefonttype: StrokeFontType,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_mirrored: bool,
    pub is_inverted: bool,
    pub is_inverted_rect: bool,
    pub is_frame: bool,
    pub is_offset_border: bool,
    pub is_justification_valid: bool,
    pub margin_border_width: i32,
    pub textbox_rect_width: i32,
    pub textbox_rect_height: i32,
    pub text_offset_width: i32,
    pub textbox_rect_justification: i32,
    pub widestring_index: u32,
    pub is_comment: bool,
    pub is_designator: bool,
    pub fonttype: u8,
    pub fontname: String,
    pub barcode_fontname: String,
    pub barcode_margin: V2,
    pub barcode_type: u8,
    pub barcode_inverted: bool,
    pub barcode_name: String,
    pub barcode_show_text: bool,
    pub text: String,
}

fn utf16_font_name(data: &[u8; 64]) -> String {
    let units: Vec<u16> = data.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let decoded = String::from_utf16(&units).unwrap_or_default();
    decoded.split('\0').next().unwrap_or("").to_string()
}

impl AText6 {
    pub fn read(reader: &mut AltiumBinaryParser, string_table: &BTreeMap<u32, String>) -> Result<AText6, IoError> {
        check_record(reader, record::TEXT, "Texts6 stream has invalid recordtype")?;
        let subrecord1 = reader.read_and_set_subrecord_length();
        let layer_v6 = u32::from(reader.read_u8());
        reader.skip(6);
        let component = reader.read_u16();
        reader.skip(4);
        let position = reader.read_vector2i_pos();
        let height = reader.read_kicad_unit();
        let strokefonttype = match reader.read_u16() {
            1 => StrokeFontType::Default,
            2 => StrokeFontType::SansSerif,
            3 => StrokeFontType::Serif,
            other => StrokeFontType::Other(other),
        };
        let rotation = reader.read_f64();
        let is_mirrored = reader.read_u8() != 0;
        let strokewidth = reader.read_kicad_unit();
        let mut text = AText6 {
            layer_v6,
            layer_v7: layer::UNKNOWN,
            layer: layer::UNKNOWN,
            component,
            position,
            height,
            rotation,
            strokewidth,
            strokefonttype,
            is_bold: false,
            is_italic: false,
            is_mirrored,
            is_inverted: false,
            is_inverted_rect: false,
            is_frame: false,
            is_offset_border: false,
            is_justification_valid: false,
            margin_border_width: 0,
            textbox_rect_width: 0,
            textbox_rect_height: 0,
            text_offset_width: 0,
            textbox_rect_justification: super::parser_pcb::text_position::CENTER_CENTER,
            widestring_index: 0,
            is_comment: false,
            is_designator: false,
            fonttype: text_type::STROKE,
            fontname: String::new(),
            barcode_fontname: String::new(),
            barcode_margin: V2::new(0, 0),
            barcode_type: super::parser_pcb::barcode_type::CODE39,
            barcode_inverted: false,
            barcode_name: String::new(),
            barcode_show_text: false,
            text: String::new(),
        };
        if subrecord1 < 123 {
            reader.skip_subrecord();
            return Ok(text);
        }
        text.is_comment = reader.read_u8() != 0;
        text.is_designator = reader.read_u8() != 0;
        reader.skip(1);
        text.fonttype = reader.read_u8();
        text.is_bold = reader.read_u8() != 0;
        text.is_italic = reader.read_u8() != 0;
        let mut font_data = [0u8; 64];
        reader.read_bytes(&mut font_data);
        text.fontname = utf16_font_name(&font_data);
        text.is_inverted = reader.read_u8() != 0;
        text.margin_border_width = reader.read_kicad_unit();
        text.widestring_index = reader.read_u32();
        reader.skip(4);
        text.is_inverted_rect = reader.read_u8() != 0;
        text.textbox_rect_width = reader.read_kicad_unit();
        text.textbox_rect_height = reader.read_kicad_unit();
        text.textbox_rect_justification = i32::from(reader.read_u8());
        text.text_offset_width = reader.read_kicad_unit();
        let remaining = reader.get_remaining_subrecord_bytes();
        if remaining >= 93 {
            reader.read_vector2i_size();
            text.barcode_margin = reader.read_vector2i_size();
            reader.read_kicad_unit();
            text.barcode_type = reader.read_u8();
            reader.read_u8();
            text.barcode_inverted = reader.read_u8() != 0;
            text.fonttype = reader.read_u8();
            reader.read_bytes(&mut font_data);
            text.barcode_fontname = utf16_font_name(&font_data);
            reader.read_u8();
            text.layer_v7 = reader.read_u32();
        }
        if remaining >= 103 {
            text.is_frame = reader.read_u8() != 0;
            text.is_offset_border = reader.read_u8() != 0;
            reader.skip(8);
        } else {
            text.is_frame = text.textbox_rect_height != 0 && text.textbox_rect_width != 0;
            text.is_offset_border = false;
        }
        text.is_justification_valid = remaining >= 115 && reader.read_u8() != 0;
        reader.skip_subrecord();
        reader.read_and_set_subrecord_length();
        text.text = match string_table.get(&text.widestring_index) {
            Some(entry) => entry.clone(),
            None => reader.read_wx_string(),
        };
        text.text = text.text.replace("\r\n", "\n");
        reader.skip_subrecord();
        if text.fonttype != text_type::STROKE {
            text.is_inverted = false;
            text.is_inverted_rect = false;
        }
        text.layer = altium_versioned_layer(text.layer_v6, text.layer_v7);
        parsed(reader, "Texts6 stream was not parsed correctly")?;
        Ok(text)
    }
}

#[derive(Debug, Clone)]
pub struct AFill6 {
    pub is_locked: bool,
    pub is_keepout: bool,
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub component: u16,
    pub net: u16,
    pub keepoutrestrictions: u8,
    pub pos1: V2,
    pub pos2: V2,
    pub rotation: f64,
}

impl AFill6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AFill6, IoError> {
        check_record(reader, record::FILL, "Fills6 stream has invalid recordtype")?;
        reader.read_and_set_subrecord_length();
        let layer_v6 = u32::from(reader.read_u8());
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let is_keepout = flags2 == 2;
        let net = reader.read_u16();
        reader.skip(2);
        let component = reader.read_u16();
        reader.skip(4);
        let pos1 = reader.read_vector2i_pos();
        let pos2 = reader.read_vector2i_pos();
        let rotation = reader.read_f64();
        let remaining = reader.get_remaining_subrecord_bytes();
        let mut layer_v7 = layer::UNKNOWN;
        if remaining >= 9 {
            reader.skip(5);
            layer_v7 = reader.read_u32();
        }
        let keepoutrestrictions = keepout_restrictions(reader, remaining, is_keepout);
        reader.skip_subrecord();
        parsed(reader, "Fills6 stream was not parsed correctly")?;
        Ok(AFill6 {
            is_locked: flags1 & 0x04 == 0,
            is_keepout,
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            component,
            net,
            keepoutrestrictions,
            pos1,
            pos2,
            rotation,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ARegion6 {
    pub is_locked: bool,
    pub is_teardrop: bool,
    pub is_keepout: bool,
    pub is_shapebased: bool,
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub net: u16,
    pub component: u16,
    pub polygon: u16,
    pub subpolyindex: u16,
    pub keepoutrestrictions: u8,
    pub holecount: u16,
    pub kind: AltiumRegionKind,
    pub outline: Vec<AltiumVertice>,
    pub holes: Vec<Vec<AltiumVertice>>,
}

impl ARegion6 {
    pub fn read(reader: &mut AltiumBinaryParser, extended_vertices: bool, log: &mut Log) -> Result<ARegion6, IoError> {
        check_record(reader, record::REGION, "Regions6 stream has invalid recordtype")?;
        reader.read_and_set_subrecord_length();
        let layer_v6 = u32::from(reader.read_u8());
        let flags1 = reader.read_u8();
        let flags2 = reader.read_u8();
        let net = reader.read_u16();
        let polygon = reader.read_u16();
        let component = reader.read_u16();
        reader.skip(5);
        let holecount = reader.read_u16();
        reader.skip(2);
        let props = reader.read_properties();
        if props.is_empty() {
            return Err(IoError::new("Regions6 stream has empty properties"));
        }
        let layer_v7 = altium_layer_from_name(&read_string(&props, "V7_LAYER", ""), log);
        let pkind = read_int(&props, "KIND", 0);
        let is_cutout = read_bool(&props, "ISBOARDCUTOUT", false);
        let kind = match pkind {
            0 if is_cutout => AltiumRegionKind::BoardCutout,
            0 => AltiumRegionKind::Copper,
            1 => AltiumRegionKind::PolygonCutout,
            2 => AltiumRegionKind::DashedOutline,
            3 => AltiumRegionKind::Unknown3,
            4 => AltiumRegionKind::CavityDefinition,
            _ => AltiumRegionKind::Unknown,
        };
        let mut num_outline_vertices = reader.read_u32();
        if extended_vertices {
            num_outline_vertices = num_outline_vertices.wrapping_add(1);
        }
        let mut outline = Vec::new();
        for _ in 0..num_outline_vertices {
            if reader.has_parsing_error() {
                break;
            }
            if extended_vertices {
                let is_round = reader.read_u8() != 0;
                let position = reader.read_vector2i_pos();
                let center = reader.read_vector2i_pos();
                let radius = reader.read_kicad_unit();
                let startangle = reader.read_f64();
                let endangle = reader.read_f64();
                outline.push(AltiumVertice { is_round, radius, startangle, endangle, position, center });
            } else {
                let x = convert_to_kicad_unit(reader.read_f64());
                let y = convert_to_kicad_unit(-reader.read_f64());
                outline.push(AltiumVertice::at(V2::new(x, y)));
            }
        }
        let mut holes = Vec::with_capacity(usize::from(holecount));
        for _ in 0..holecount {
            let num_hole_vertices = reader.read_u32();
            let mut hole = Vec::new();
            for _ in 0..num_hole_vertices {
                if reader.has_parsing_error() {
                    break;
                }
                let x = convert_to_kicad_unit(reader.read_f64());
                let y = convert_to_kicad_unit(-reader.read_f64());
                hole.push(AltiumVertice::at(V2::new(x, y)));
            }
            holes.push(hole);
        }
        reader.skip_subrecord();
        parsed(reader, "Regions6 stream was not parsed correctly")?;
        Ok(ARegion6 {
            is_locked: flags1 & 0x04 == 0,
            is_teardrop: flags1 & 0x10 != 0,
            is_keepout: flags2 == 2,
            is_shapebased: read_bool(&props, "ISSHAPEBASED", false),
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            net,
            component,
            polygon,
            subpolyindex: read_int(&props, "SUBPOLYINDEX", i32::from(ALTIUM_POLYGON_NONE)) as u16,
            keepoutrestrictions: read_int(&props, "KEEPOUTRESTRICTIONS", i32::from(ALTIUM_KEEPOUT_ALL)) as u8,
            holecount,
            kind,
            outline,
            holes,
        })
    }
}

