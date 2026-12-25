// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/convert/allegro_parser.cpp: the ParseBlock_0x.. functions and
// BLOCK_PARSER::ParseBlock.

use crate::io_error::IoError;
use super::block_types::*;
use super::stream::{alt_hex, FileStream, R};
use super::structs::{FmtVer, LayerInfo};

pub enum Parsed {
    EndOfObjects,
    Unknown,
    Block(Box<Block>),
}

pub struct BlockParser<'a, 'b> {
    pub stream: &'b mut FileStream<'a>,
    pub ver: FmtVer,
    pub x27_end: usize,
}

pub(super) fn layer_info(stream: &mut FileStream) -> R<LayerInfo> {
    Ok(LayerInfo { class: stream.read_u8()?, subclass: stream.read_u8()? })
}

fn key_next(stream: &mut FileStream) -> R<(u32, u32)> {
    stream.skip(3)?;
    Ok((stream.read_u32()?, stream.read_u32()?))
}

pub(super) fn layer_key_next(stream: &mut FileStream) -> R<(LayerInfo, u32, u32)> {
    stream.skip(1)?;
    Ok((layer_info(stream)?, stream.read_u32()?, stream.read_u32()?))
}

pub(super) fn decode_pad_type(value: u8) -> R<PadKind> {
    match value & 0xF0 {
        0x00 => Ok(PadKind::ThroughVia),
        0x10 => Ok(PadKind::Via),
        0x20 | 0xa0 => Ok(PadKind::SmdPin),
        0x30 => Ok(PadKind::Slot),
        0x80 => Ok(PadKind::Npth),
        _ => Err(IoError::new(format!("Unknown padstack type 0x{value:x}"))),
    }
}

pub(super) fn text_properties(stream: &mut FileStream) -> R<TextProperties> {
    let key = stream.read_u8()?;
    let flags = stream.read_u8()?;
    let alignment = match stream.read_u8()? {
        0x01 => TextAlignment::Left,
        0x02 => TextAlignment::Right,
        0x03 => TextAlignment::Center,
        _ => TextAlignment::Unknown,
    };
    let reversal = match stream.read_u8()? {
        0x00 => TextReversal::Straight,
        0x01 => TextReversal::Reversed,
        0x03 => TextReversal::Reversed3,
        _ => TextReversal::Unknown,
    };
    Ok(TextProperties { key, flags, alignment, reversal })
}

fn read_coords4(stream: &mut FileStream) -> R<[i32; 4]> {
    Ok([stream.read_s32()?, stream.read_s32()?, stream.read_s32()?, stream.read_s32()?])
}

pub(super) const V172: FmtVer = FmtVer::V172;
pub(super) const V174: FmtVer = FmtVer::V174;

impl BlockParser<'_, '_> {
    pub(super) fn skip_if(&mut self, minimum: FmtVer, words: usize) -> R<()> {
        if self.ver >= minimum {
            self.stream.skip_u32(words)?;
        }
        Ok(())
    }

    pub(super) fn skip_if_below(&mut self, maximum: FmtVer, words: usize) -> R<()> {
        if self.ver < maximum {
            self.stream.skip_u32(words)?;
        }
        Ok(())
    }

    pub(super) fn read_if_ge(&mut self, minimum: FmtVer) -> R<Option<u32>> {
        if self.ver >= minimum { Ok(Some(self.stream.read_u32()?)) } else { Ok(None) }
    }

    pub(super) fn read_if_lt(&mut self, maximum: FmtVer) -> R<Option<u32>> {
        if self.ver < maximum { Ok(Some(self.stream.read_u32()?)) } else { Ok(None) }
    }

    pub(super) fn block(&self, block_type: u8, offset: usize, key: u32, next: u32, data: Data) -> R<Parsed> {
        Ok(Parsed::Block(Box::new(Block { block_type, offset, key, next, data })))
    }

