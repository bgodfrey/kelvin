// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/convert/allegro_stream.h.

use crate::io_error::IoError;
pub type R<T> = Result<T, IoError>;

pub fn alt_hex(value: u64, width: usize) -> String {
    if value == 0 { "0".repeat(width) } else { format!("{value:#0width$x}") }
}

pub struct FileStream<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> FileStream<'a> {
    pub fn new(data: &'a [u8]) -> FileStream<'a> {
        FileStream { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn seek(&mut self, pos: usize) -> R<()> {
        if pos > self.data.len() {
            return Err(IoError::new(format!("Seek past end of file: offset {pos} exceeds file size {}", self.data.len())));
        }
        self.pos = pos;
        Ok(())
    }

    pub fn skip(&mut self, bytes: usize) -> R<()> {
        if bytes > self.data.len() - self.pos {
            return Err(IoError::new(format!("Skip past end of file at offset {}", self.pos)));
        }
        self.pos += bytes;
        Ok(())
    }

    pub fn read_bytes(&mut self, size: usize) -> R<&'a [u8]> {
        if size > self.data.len() || self.pos > self.data.len() - size {
            return Err(IoError::new(format!("Failed to read requested {size} bytes at offset {} (file size {})", self.pos, self.data.len())));
        }
        let bytes = &self.data[self.pos..self.pos + size];
        self.pos += size;
        Ok(bytes)
    }

    pub fn read_u8(&mut self) -> R<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_u16(&mut self) -> R<u16> {
        Ok(u16::from_le_bytes(self.read_bytes(2)?.try_into().expect("two bytes")))
    }

    pub fn read_u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.read_bytes(4)?.try_into().expect("four bytes")))
    }

    pub fn read_s32(&mut self) -> R<i32> {
        Ok(self.read_u32()? as i32)
    }

    pub fn skip_u32(&mut self, count: usize) -> R<()> {
        self.skip(4 * count)
    }

    pub fn get_u8(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    pub fn read_string(&mut self, round_to_next_u32: bool) -> R<Vec<u8>> {
        if self.pos > self.data.len() {
            return Err(IoError::new(format!("ReadString at invalid offset {} (file size {})", self.pos, self.data.len())));
        }
        let Some(length) = self.data[self.pos..].iter().position(|&byte| byte == 0) else {
            return Err(IoError::new(format!("Unterminated string at offset {}", self.pos)));
        };
        let text = self.data[self.pos..self.pos + length].to_vec();
        self.pos += length + 1;
        if round_to_next_u32 && !self.pos.is_multiple_of(4) {
            self.skip(4 - self.pos % 4)?;
        }
        Ok(text)
    }

    pub fn read_string_fixed(&mut self, length: usize, round_to_next_u32: bool) -> R<Vec<u8>> {
        if length > self.data.len() || self.pos > self.data.len() - length {
            return Err(IoError::new(format!("Failed to read fixed string of {length} bytes at offset {} (file size {})", self.pos, self.data.len())));
        }
        let raw = &self.data[self.pos..self.pos + length];
        let text = raw.iter().position(|&byte| byte == 0).map_or(raw, |end| &raw[..end]).to_vec();
        self.pos += length;
        if round_to_next_u32 && !self.pos.is_multiple_of(4) {
            self.skip(4 - self.pos % 4)?;
        }
        Ok(text)
    }

    pub fn read_allegro_float(&mut self) -> R<f64> {
        let high = u64::from(self.read_u32()?);
        let low = u64::from(self.read_u32()?);
        Ok(f64::from_bits((high << 32).wrapping_add(low)))
    }
}
