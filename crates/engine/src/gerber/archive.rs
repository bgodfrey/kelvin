// Port of KiCad 10.0.8 gerbview/files.cpp (unarchiveFiles: the entries that wxZipInputStream gives, in archive order).

use super::GerberError;
use crate::project::zip::checksum_warning;

const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_CENTRAL: u32 = 0x0605_4b50;
const LOCAL_HEADER: u32 = 0x0403_4b50;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
    pub warning: Option<String>,
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, GerberError> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(truncated)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, GerberError> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(truncated)
}

fn truncated() -> GerberError {
    GerberError::Archive("the zip file is truncated".into())
}

pub fn zip_entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, GerberError> {
    read_entries(bytes, false)
}

impl ZipEntry {
    pub(crate) fn fabrication(bytes: &[u8]) -> Result<Vec<Self>, GerberError> {
        read_entries(bytes, true)
    }
}

fn read_entries(bytes: &[u8], fabrication: bool) -> Result<Vec<ZipEntry>, GerberError> {
    let end = (0..bytes.len().saturating_sub(21)).rev().find(|&at| u32_at(bytes, at).is_ok_and(|sig| sig == END_OF_CENTRAL)).ok_or_else(|| GerberError::Archive("not a zip file".into()))?;
    let count = u16_at(bytes, end + 10)? as usize;
    let mut at = u32_at(bytes, end + 16)? as usize;
    let directory = at;
    let mut next_local = 0;
    let mut remaining = 256 * 1024 * 1024usize;
    let invalid = || GerberError::Archive("invalid or oversized fabrication ZIP".into());
    if fabrication && (count == 0 || count > 256 || end + 22 != bytes.len() || u16_at(bytes, end + 20)? != 0
        || u32_at(bytes, end + 4)? != 0 || u16_at(bytes, end + 8)? as usize != count
        || directory + u32_at(bytes, end + 12)? as usize != end) {
        return Err(invalid());
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(bytes, at)? != CENTRAL_HEADER {
            return Err(GerberError::Archive("the zip directory is damaged".into()));
        }
        let method = u16_at(bytes, at + 10)?;
        let compressed = u32_at(bytes, at + 20)? as usize;
        let name_len = u16_at(bytes, at + 28)? as usize;
        let extra_len = u16_at(bytes, at + 30)? as usize;
        let comment_len = u16_at(bytes, at + 32)? as usize;
        let local = u32_at(bytes, at + 42)? as usize;
        let size = u32_at(bytes, at + 24)? as usize;
        let crc = u32_at(bytes, at + 16)?;
        if fabrication {
            if size > 64 * 1024 * 1024 || size > remaining || name_len > 255 || local != next_local
                || extra_len != 0 || comment_len != 0 || u16_at(bytes, at + 8)? != 0
                || bytes.get(at + 6..at + 32) != Some(bytes.get(local + 4..local + 30).ok_or_else(truncated)?)
                || bytes.get(at + 46..at + 46 + name_len) != Some(bytes.get(local + 30..local + 30 + name_len).ok_or_else(truncated)?) {
                return Err(invalid());
            }
            remaining -= size;
        }
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len).ok_or_else(truncated)?).into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if fabrication && (name.is_empty() || name.contains(['/', '\\', ':', '\0', '\u{fffd}']) || matches!(name.as_str(), "." | "..")
            || entries.iter().any(|entry: &ZipEntry| entry.name.eq_ignore_ascii_case(&name))) {
            return Err(invalid());
        }
        if name.ends_with('/') {
            continue;
        }
        if u32_at(bytes, local)? != LOCAL_HEADER {
            return Err(GerberError::Archive(format!("the zip entry {name} is damaged")));
        }
        let start = local + 30 + u16_at(bytes, local + 26)? as usize + u16_at(bytes, local + 28)? as usize;
        let raw = bytes.get(start..start + compressed).ok_or_else(truncated)?;
        next_local = start + compressed;
        let data = match method {
            STORED if fabrication && compressed != size => return Err(invalid()),
            DEFLATED if fabrication => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size).map_err(|_| invalid())?,
            STORED => raw.to_vec(),
            DEFLATED => miniz_oxide::inflate::decompress_to_vec(raw).map_err(|_| GerberError::Archive(format!("the zip entry {name} does not inflate")))?,
            other => return Err(GerberError::Archive(format!("the zip entry {name} uses compression method {other}"))),
        };
        let warning = checksum_warning(&name, crc, &data, "layer");
        if fabrication {
            if data.len() != size {
                return Err(invalid());
            }
            if let Some(warning) = warning {
                return Err(GerberError::Archive(warning));
            }
        }
        entries.push(ZipEntry { name, data, warning });
    }
    if fabrication && (at != end || next_local != directory) {
        return Err(invalid());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcb::export::{archive, DateTime};

    #[test]
    fn fab_check_bounds_inflation_and_rejects_conflicting_headers_and_names() {
        let pack = |files: &[(&str, &[u8])]| archive::zip(files, &DateTime::now()).unwrap();
        let good = pack(&[("a.gbr", b"123456789")]);
        assert_eq!(ZipEntry::fabrication(&good).unwrap()[0].data.as_slice(), b"123456789");
        let central = u32_at(&good, good.len() - 6).unwrap() as usize;
        let mut renamed = good.clone();
        renamed[30] = b'b';
        assert!(ZipEntry::fabrication(&renamed).is_err());
        for size in [1u32, 64 * 1024 * 1024 + 1] {
            let mut forged = good.clone();
            forged[22..26].copy_from_slice(&size.to_le_bytes());
            forged[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
            assert!(ZipEntry::fabrication(&forged).is_err());
        }
        let mut wrong_crc = good;
        wrong_crc[14] ^= 1;
        wrong_crc[central + 16] ^= 1;
        assert!(ZipEntry::fabrication(&wrong_crc).is_err());
        assert!(ZipEntry::fabrication(&pack(&[("a", b"1"), ("A", b"2")])).is_err());
        assert!(ZipEntry::fabrication(&pack(&[("../a", b"1")])).is_err());
    }
}
