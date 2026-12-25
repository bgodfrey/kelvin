// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/convert/allegro_parser.cpp: ParseBlock_0x03, 0x0C, 0x1C, 0x2D, 0x30 and 0x36.

use crate::io_error::IoError;
use super::block_types::*;
use super::blocks::{decode_pad_type, layer_key_next, text_properties, BlockParser, Parsed, V172, V174};
use super::stream::{alt_hex, R};
use super::structs::FmtVer;

impl BlockParser<'_, '_> {
    pub(super) fn block_0x03(&mut self, offset: usize) -> R<Parsed> {
        let s = &mut *self.stream;
        s.skip(1)?;
        let hdr1 = s.read_u16()?;
        let key = s.read_u32()?;
        let next = s.read_u32()?;
        self.skip_if(V172, 1)?;
        let s = &mut *self.stream;
        let sub_type = s.read_u8()?;
        let hdr2 = s.read_u8()?;
        let size = s.read_u16()?;
        self.skip_if(V172, 1)?;
        let s = &mut *self.stream;
        let substruct = match sub_type {
            0x65 => Substruct::Other,
            0x64 | 0x66 | 0x67 | 0x6A => Substruct::Word(s.read_u32()?),
            0x69 => Substruct::Pair([s.read_u32()?, s.read_u32()?]),
            0x68 | 0x6B | 0x6D | 0x6E | 0x6F | 0x71 | 0x73 | 0x78 => Substruct::Text(s.read_string_fixed(usize::from(size), true)?),
            0x6C => {
                let count = s.read_u32()?;
                if count > 1_000_000 {
                    return Err(IoError::new(format!("Block 0x03 subtype 0x6C entry count {count} exceeds limit at offset {}", alt_hex(s.position() as u64, 10))));
                }
                s.skip_u32(count as usize)?;
                Substruct::Other
            }
            0x70 | 0x74 => {
                let x0 = usize::from(s.read_u16()?);
                let x1 = usize::from(s.read_u16()?);
                s.read_bytes(x1 + 4 * x0)?;
                Substruct::Other
            }
            0xF6 => {
                s.skip_u32(20)?;
                Substruct::Other
            }
            _ => match size {
                4 => Substruct::Word(s.read_u32()?),
                8 => Substruct::Pair([s.read_u32()?, s.read_u32()?]),
                _ => return Err(IoError::new(format!("Unknown substruct type {} with size {size}", alt_hex(u64::from(sub_type), 2)))),
            },
        };
        self.block(0x03, offset, key, next, Data::Field(Field { hdr1, sub_type, hdr2, size, substruct }))
    }

    pub(super) fn block_0x0c(&mut self, offset: usize) -> R<Parsed> {
        let ver = self.ver;
        let s = &mut *self.stream;
        let (layer, key, next) = layer_key_next(s)?;
        s.skip_u32(2)?;
        let (mut shape, mut drill_char) = (None, None);
        if ver < V172 {
            shape = Some(s.read_u8()?);
            drill_char = Some(s.read_u8()?);
            s.skip(2)?;
        }
        let (mut shape_16x, mut drill_chars) = (None, None);
        if ver >= V172 {
            shape_16x = Some(s.read_u32()?);
            drill_chars = Some(s.read_u32()?);
            s.skip_u32(1)?;
        }
        s.skip_u32(1)?;
        self.skip_if(FmtVer::V180, 1)?;
        let s = &mut *self.stream;
        let coords = [s.read_s32()?, s.read_s32()?];
        let size = [s.read_s32()?, s.read_s32()?];
        let group_ptr = s.read_u32()?;
        s.skip_u32(2)?;
        if ver >= V174 && ver < FmtVer::V180 {
            s.skip_u32(1)?;
        }
        self.block(0x0C, offset, key, next, Data::PinDef(PinDef { layer, shape, shape_16x, drill_char, drill_chars, coords, size, group_ptr }))
    }

