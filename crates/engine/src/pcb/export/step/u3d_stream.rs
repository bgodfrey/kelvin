// Port of KiCad 10.0.8 pcbnew/exporters/u3d/bit_stream_writer.cpp, context_manager.cpp, data_block.cpp and constants.cpp (Copyright (C) 2007 Ecma International, Apache-2.0).

const STATIC_FULL: u32 = 0x400;
const MAX_RANGE: u32 = STATIC_FULL + 0x3FFF;
const HALF_MASK: u32 = 0x8000;
const QUARTER_MASK: u32 = 0x4000;
const SWAP8: [u32; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];
const ELEPHANT: u32 = 0x1fff;
const MAXIMUM_SYMBOL_IN_HISTOGRAM: u32 = 0xffff;
const ARRAY_SIZE_INCREMENT: usize = 32;
const DATA_SIZE_INCREMENT: usize = 0x23F8;

pub const BLOCK_MODIFIER_CHAIN: u32 = 0xffffff14;
pub const BLOCK_GROUP_NODE: u32 = 0xffffff21;
pub const BLOCK_MODEL_NODE: u32 = 0xffffff22;
pub const BLOCK_LIGHT_NODE: u32 = 0xffffff23;
pub const BLOCK_MESH_DECLARATION: u32 = 0xffffff31;
pub const BLOCK_MESH_CONTINUATION: u32 = 0xffffff3b;
pub const BLOCK_SHADING_MODIFIER: u32 = 0xffffff45;
pub const BLOCK_LIGHT_RESOURCE: u32 = 0xffffff51;
pub const BLOCK_LIT_TEXTURE_SHADER: u32 = 0xffffff53;
pub const BLOCK_MATERIAL_RESOURCE: u32 = 0xffffff54;
pub const BLOCK_FILE_HEADER: u32 = 0x00443355;

pub struct DataBlock {
    pub block_type: u32,
    pub data_size: u32,
    pub data: Vec<u32>,
}

struct ContextManager {
    symbol_count: Vec<Vec<u32>>,
    cumulative_count: Vec<Vec<u32>>,
}

impl ContextManager {
    fn new() -> Self {
        Self { symbol_count: vec![Vec::new(); STATIC_FULL as usize], cumulative_count: vec![Vec::new(); STATIC_FULL as usize] }
    }

    fn add_symbol(&mut self, context: u32, symbol: u32) {
        if context < STATIC_FULL && context != 0 && symbol < MAXIMUM_SYMBOL_IN_HISTOGRAM {
            let cumulative = &mut self.cumulative_count[context as usize];
            let counts = &mut self.symbol_count[context as usize];
            let symbol = symbol as usize;
            if cumulative.len() <= symbol {
                let length = symbol + ARRAY_SIZE_INCREMENT;
                if cumulative.is_empty() {
                    *cumulative = vec![0; length];
                    cumulative[0] = 1;
                    *counts = vec![0; length];
                    counts[0] = 1;
                } else {
                    cumulative.resize(length, 0);
                    counts.resize(length, 0);
                }
            }
            if cumulative[0] >= ELEPHANT {
                let mut accumulated = 0u32;
                for index in (0..cumulative.len()).rev() {
                    counts[index] >>= 1;
                    accumulated = accumulated.wrapping_add(counts[index]);
                    cumulative[index] = accumulated;
                }
                counts[0] += 1;
                cumulative[0] += 1;
            }
            counts[symbol] += 1;
            for entry in &mut cumulative[..=symbol] {
                *entry += 1;
            }
        }
    }

    fn symbol_frequency(&self, context: u32, symbol: u32) -> u32 {
        if context < STATIC_FULL && context != 0 {
            self.symbol_count[context as usize].get(symbol as usize).copied().unwrap_or(u32::from(symbol == 0))
        } else {
            1
        }
    }

    fn cumulative_symbol_frequency(&self, context: u32, symbol: u32) -> u32 {
        if context < STATIC_FULL && context != 0 {
            let cumulative = &self.cumulative_count[context as usize];
            let total = cumulative.first().copied().unwrap_or(0);
            total.wrapping_sub(cumulative.get(symbol as usize).copied().unwrap_or(0))
        } else {
            symbol.wrapping_sub(1)
        }
    }

    fn total_symbol_frequency(&self, context: u32) -> u32 {
        if context < STATIC_FULL && context != 0 {
            self.cumulative_count[context as usize].first().copied().unwrap_or(1)
        } else if context == 0 {
            256
        } else {
            context - STATIC_FULL
        }
    }
}

pub struct BitStreamWriter {
    contexts: ContextManager,
    high: u32,
    low: u32,
    underflow: u32,
    compressed: bool,
    data: Vec<u32>,
    position: usize,
    local: u32,
    local_next: u32,
    bit_offset: u32,
}

impl BitStreamWriter {
    pub fn new() -> Self {
        Self { contexts: ContextManager::new(), high: 0xFFFF, low: 0, underflow: 0, compressed: false, data: vec![0; DATA_SIZE_INCREMENT], position: 0, local: 0, local_next: 0, bit_offset: 0 }
    }

