// Port of zint 2.15.0.9 backend/common.c (the parts that Code 39, Code 128, Data Matrix, QR Code, and Micro QR Code reach).

use super::utf8_table::UTF8D;
use super::Symbology;

pub struct Symbol {
    pub symbology: Symbology,
    pub option_1: i32,
    pub eci: i32,
    pub rows: usize,
    pub width: usize,
    pub height: f32,
    pub row_height: Vec<f32>,
    modules: Vec<Vec<bool>>,
}

impl Symbol {
    pub fn new(symbology: Symbology) -> Symbol {
        Symbol { symbology, option_1: -1, eci: 0, rows: 0, width: 0, height: 0.0, row_height: Vec::new(), modules: Vec::new() }
    }

    pub fn module_is_set(&self, y: usize, x: usize) -> bool {
        self.modules.get(y).and_then(|row| row.get(x)).copied().unwrap_or(false)
    }

    pub fn set_module(&mut self, y: usize, x: usize) {
        if self.modules.len() <= y {
            self.modules.resize(y + 1, Vec::new());
        }
        let row = &mut self.modules[y];
        if row.len() <= x {
            row.resize(x + 1, false);
        }
        row[x] = true;
    }

    pub fn set_row_height(&mut self, y: usize, value: f32) {
        if self.row_height.len() <= y {
            self.row_height.resize(y + 1, 0.0);
        }
        self.row_height[y] = value;
    }

    pub fn row_height_at(&self, y: usize) -> f32 {
        self.row_height.get(y).copied().unwrap_or(0.0)
    }

    pub fn expand(&mut self, data: &[u8]) {
        let row = self.rows;
        self.rows += 1;
        let mut writer = 0;
        let mut latch = true;
        for &digit in data {
            let num = (digit - b'0') as usize;
            for _ in 0..num {
                if latch {
                    self.set_module(row, writer);
                }
                writer += 1;
            }
            latch = !latch;
        }
        if writer > self.width {
            self.width = writer;
        }
    }

    pub fn set_height(&mut self, min_row_height: f32, default_height: f32) {
        let mut fixed_height = 0.0f32;
        let mut zero_count = 0;
        let rows = if self.rows != 0 { self.rows } else { 1 };
        for i in 0..rows {
            let h = self.row_height_at(i);
            if h != 0.0 {
                fixed_height += h;
            } else {
                zero_count += 1;
            }
        }
        if zero_count != 0 {
            let mut row_height = if self.height != 0.0 {
                (self.height - fixed_height) / zero_count as f32
            } else if default_height != 0.0 {
                default_height / zero_count as f32
            } else {
                min_row_height
            };
            if row_height < 0.5 {
                row_height = 0.5;
            }
            self.height = row_height * zero_count as f32 + fixed_height;
        } else {
            self.height = fixed_height;
        }
    }
}

pub fn decode_utf8(state: &mut u32, codep: &mut u32, byte: u8) -> u32 {
    let kind = UTF8D[byte as usize] as u32;
    *codep = if *state != 0 { (byte as u32 & 0x3f) | (*codep << 6) } else { (0xffu32 >> kind) & byte as u32 };
    *state = UTF8D[256 + *state as usize + kind as usize] as u32;
    *state
}

pub fn is_valid_utf8(source: &[u8]) -> bool {
    let (mut state, mut codepoint) = (0, 0);
    for &byte in source {
        if decode_utf8(&mut state, &mut codepoint, byte) == 12 {
            return false;
        }
    }
    state == 0
}

pub fn utf8_to_unicode_bmp(source: &[u8]) -> Result<Vec<u32>, super::ZintError> {
    let mut values = Vec::with_capacity(source.len());
    let (mut state, mut codepoint) = (0, 0);
    let mut bpos = 0;
    while bpos < source.len() {
        loop {
            decode_utf8(&mut state, &mut codepoint, source[bpos]);
            bpos += 1;
            if !(bpos < source.len() && state != 0 && state != 12) {
                break;
            }
        }
        if state != 0 {
            return Err(super::error(240, "Corrupt Unicode data"));
        }
        if codepoint > 0xffff {
            return Err(super::error(242, "Unicode sequences of more than 3 bytes not supported"));
        }
        values.push(codepoint);
    }
    Ok(values)
}

pub fn is_digit(c: u32) -> bool {
    (b'0' as u32..=b'9' as u32).contains(&c)
}

pub fn ctoi(source: u8) -> i32 {
    match source {
        b'0'..=b'9' => (source - b'0') as i32,
        b'A'..=b'F' => (source - b'A') as i32 + 10,
        b'a'..=b'f' => (source - b'a') as i32 + 10,
        _ => -1,
    }
}