    pub(super) fn block_0x1c(&mut self, offset: usize) -> R<Parsed> {
        let ver = self.ver;
        let s = &mut *self.stream;
        s.skip(1)?;
        let n = s.read_u8()?;
        s.skip(1)?;
        let key = s.read_u32()?;
        let next = s.read_u32()?;
        let pad_str = s.read_u32()?;
        let drill_size;
        let (slot_x, slot_y, layer_count, plated);
        let mut pad_kind = None;
        let mut drill_chars = None;
        let mut drill_char_16x = None;
        if ver < V172 {
            drill_size = s.read_u32()?;
            s.skip_u32(5)?;
            s.skip(1)?;
            let flags = s.read_u8()?;
            drill_char_16x = Some(s.read_u8()?);
            s.skip(1)?;
            s.skip(2)?;
            s.skip(2 + 2)?;
            layer_count = usize::from(s.read_u16()?);
            s.skip_u32(4)?;
            s.skip_u32(1)?;
            slot_x = s.read_u32()?;
            slot_y = s.read_u32()?;
            s.skip_u32(1)?;
            if ver >= FmtVer::V165 {
                s.skip_u32(1)?;
            }
            plated = flags & 0x01 != 0;
        } else {
            s.skip_u32(3)?;
            let pad_type_and_a = s.read_u8()?;
            pad_kind = Some(decode_pad_type(pad_type_and_a)?);
            s.skip(1)?;
            let flags = s.read_u8()?;
            s.skip(1)?;
            s.skip_u32(2)?;
            s.skip(2 + 2)?;
            layer_count = usize::from(s.read_u16()?);
            s.skip(2)?;
            s.skip_u32(2)?;
            s.skip_u32(2)?;
            drill_size = s.read_u32()?;
            s.skip_u32(2)?;
            slot_x = s.read_u32()?;
            slot_y = s.read_u32()?;
            s.skip_u32(2)?;
            s.skip_u32(3)?;
            drill_chars = Some(s.read_u32()?);
            s.skip_u32(21)?;
            if ver >= FmtVer::V180 {
                s.skip_u32(8)?;
            }
            plated = flags & 0x20 != 0;
        }
        let num_fixed_comp_entries = if ver < FmtVer::V165 {
            10
        } else if ver < V172 {
            11
        } else {
            21
        };
        let num_comps_per_layer = if ver < V172 { 3 } else { 4 };
        let n_comps = num_fixed_comp_entries + layer_count * num_comps_per_layer;
        let mut components = Vec::with_capacity(n_comps);
        for index in 0..n_comps {
            let s = &mut *self.stream;
            let kind = s.read_u8()?;
            s.skip(3)?;
            if ver >= V172 {
                s.skip_u32(1)?;
            }
            let w = s.read_s32()?;
            let h = s.read_s32()?;
            let z1 = if ver >= V172 { Some(s.read_s32()?) } else { None };
            let x3 = s.read_s32()?;
            let x4 = s.read_s32()?;
            let shape_ptr;
            if ver >= V172 {
                s.skip_u32(1)?;
                shape_ptr = s.read_u32()?;
            } else {
                shape_ptr = s.read_u32()?;
                if index + 1 < n_comps {
                    s.skip_u32(1)?;
                }
            }
            components.push(PadstackComponent { kind, w, h, z1, x3, x4, shape_ptr });
        }
        self.stream.skip_u32(usize::from(n) * if ver < V172 { 8 } else { 10 })?;
        self.block(
            0x1C,
            offset,
            key,
            next,
            Data::Padstack(Padstack {
                pad_str,
                n,
                drill_size,
                slot_x,
                slot_y,
                layer_count,
                plated,
                pad_kind,
                drill_chars,
                drill_char_16x,
                components,
                num_fixed_comp_entries,
                num_comps_per_layer,
            }),
        )
    }

    pub(super) fn block_0x2d(&mut self, offset: usize) -> R<Parsed> {
        let ver = self.ver;
        let s = &mut *self.stream;
        s.skip(1)?;
        let layer = s.read_u8()?;
        s.skip(1)?;
        let key = s.read_u32()?;
        let next = s.read_u32()?;
        self.skip_if(V172, 1)?;
        let inst_ref_16x = self.read_if_lt(V172)?.unwrap_or(0);
        self.stream.skip(4)?;
        self.skip_if(V172, 1)?;
        let s = &mut *self.stream;
        let flags = s.read_u32()?;
        let rotation = s.read_u32()?;
        let coord_x = s.read_s32()?;
        let coord_y = s.read_s32()?;
        let inst_ref = if ver >= V172 { s.read_u32()? } else { 0 };
        let graphic_ptr = s.read_u32()?;
        let first_pad_ptr = s.read_u32()?;
        let text_ptr = s.read_u32()?;
        let assembly_ptr = s.read_u32()?;
        let areas_ptr = s.read_u32()?;
        s.skip_u32(2)?;
        self.block(
            0x2D,
            offset,
            key,
            next,
            Data::FootprintInst(FootprintInst { layer, flags, rotation, coord_x, coord_y, inst_ref, inst_ref_16x, graphic_ptr, first_pad_ptr, text_ptr, assembly_ptr, areas_ptr }),
        )
    }

