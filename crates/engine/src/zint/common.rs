// Port of zint 2.15.0.9 backend/common.c (the parts that Code 39, Code 128, Data Matrix, QR Code, and Micro QR Code reach).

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

pub fn utf8_to_unicode_bmp(source: &[u8]) -> Result<Vec<u32>, super::ZintError> {
    let text = std::str::from_utf8(source).map_err(|_| super::error(240, "Corrupt Unicode data"))?;
    text.chars()
        .map(|c| u16::try_from(u32::from(c)).map(u32::from).map_err(|_| super::error(242, "Unicode sequences of more than 3 bytes not supported")))
        .collect()
}

pub fn is_digit(c: u32) -> bool {
    (u32::from(b'0')..=u32::from(b'9')).contains(&c)
}
