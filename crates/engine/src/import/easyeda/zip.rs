// Port of KiCad 10.0.8's use of wxZipInputStream in the EasyEDA plugins: the entries of a zip archive, in archive
// order, with their names and inflated contents.

use crate::io_error::IoError;
use crate::project::zip::checksum_warning;
use miniz_oxide::inflate::decompress_to_vec;

pub struct ZipEntry {
    pub name: String,
    pub is_dir: bool,
    pub data: Vec<u8>,
    pub warning: Option<String>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn end_of_central_directory(bytes: &[u8]) -> Option<usize> {
    let lowest = bytes.len().saturating_sub(22 + 65535);
    (lowest..=bytes.len().checked_sub(22)?).rev().find(|&at| bytes[at..at + 4] == [0x50, 0x4b, 0x05, 0x06])
}

pub fn read_entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, IoError> {
    let corrupt = || IoError::new("Invalid zip archive");
    let eocd = end_of_central_directory(bytes).ok_or_else(corrupt)?;
    let count = u16_at(bytes, eocd + 10).ok_or_else(corrupt)?;
    let mut at = u32_at(bytes, eocd + 16).ok_or_else(corrupt)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if bytes.get(at..at + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err(corrupt());
        }
        let method = u16_at(bytes, at + 10).ok_or_else(corrupt)?;
        let checksum = u32_at(bytes, at + 16).ok_or_else(corrupt)?;
        let compressed_size = u32_at(bytes, at + 20).ok_or_else(corrupt)?;
        let size = u32_at(bytes, at + 24).ok_or_else(corrupt)?;
        let name_len = u16_at(bytes, at + 28).ok_or_else(corrupt)?;
        let extra_len = u16_at(bytes, at + 30).ok_or_else(corrupt)?;
        let comment_len = u16_at(bytes, at + 32).ok_or_else(corrupt)?;
        let local = u32_at(bytes, at + 42).ok_or_else(corrupt)?;
        let name_bytes = bytes.get(at + 46..at + 46 + name_len).ok_or_else(corrupt)?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        at += 46 + name_len + extra_len + comment_len;

        let local_name_len = u16_at(bytes, local + 26).ok_or_else(corrupt)?;
        let local_extra_len = u16_at(bytes, local + 28).ok_or_else(corrupt)?;
        let start = local + 30 + local_name_len + local_extra_len;
        let raw = bytes.get(start..start + compressed_size).ok_or_else(corrupt)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => decompress_to_vec(raw).map_err(|_| corrupt())?,
            _ => return Err(IoError::new(format!("Unsupported zip compression method {method}"))),
        };
        if data.len() != size {
            return Err(corrupt());
        }
        let warning = checksum_warning(&name, checksum as u32, &data, "file");
        entries.push(ZipEntry { is_dir: name.ends_with('/'), name, data, warning });
    }
    Ok(entries)
}