    pub(super) fn block_0x30(&mut self, offset: usize) -> R<Parsed> {
        let ver = self.ver;
        let s = &mut *self.stream;
        let (layer, key, next) = layer_key_next(s)?;
        self.skip_if(V172, 2)?;
        let font = if ver >= V172 { Some(text_properties(self.stream)?) } else { None };
        self.skip_if(V172, 1)?;
        self.skip_if(V174, 1)?;
        let str_graphic_ptr = self.stream.read_u32()?;
        let ptr_group_17x = self.read_if_ge(V172)?;
        self.skip_if_below(V172, 1)?;
        let font_16x = if ver < V172 { Some(text_properties(self.stream)?) } else { None };
        self.skip_if(V172, 1)?;
        let s = &mut *self.stream;
        let coords_x = s.read_u32()?;
        let coords_y = s.read_u32()?;
        s.skip_u32(1)?;
        let rotation = s.read_u32()?;
        let ptr_group_16x = self.read_if_lt(V172)?;
        self.block(
            0x30,
            offset,
            key,
            next,
            Data::StrWrapper(StrWrapper { layer, font, font_16x, str_graphic_ptr, ptr_group_17x, ptr_group_16x, coords_x, coords_y, rotation }),
        )
    }

    pub(super) fn block_0x36(&mut self, offset: usize) -> R<Parsed> {
        let ver = self.ver;
        let s = &mut *self.stream;
        s.skip(1)?;
        let code = s.read_u16()?;
        let key = s.read_u32()?;
        let next = s.read_u32()?;
        self.skip_if(V172, 1)?;
        let s = &mut *self.stream;
        let num_items = s.read_u32()?;
        let count = s.read_u32()?;
        s.skip_u32(2)?;
        self.skip_if(V174, 1)?;
        let s = &mut *self.stream;
        if num_items > 1_000_000 {
            return Err(IoError::new(format!("Block 0x36 item count {num_items} exceeds limit at offset {}", alt_hex(s.position() as u64, 10))));
        }
        if count > num_items {
            return Err(IoError::new(format!("Block 0x36 filled count {count} exceeds capacity {num_items} at offset {}", alt_hex(s.position() as u64, 10))));
        }
        let mut font_defs = Vec::new();
        for index in 0..num_items {
            let keep = index < count;
            let s = &mut *self.stream;
            match code {
                0x02 => {
                    s.read_string_fixed(32, true)?;
                    s.skip_u32(14)?;
                    if ver >= FmtVer::V164 {
                        s.skip_u32(3)?;
                    }
                    if ver >= V172 {
                        s.skip_u32(2)?;
                    }
                }
                0x03 => {
                    if ver >= V172 {
                        s.read_string_fixed(64, true)?;
                    } else {
                        s.read_string_fixed(32, true)?;
                    }
                    if ver >= V174 {
                        s.skip_u32(1)?;
                    }
                }
                0x05 => {
                    s.skip(28)?;
                    if ver >= FmtVer::V175 {
                        s.skip_u32(1)?;
                    }
                }
                0x06 => {
                    s.skip(2 + 1 + 1)?;
                    s.skip_u32(1)?;
                    if ver < V172 {
                        s.skip_u32(50)?;
                    }
                }
                0x08 => {
                    s.skip_u32(2)?;
                    let char_height = s.read_u32()?;
                    let char_width = s.read_u32()?;
                    if ver >= V174 && ver < FmtVer::V190 {
                        s.skip_u32(1)?;
                    }
                    s.skip_u32(3)?;
                    let stroke_width = s.read_u32()?;
                    if ver >= V172 {
                        s.skip_u32(8)?;
                    }
                    if keep {
                        font_defs.push(FontDef { char_height, char_width, stroke_width });
                    }
                }
                0x0B => s.skip(1016)?,
                0x0C => s.skip(232)?,
                0x0D => s.skip(200)?,
                0x0F => s.skip_u32(5)?,
                0x10 => {
                    s.skip(108)?;
                    if ver >= FmtVer::V180 {
                        s.skip_u32(1)?;
                    }
                }
                0x12 => s.skip(1052)?,
                _ => return Err(IoError::new(format!("Unknown substruct type {} in block 0x36", alt_hex(u64::from(code), 2)))),
            }
        }
        self.block(0x36, offset, key, next, Data::DefTable(DefTable { code, font_defs }))
    }
}

