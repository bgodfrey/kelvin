// Port of KiCad 10.0.8 thirdparty/compoundfilereader/compoundfilereader.h.

use std::collections::BTreeSet;
use std::fmt;

const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const HEADER_SIZE: usize = 512;
const ENTRY_SIZE: usize = 128;
const MAXREGSECT: usize = 0xFFFF_FFFA;
pub const NO_STREAM: u32 = 0xFFFF_FFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfbError {
    WrongFormat,
    FileCorrupted,
    InvalidArgument,
}

impl fmt::Display for CfbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CfbError::WrongFormat => "Wrong file format",
            CfbError::FileCorrupted => "File corrupted",
            CfbError::InvalidArgument => "",
        })
    }
}

impl std::error::Error for CfbError {}

pub type Result<T> = std::result::Result<T, CfbError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CfbEntry {
    pub id: u32,
    pub name: [u16; 32],
    pub name_len: u16,
    pub entry_type: u8,
    pub left_sibling_id: u32,
    pub right_sibling_id: u32,
    pub child_id: u32,
    pub start_sector_location: u32,
    pub size: u64,
}

impl CfbEntry {
    pub fn name_utf8(&self) -> String {
        let end = self.name.iter().position(|&c| c == 0).unwrap_or(self.name.len());
        String::from_utf16_lossy(&self.name[..end])
    }

    pub fn name_wstring(&self) -> String {
        let len = (self.name_len as usize / 2).saturating_sub(1).min(self.name.len());
        String::from_utf16_lossy(&self.name[..len])
    }

    fn has_valid_name(&self) -> bool {
        if self.name_len < 2 || self.name_len > 64 || !self.name_len.is_multiple_of(2) {
            return false;
        }
        self.name[self.name_len as usize / 2 - 1] == 0
    }
}

struct Header {
    major_version: u16,
    first_directory_sector_location: u32,
    mini_stream_cutoff_size: u32,
    first_mini_fat_sector_location: u32,
    first_difat_sector_location: u32,
    header_difat: [u32; 109],
}

pub struct CompoundFileReader {
    buffer: Vec<u8>,
    hdr: Header,
    sector_size: usize,
    minisector_size: usize,
    mini_stream_start_sector: usize,
}

fn u16_at(buffer: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([buffer[at], buffer[at + 1]])
}