    pub fn write_u8(&mut self, value: u8) {
        let symbol = u32::from(value);
        let swapped = (SWAP8[(symbol & 0xf) as usize] << 4) | SWAP8[(symbol >> 4) as usize];
        self.write_symbol(0, swapped);
    }

    pub fn write_u16(&mut self, value: u16) {
        value.to_le_bytes().into_iter().for_each(|byte| self.write_u8(byte));
    }

    pub fn write_u32(&mut self, value: u32) {
        value.to_le_bytes().into_iter().for_each(|byte| self.write_u8(byte));
    }

    pub fn write_u64(&mut self, value: u64) {
        value.to_le_bytes().into_iter().for_each(|byte| self.write_u8(byte));
    }

    pub fn write_f32(&mut self, value: f32) {
        self.write_u32(value.to_bits());
    }

    pub fn write_f64(&mut self, value: f64) {
        self.write_u64(value.to_bits());
    }

    pub fn write_compressed_u32(&mut self, context: u32, value: u32) {
        self.compressed = true;
        if context != 0 && context < MAX_RANGE {
            if self.write_symbol(context, value) {
                self.write_u32(value);
                self.contexts.add_symbol(context, value.wrapping_add(1));
            }
        } else {
            self.write_u32(value);
        }
    }

    pub fn write_string(&mut self, text: &str) {
        self.write_u16(text.len() as u16);
        for byte in text.bytes() {
            self.write_u8(byte);
        }
    }

    fn bit_count(&self) -> u32 {
        ((self.position as u32) << 5) + self.bit_offset
    }

    fn align_to_byte(&mut self) {
        let remainder = (8 - (self.bit_count() & 7)) & 7;
        self.bit_offset += remainder;
        if self.bit_offset >= 32 {
            self.bit_offset -= 32;
            self.increment_position();
        }
    }

    pub fn align_to_4_byte(&mut self) {
        if self.bit_offset > 0 {
            self.bit_offset = 0;
            self.increment_position();
        }
    }

    pub fn write_data_block(&mut self, block: &DataBlock) {
        let words = block.data_size.div_ceil(4) as usize;
        self.write_u32(block.block_type);
        self.write_u32(block.data_size);
        self.write_u32(0);
        for index in 0..words {
            self.write_u32(block.data[index]);
        }
    }

    pub fn into_data_block(mut self, block_type: u32) -> DataBlock {
        if self.compressed {
            self.write_u32(0);
        }
        self.align_to_byte();
        let bytes = ((self.position as u32) << 2) + (self.bit_offset >> 3);
        self.data[self.position] = self.local;
        self.data[self.position + 1] = self.local_next;
        DataBlock { block_type, data_size: bytes, data: self.data }
    }

    fn write_symbol(&mut self, context: u32, symbol: u32) -> bool {
        let mut symbol = symbol.wrapping_add(1);
        let mut escape = false;
        let total = self.contexts.total_symbol_frequency(context);
        let mut cumulative = self.contexts.cumulative_symbol_frequency(context, symbol);
        let mut frequency = self.contexts.symbol_frequency(context, symbol);
        if frequency == 0 {
            symbol = 0;
            cumulative = self.contexts.cumulative_symbol_frequency(context, symbol);
            frequency = self.contexts.symbol_frequency(context, symbol);
        }
        if symbol == 0 {
            escape = true;
        }
        let range = self.high.wrapping_add(1).wrapping_sub(self.low);
        self.high = self.low.wrapping_sub(1).wrapping_add(range.wrapping_mul(cumulative.wrapping_add(frequency)) / total);
        self.low = self.low.wrapping_add(range.wrapping_mul(cumulative) / total);
        self.contexts.add_symbol(context, symbol);
        let mut bit = self.low >> 15;
        while (self.high & HALF_MASK) == (self.low & HALF_MASK) {
            self.high &= !HALF_MASK;
            self.high = self.high.wrapping_add(self.high.wrapping_add(1));
            self.write_bit(bit);
            while self.underflow > 0 {
                self.underflow -= 1;
                self.write_bit(!bit & 1);
            }
            self.low &= !HALF_MASK;
            self.low = self.low.wrapping_add(self.low);
            bit = self.low >> 15;
        }
        while (self.high & QUARTER_MASK) == 0 && (self.low & QUARTER_MASK) == QUARTER_MASK {
            self.high &= !HALF_MASK;
            self.high <<= 1;
            self.low <<= 1;
            self.high |= HALF_MASK;
            self.high |= 1;
            self.low &= !HALF_MASK;
            self.underflow += 1;
        }
        escape
    }

    fn write_bit(&mut self, bit: u32) {
        let bit = bit & 1;
        self.local &= !(1 << self.bit_offset);
        self.local |= bit << self.bit_offset;
        self.bit_offset += 1;
        if self.bit_offset >= 32 {
            self.bit_offset -= 32;
            self.increment_position();
        }
    }

    fn increment_position(&mut self) {
        self.position += 1;
        if self.position + 2 > self.data.len() {
            self.data.resize(self.position + 2 + DATA_SIZE_INCREMENT, 0);
        }
        self.data[self.position - 1] = self.local;
        self.local = self.local_next;
        self.local_next = self.data[self.position + 1];
    }
}