    pub fn parse_block(&mut self) -> R<Parsed> {
        let Some(block_type) = self.stream.get_u8() else { return Ok(Parsed::EndOfObjects) };
        let offset = self.stream.position();
        let ver = self.ver;
        match block_type {
            0x01 => {
                let s = &mut *self.stream;
                s.skip(1)?;
                s.skip(1)?;
                let sub_type = s.read_u8()?;
                let key = s.read_u32()?;
                let next = s.read_u32()?;
                let parent = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let width = s.read_u32()?;
                let (start_x, start_y, end_x, end_y) = (s.read_s32()?, s.read_s32()?, s.read_s32()?, s.read_s32()?);
                let (center_x, center_y, radius) = (s.read_allegro_float()?, s.read_allegro_float()?, s.read_allegro_float()?);
                s.skip_u32(4)?;
                self.block(block_type, offset, key, next, Data::Arc(Arc { sub_type, width, parent, start_x, start_y, end_x, end_y, center_x, center_y, radius }))
            }
            0x03 => self.block_0x03(offset),
            0x04 => {
                let s = &mut *self.stream;
                s.skip(1)?;
                s.skip(2)?;
                let key = s.read_u32()?;
                let next = s.read_u32()?;
                let net = s.read_u32()?;
                let conn_item = s.read_u32()?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::NetAssignment(NetAssignment { net, conn_item }))
            }
            0x05 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let net_assignment = s.read_u32()?;
                s.skip_u32(8)?;
                self.skip_if(V172, 2)?;
                let s = &mut *self.stream;
                let first_seg_ptr = s.read_u32()?;
                s.skip_u32(2)?;
                self.block(block_type, offset, key, next, Data::Track(Track { layer, net_assignment, first_seg_ptr }))
            }
            0x06 => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                let comp_device_type = s.read_u32()?;
                let symbol_name = s.read_u32()?;
                let first_inst_ptr = s.read_u32()?;
                s.skip_u32(2)?;
                let fields = s.read_u32()?;
                self.skip_if(V172, 1)?;
                self.block(block_type, offset, key, next, Data::Component(Component { comp_device_type, symbol_name, first_inst_ptr, fields }))
            }
            0x07 => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                self.skip_if(V172, 3)?;
                let fp_inst_ptr = self.stream.read_u32()?;
                self.skip_if_below(V172, 1)?;
                let s = &mut *self.stream;
                let ref_des_str_ptr = s.read_u32()?;
                s.skip_u32(3)?;
                let first_pad_ptr = s.read_u32()?;
                self.block(block_type, offset, key, next, Data::ComponentInst(ComponentInst { fp_inst_ptr, ref_des_str_ptr, first_pad_ptr }))
            }
            0x08 => {
                let s = &mut *self.stream;
                s.skip(1)?;
                s.skip(2)?;
                let key = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let str_ptr_16x = self.read_if_lt(V172)?;
                let next = self.stream.read_u32()?;
                let str_ptr = self.read_if_ge(V172)?;
                let pin_name_ptr = self.stream.read_u32()?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(1)?;
                self.block(block_type, offset, key, next, Data::PinNumber(PinNumber { str_ptr, str_ptr_16x, pin_name_ptr }))
            }
            0x09 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(4)?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(5)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x0A => {
                let s = &mut *self.stream;
                s.skip(1)?;
                layer_info(s)?;
                let key = s.read_u32()?;
                let next = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(4 + 4 + 5)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x0C => self.block_0x0c(offset),
            0x0D => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                let name_str_id = s.read_u32()?;
                let next = s.read_u32()?;
                self.skip_if(V174, 1)?;
                let s = &mut *self.stream;
                let coords_x = s.read_s32()?;
                let coords_y = s.read_s32()?;
                let pad_stack = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let flags = s.read_u32()?;
                let rotation = s.read_u32()?;
                self.block(block_type, offset, key, next, Data::PadDef(PadDef { name_str_id, coords_x, coords_y, pad_stack, flags, rotation }))
            }
            0x0E => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let fp_ptr = s.read_u32()?;
                s.skip_u32(3)?;
                self.skip_if(V172, 2)?;
                let s = &mut *self.stream;
                let coords = read_coords4(s)?;
                s.skip_u32(3)?;
                let rotation = s.read_u32()?;
                self.block(block_type, offset, key, next, Data::Rect0E(Rect0E { layer, fp_ptr, coords, rotation }))
            }
            0x0F => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V174, 1)?;
                if ver < FmtVer::V190 {
                    self.stream.skip(32)?;
                }
                self.skip_if(FmtVer::V190, 1)?;
                let next = self.read_if_ge(V172)?.unwrap_or(0);
                self.stream.skip_u32(3)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x10 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(1)?;
                self.skip_if(V174, 1)?;
                self.stream.skip_u32(5)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x11 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(1)?;
                let next = s.read_u32()?;
                s.skip_u32(2)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x12 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(4)?;
                self.skip_if(FmtVer::V165, 1)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x14 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let parent = s.read_u32()?;
                let flags = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let segment_ptr = s.read_u32()?;
                s.skip_u32(2)?;
                self.block(block_type, offset, key, next, Data::Graphic(Graphic { layer, parent, flags, segment_ptr }))
            }
            0x15..=0x17 => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                let parent = s.read_u32()?;
                let flags = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let width = s.read_u32()?;
                let (start_x, start_y, end_x, end_y) = (s.read_s32()?, s.read_s32()?, s.read_s32()?, s.read_s32()?);
                self.block(block_type, offset, key, next, Data::Segment(Segment { parent, flags, width, start_x, start_y, end_x, end_y }))
            }
            0x1B => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                let net_name = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let net_type = s.read_u32()?;
                let assignment = s.read_u32()?;
                let ratline = s.read_u32()?;
                let fields_ptr = s.read_u32()?;
                let match_group_ptr = s.read_u32()?;
                let model_ptr = s.read_u32()?;
                s.skip_u32(3)?;
                self.block(block_type, offset, key, next, Data::Net(Net { net_name, net_type, assignment, ratline, fields_ptr, match_group_ptr, model_ptr }))
            }
            0x1C => self.block_0x1c(offset),
            0x1D => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                let name_str_key = s.read_u32()?;
                let field_ptr = s.read_u32()?;
                let size_a = usize::from(s.read_u16()?);
                let size_b = usize::from(s.read_u16()?);
                let mut data_b = Vec::with_capacity(size_b);
                for _ in 0..size_b {
                    data_b.push(<[u8; 56]>::try_from(s.read_bytes(56)?).expect("56 bytes"));
                }
                for _ in 0..size_a {
                    s.read_bytes(256)?;
                }
                self.skip_if(V172, 1)?;
                self.block(block_type, offset, key, next, Data::ConstraintSet(ConstraintSet { name_str_key, field_ptr, data_b }))
            }
            0x1E => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                if ver >= FmtVer::V164 {
                    self.stream.skip(4)?;
                }
                let s = &mut *self.stream;
                s.skip_u32(1)?;
                let size = s.read_u32()? as usize;
                s.read_string_fixed(size, true)?;
                self.skip_if(V172, 1)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x1F => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                s.skip_u32(3)?;
                s.skip(2)?;
                let size = usize::from(s.read_u16()?);
                let substruct_size = if ver >= FmtVer::V175 {
                    size * 384 + 8
                } else if ver >= V172 {
                    size * 280 + 8
                } else if ver >= FmtVer::V162 {
                    size * 280 + 4
                } else {
                    size * 240 + 4
                };
                s.read_bytes(substruct_size)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x20 => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                s.skip_u32(7)?;
                self.skip_if(V174, 10)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x21 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let size = s.read_u32()?;
                if size < 12 {
                    return Err(IoError::new(format!("Block 0x21 size {size} too small (minimum 12) at offset {}", alt_hex(s.position() as u64, 10))));
                }
                let key = s.read_u32()?;
                s.read_bytes(size as usize - 12)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x22 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(8)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x23 => {
                let s = &mut *self.stream;
                s.skip(1)?;
                layer_info(s)?;
                let key = s.read_u32()?;
                let next = s.read_u32()?;
                s.skip_u32(2 + 3 + 5 + 4)?;
                self.skip_if(FmtVer::V164, 4)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x24 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let parent = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let coords = read_coords4(s)?;
                s.skip_u32(3)?;
                let rotation = s.read_u32()?;
                self.block(block_type, offset, key, next, Data::Rect24(Rect24 { layer, parent, coords, rotation }))
            }
            0x26 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                let member_ptr = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let group_ptr = s.read_u32()?;
                let const_ptr = s.read_u32()?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, 0, Data::MatchGroup(MatchGroup { member_ptr, group_ptr, const_ptr }))
            }
            0x27 => {
                let s = &mut *self.stream;
                if self.x27_end <= s.position() {
                    return Err(IoError::new(format!(
                        "Current offset {} is at or past the expected end of block 0x27 at {}",
                        alt_hex(s.position() as u64, 10),
                        alt_hex(self.x27_end as u64, 10)
                    )));
                }
                let total_bytes = self.x27_end - 1 - s.position();
                if total_bytes <= 3 {
                    s.skip(total_bytes)?;
                } else {
                    s.skip(3)?;
                    let payload = total_bytes - 3;
                    s.skip_u32(payload / 4)?;
                    if !payload.is_multiple_of(4) {
                        s.skip(payload % 4)?;
                    }
                }
                self.block(block_type, offset, 0, 0, Data::Other)
            }
            0x28 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                s.skip_u32(2)?;
                let unknown2 = self.read_if_ge(V172)?.unwrap_or(0);
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                s.skip_u32(2)?;
                let first_keepout_ptr = s.read_u32()?;
                let first_segment_ptr = s.read_u32()?;
                s.skip_u32(2)?;
                let table_ptr = self.read_if_ge(V172)?.unwrap_or(0);
                self.stream.skip_u32(1)?;
                let table_ptr_16x = self.read_if_lt(V172)?.unwrap_or(0);
                let coords = read_coords4(self.stream)?;
                self.block(block_type, offset, key, next, Data::Shape(Shape28 { layer, unknown2, first_keepout_ptr, first_segment_ptr, table_ptr, table_ptr_16x, coords }))
            }
            0x29 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(12)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x2A => {
                let s = &mut *self.stream;
                s.skip(1)?;
                let count = usize::from(s.read_u16()?);
                self.skip_if(V174, 1)?;
                let names = if ver < FmtVer::V165 {
                    let mut names = Vec::with_capacity(count);
                    for _ in 0..count {
                        names.push(self.stream.read_string_fixed(36, true)?);
                    }
                    LayerNames::Inline(names)
                } else {
                    let mut names = Vec::with_capacity(count);
                    for _ in 0..count {
                        let s = &mut *self.stream;
                        names.push(s.read_u32()?);
                        s.skip_u32(2)?;
                    }
                    LayerNames::Ref(names)
                };
                let key = self.stream.read_u32()?;
                self.block(block_type, offset, key, 0, Data::LayerList(LayerList { names }))
            }
            0x2B => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                let fp_str_ref = s.read_u32()?;
                s.skip_u32(1)?;
                s.skip_u32(4)?;
                let next = s.read_u32()?;
                let first_inst_ptr = s.read_u32()?;
                s.skip_u32(3)?;
                let sym_lib_path_ptr = s.read_u32()?;
                s.skip_u32(3)?;
                self.skip_if(FmtVer::V164, 1)?;
                self.skip_if(V172, 1)?;
                self.block(block_type, offset, key, next, Data::FootprintDef(FootprintDef { fp_str_ref, first_inst_ptr, sym_lib_path_ptr }))
            }
            0x2C => {
                let s = &mut *self.stream;
                s.skip(1)?;
                let sub_type = s.read_u16()?;
                let key = s.read_u32()?;
                let next = s.read_u32()?;
                self.skip_if(V172, 3)?;
                let string_ptr = self.stream.read_u32()?;
                self.skip_if_below(V172, 1)?;
                let s = &mut *self.stream;
                let ptr1 = s.read_u32()?;
                let ptr2 = s.read_u32()?;
                let ptr3 = s.read_u32()?;
                let flags = s.read_u32()?;
                self.block(block_type, offset, key, next, Data::Table(Table { sub_type, string_ptr, ptr1, ptr2, ptr3, flags }))
            }
            0x2D => self.block_0x2d(offset),
            0x2E => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                s.skip_u32(6)?;
                self.skip_if(V172, 1)?;
                self.block(block_type, offset, key, next, Data::Other)
            }
            0x2F => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(6)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x30 => self.block_0x30(offset),
            0x31 => {
                let s = &mut *self.stream;
                s.skip(1)?;
                let layer_code = s.read_u16()?;
                let key = s.read_u32()?;
                let wrapper_ptr = s.read_u32()?;
                let coords_x = s.read_u32()?;
                let coords_y = s.read_u32()?;
                s.skip(2)?;
                let length = usize::from(s.read_u16()?);
                self.skip_if(V174, 1)?;
                let value = self.stream.read_string_fixed(length, true)?;
                self.block(block_type, offset, key, 0, Data::SGraphic(SGraphic { layer_code, wrapper_ptr, coords_x, coords_y, value }))
            }
            0x32 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let net_ptr = s.read_u32()?;
                let flags = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let next_in_fp = s.read_u32()?;
                let parent_fp = s.read_u32()?;
                let track = s.read_u32()?;
                let pad_ptr = s.read_u32()?;
                s.skip_u32(1)?;
                let ratline = s.read_u32()?;
                let ptr_pin_number = s.read_u32()?;
                let next_in_comp_inst = s.read_u32()?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let name_text = s.read_u32()?;
                s.skip_u32(1)?;
                let coords = read_coords4(s)?;
                self.block(
                    block_type,
                    offset,
                    key,
                    next,
                    Data::PlacedPad(PlacedPad { layer, net_ptr, flags, next_in_fp, parent_fp, track, pad_ptr, ratline, ptr_pin_number, next_in_comp_inst, name_text, coords }),
                )
            }
            0x33 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                let net_ptr = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                self.stream.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let coords_x = s.read_s32()?;
                let coords_y = s.read_s32()?;
                let connection = s.read_u32()?;
                let padstack = s.read_u32()?;
                s.skip_u32(2 + 2)?;
                read_coords4(s)?;
                self.block(block_type, offset, key, next, Data::Via(Via { layer, net_ptr, coords_x, coords_y, connection, padstack }))
            }
            0x34 => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                s.skip_u32(1)?;
                self.skip_if(V172, 1)?;
                let s = &mut *self.stream;
                let flags = s.read_u32()?;
                let first_segment_ptr = s.read_u32()?;
                s.skip_u32(2)?;
                self.block(block_type, offset, key, next, Data::Keepout(Keepout { layer, flags, first_segment_ptr }))
            }
            0x35 => {
                let s = &mut *self.stream;
                s.skip(3 + 120)?;
                self.block(block_type, offset, 0, 0, Data::Other)
            }
            0x36 => self.block_0x36(offset),
            0x37 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                let group_ptr = s.read_u32()?;
                let next = s.read_u32()?;
                let capacity = s.read_u32()?;
                let count = s.read_u32()?;
                s.skip_u32(1)?;
                self.skip_if(V174, 1)?;
                let mut ptrs = Vec::with_capacity(100);
                for _ in 0..100 {
                    ptrs.push(self.stream.read_u32()?);
                }
                self.block(block_type, offset, key, next, Data::PtrArray(PtrArray { group_ptr, capacity, count, ptrs }))
            }
            0x38 => {
                let s = &mut *self.stream;
                let (key, next) = key_next(s)?;
                let layer_list = s.read_u32()?;
                if ver < FmtVer::V166 {
                    self.stream.read_string_fixed(20, true)?;
                }
                self.skip_if(FmtVer::V166, 2)?;
                self.stream.skip_u32(7)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::Film(Film { layer_list }))
            }
            0x39 => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                let parent = s.read_u32()?;
                let head = s.read_u32()?;
                s.skip(22 * 2)?;
                self.block(block_type, offset, key, 0, Data::FilmLayerList(FilmLayerList { parent, head }))
            }
            0x3A => {
                let s = &mut *self.stream;
                let (layer, key, next) = layer_key_next(s)?;
                s.skip_u32(1)?;
                self.skip_if(V174, 1)?;
                self.block(block_type, offset, key, next, Data::FilmListNode(FilmListNode { layer }))
            }
            0x3B => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let length = s.read_u32()? as usize;
                s.read_string_fixed(128, true)?;
                s.read_string_fixed(32, true)?;
                s.skip_u32(2)?;
                self.skip_if(V172, 1)?;
                self.stream.read_string_fixed(length, true)?;
                self.block(block_type, offset, 0, 0, Data::Other)
            }
            0x3C => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                self.skip_if(V174, 1)?;
                let s = &mut *self.stream;
                let entries = s.read_u32()?;
                if entries > 1_000_000 {
                    return Err(IoError::new(format!("Block 0x3C entry count {entries} exceeds limit at offset {}", alt_hex(s.position() as u64, 10))));
                }
                s.skip_u32(entries as usize)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x3E => {
                let s = &mut *self.stream;
                s.skip(3)?;
                let key = s.read_u32()?;
                s.skip_u32(9)?;
                self.block(block_type, offset, key, 0, Data::Other)
            }
            0x00 => Ok(Parsed::EndOfObjects),
            _ => Ok(Parsed::Unknown),
        }
    }
}