fn u32_at(buffer: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(buffer[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(buffer: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(buffer[at..at + 8].try_into().expect("eight bytes"))
}

pub type EnumFilesCallback<'a> = dyn FnMut(&CfbEntry, &[u16], i32) -> Result<i32> + 'a;

impl CompoundFileReader {
    pub fn new(buffer: Vec<u8>) -> Result<CompoundFileReader> {
        if buffer.is_empty() {
            return Err(CfbError::InvalidArgument);
        }
        if buffer.len() < HEADER_SIZE || buffer[..8] != SIGNATURE {
            return Err(CfbError::WrongFormat);
        }
        let mut header_difat = [0u32; 109];
        for (i, slot) in header_difat.iter_mut().enumerate() {
            *slot = u32_at(&buffer, 76 + i * 4);
        }
        let hdr = Header {
            major_version: u16_at(&buffer, 26),
            first_directory_sector_location: u32_at(&buffer, 48),
            mini_stream_cutoff_size: u32_at(&buffer, 56),
            first_mini_fat_sector_location: u32_at(&buffer, 60),
            first_difat_sector_location: u32_at(&buffer, 68),
            header_difat,
        };
        let sector_size = if hdr.major_version == 3 { 512 } else { 4096 };
        let mut reader = CompoundFileReader { buffer, hdr, sector_size, minisector_size: 64, mini_stream_start_sector: 0 };
        if reader.buffer.len() < reader.sector_size * 3 {
            return Err(CfbError::FileCorrupted);
        }
        let root = reader.get_entry(0)?.ok_or(CfbError::FileCorrupted)?;
        reader.mini_stream_start_sector = root.start_sector_location as usize;
        Ok(reader)
    }

    pub fn get_entry(&self, entry_id: u32) -> Result<Option<CfbEntry>> {
        if entry_id == NO_STREAM {
            return Ok(None);
        }
        if self.buffer.len() / ENTRY_SIZE <= entry_id as usize {
            return Err(CfbError::InvalidArgument);
        }
        let (sector, offset) =
            self.locate_final_sector(self.hdr.first_directory_sector_location as usize, entry_id as usize * ENTRY_SIZE)?;
        let at = self.sector_offset_to_address(sector, offset)?;
        if at + ENTRY_SIZE > self.buffer.len() {
            return Err(CfbError::FileCorrupted);
        }
        let raw = &self.buffer[at..at + ENTRY_SIZE];
        let mut name = [0u16; 32];
        for (i, unit) in name.iter_mut().enumerate() {
            *unit = u16_at(raw, i * 2);
        }
        Ok(Some(CfbEntry {
            id: entry_id,
            name,
            name_len: u16_at(raw, 64),
            entry_type: raw[66],
            left_sibling_id: u32_at(raw, 68),
            right_sibling_id: u32_at(raw, 72),
            child_id: u32_at(raw, 76),
            start_sector_location: u32_at(raw, 116),
            size: u64_at(raw, 120),
        }))
    }

    pub fn get_root_entry(&self) -> Result<Option<CfbEntry>> {
        self.get_entry(0)
    }

    pub fn read_file(&self, entry: &CfbEntry, offset: usize, len: usize) -> Result<Vec<u8>> {
        if entry.size < offset as u64 || entry.size - (offset as u64) < len as u64 {
            return Err(CfbError::InvalidArgument);
        }
        if len > self.buffer.len() {
            return Err(CfbError::FileCorrupted);
        }
        let mut out = Vec::with_capacity(len);
        if entry.size < u64::from(self.hdr.mini_stream_cutoff_size) {
            self.read_mini_stream(entry.start_sector_location as usize, offset, len, &mut out)?;
        } else {
            self.read_stream(entry.start_sector_location as usize, offset, len, &mut out)?;
        }
        Ok(out)
    }

    pub fn is_stream(&self, entry: &CfbEntry) -> bool {
        entry.entry_type == 2
    }

    pub fn enum_files(&self, entry: &CfbEntry, max_level: i32, callback: &mut EnumFilesCallback) -> Result<()> {
        let mut visited = BTreeSet::new();
        visited.insert(entry.child_id);
        let child = self.get_entry(entry.child_id)?;
        self.enum_nodes(child, 0, max_level, &[], callback, &mut visited)
    }

    fn enum_nodes(
        &self,
        entry: Option<CfbEntry>,
        current_level: i32,
        max_level: i32,
        dir: &[u16],
        callback: &mut EnumFilesCallback,
        visited: &mut BTreeSet<u32>,
    ) -> Result<()> {
        if max_level > 0 && current_level >= max_level {
            return Ok(());
        }
        let Some(entry) = entry else { return Ok(()) };
        if !entry.has_valid_name() {
            return Err(CfbError::FileCorrupted);
        }
        if callback(&entry, dir, current_level + 1)? != 0 {
            return Ok(());
        }
        let child = self.get_entry(entry.child_id)?;
        if child.is_some() && visited.insert(entry.child_id) {
            let mut new_dir = dir.to_vec();
            if !dir.is_empty() {
                new_dir.push(u16::from(b'\n'));
            }
            new_dir.extend_from_slice(&entry.name[..entry.name_len as usize / 2 - 1]);
            self.enum_nodes(child, current_level + 1, max_level, &new_dir, callback, visited)?;
        }
        if entry.left_sibling_id != NO_STREAM && visited.insert(entry.left_sibling_id) {
            let left = self.get_entry(entry.left_sibling_id)?;
            self.enum_nodes(left, current_level, max_level, dir, callback, visited)?;
        }
        if entry.right_sibling_id != NO_STREAM && visited.insert(entry.right_sibling_id) {
            let right = self.get_entry(entry.right_sibling_id)?;
            self.enum_nodes(right, current_level, max_level, dir, callback, visited)?;
        }
        Ok(())
    }

    fn read_stream(&self, sector: usize, offset: usize, mut len: usize, out: &mut Vec<u8>) -> Result<()> {
        let (mut sector, mut offset) = self.locate_final_sector(sector, offset)?;
        while len > 0 {
            let src = self.sector_offset_to_address(sector, offset)?;
            let copylen = len.min(self.sector_size - offset);
            if self.buffer.len() < src + copylen {
                return Err(CfbError::FileCorrupted);
            }
            out.extend_from_slice(&self.buffer[src..src + copylen]);
            len -= copylen;
            sector = self.get_next_sector(sector)?;
            offset = 0;
        }
        Ok(())
    }

    fn read_mini_stream(&self, sector: usize, offset: usize, mut len: usize, out: &mut Vec<u8>) -> Result<()> {
        let (mut sector, mut offset) = self.locate_final_mini_sector(sector, offset)?;
        while len > 0 {
            let src = self.mini_sector_offset_to_address(sector, offset)?;
            let copylen = len.min(self.minisector_size - offset);
            if self.buffer.len() < src + copylen {
                return Err(CfbError::FileCorrupted);
            }
            out.extend_from_slice(&self.buffer[src..src + copylen]);
            len -= copylen;
            sector = self.get_next_mini_sector(sector)?;
            offset = 0;
        }
        Ok(())
    }

    fn parse_u32_at(&self, at: usize) -> Result<usize> {
        if at + 4 > self.buffer.len() {
            return Err(CfbError::FileCorrupted);
        }
        Ok(u32_at(&self.buffer, at) as usize)
    }

    fn get_next_sector(&self, sector: usize) -> Result<usize> {
        let entries_per_sector = self.sector_size / 4;
        let fat_sector_location = self.get_fat_sector_location(sector / entries_per_sector)?;
        self.parse_u32_at(self.sector_offset_to_address(fat_sector_location, sector % entries_per_sector * 4)?)
    }

    fn get_next_mini_sector(&self, mini_sector: usize) -> Result<usize> {
        let (sector, offset) = self.locate_final_sector(self.hdr.first_mini_fat_sector_location as usize, mini_sector * 4)?;
        self.parse_u32_at(self.sector_offset_to_address(sector, offset)?)
    }

    fn sector_offset_to_address(&self, sector: usize, offset: usize) -> Result<usize> {
        if sector >= MAXREGSECT
            || offset >= self.sector_size
            || self.buffer.len() as u64 <= self.sector_size as u64 * sector as u64 + self.sector_size as u64 + offset as u64
        {
            return Err(CfbError::FileCorrupted);
        }
        Ok(self.sector_size + self.sector_size * sector + offset)
    }

    fn mini_sector_offset_to_address(&self, sector: usize, offset: usize) -> Result<usize> {
        if sector >= MAXREGSECT
            || offset >= self.minisector_size
            || self.buffer.len() as u64 <= self.minisector_size as u64 * sector as u64 + offset as u64
        {
            return Err(CfbError::FileCorrupted);
        }
        let (sector, offset) = self.locate_final_sector(self.mini_stream_start_sector, sector * self.minisector_size + offset)?;
        self.sector_offset_to_address(sector, offset)
    }

    fn locate_final_sector(&self, mut sector: usize, mut offset: usize) -> Result<(usize, usize)> {
        while offset >= self.sector_size {
            offset -= self.sector_size;
            sector = self.get_next_sector(sector)?;
        }
        Ok((sector, offset))
    }

    fn locate_final_mini_sector(&self, mut sector: usize, mut offset: usize) -> Result<(usize, usize)> {
        while offset >= self.minisector_size {
            offset -= self.minisector_size;
            sector = self.get_next_mini_sector(sector)?;
        }
        Ok((sector, offset))
    }

    fn get_fat_sector_location(&self, mut fat_sector_number: usize) -> Result<usize> {
        if fat_sector_number < 109 {
            return Ok(self.hdr.header_difat[fat_sector_number] as usize);
        }
        fat_sector_number -= 109;
        let entries_per_sector = self.sector_size / 4 - 1;
        let mut difat_sector_location = self.hdr.first_difat_sector_location as usize;
        while fat_sector_number >= entries_per_sector {
            fat_sector_number -= entries_per_sector;
            let at = self.sector_offset_to_address(difat_sector_location, self.sector_size - 4)?;
            difat_sector_location = self.parse_u32_at(at)?;
        }
        self.parse_u32_at(self.sector_offset_to_address(difat_sector_location, fat_sector_number * 4)?)
    }
}
