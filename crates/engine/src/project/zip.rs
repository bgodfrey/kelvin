// Port of the zip container that wxZipOutputStream and wxZipInputStream read and write for KiCad 10.0.8
// common/project/project_archiver.cpp: deflate at the default level, MS-DOS local times, UTF-8 names.

use std::fmt;
use std::io::Write;

use super::platform::LocalTime;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const VERSION: u16 = 20;
const UTF8_NAMES: u16 = 1 << 11;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const DEFAULT_LEVEL: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    pub time: LocalTime,
    pub crc: u32,
    pub size: u64,
    method: u16,
    compressed: u64,
    offset: u64,
    attributes: u32,
}

impl ZipEntry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    pub fn is_link(&self) -> bool {
        self.attributes >> 16 & 0o170_000 == 0o120_000
    }
}

#[derive(Debug)]
pub enum ZipError {
    NotAZip,
    Truncated,
    UnknownMethod(u16),
    Corrupt(String),
    TooLarge(String),
    Io(std::io::Error),
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotAZip => f.write_str("the file is not a zip archive"),
            ZipError::Truncated => f.write_str("the zip archive is truncated"),
            ZipError::UnknownMethod(method) => write!(f, "the zip archive uses compression method {method}, which is not deflate"),
            ZipError::Corrupt(name) => write!(f, "the zip entry {name:?} does not decompress to its recorded size and checksum"),
            ZipError::TooLarge(message) => f.write_str(message),
            ZipError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ZipError {}

pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        table
    });
    !data.iter().fold(!0u32, |c, &b| table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8))
}

pub fn checksum_warning(name: &str, checksum: u32, data: &[u8], what: &str) -> Option<String> {
    (crc32(data) != checksum).then(|| format!("The checksum of the zip entry {name} is wrong, so the {what} may be damaged"))
}

pub struct ZipWriter<W: Write> {
    writer: W,
    central: Vec<u8>,
    offset: u64,
    count: u32,
}

const TOO_LARGE: u64 = u32::MAX as u64 - 1;

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

impl<W: Write> ZipWriter<W> {
    pub fn new(writer: W) -> ZipWriter<W> {
        ZipWriter { writer, central: Vec::new(), offset: 0, count: 0 }
    }

    pub fn add(&mut self, name: &str, time: LocalTime, data: &[u8]) -> Result<(), ZipError> {
        if self.count >= u32::from(u16::MAX - 1) {
            return Err(ZipError::TooLarge("the zip archive would hold more than 65,535 entries".to_string()));
        }
        if name.len() > usize::from(u16::MAX) {
            return Err(ZipError::TooLarge(format!("the zip entry {name:?} has a name too long for a zip archive without zip64")));
        }
        if data.len() as u64 > TOO_LARGE || self.offset > TOO_LARGE {
            return Err(ZipError::TooLarge(format!("the zip entry {name:?} is too large for a zip archive without zip64")));
        }
        let deflated = miniz_oxide::deflate::compress_to_vec(data, DEFAULT_LEVEL);
        let (method, payload) = if deflated.len() < data.len() { (DEFLATED, deflated) } else { (STORED, data.to_vec()) };
        if payload.len() as u64 > TOO_LARGE || self.offset + payload.len() as u64 > TOO_LARGE {
            return Err(ZipError::TooLarge(format!("the zip entry {name:?} is too large for a zip archive without zip64")));
        }
        let crc = crc32(data);
        let (date, clock) = time.as_dos();
        let flags = if name.is_ascii() { 0 } else { UTF8_NAMES };
        let offset = self.offset;
        let mut header = Vec::with_capacity(30);
        put32(&mut header, LOCAL_HEADER);
        put16(&mut header, VERSION);
        put16(&mut header, flags);
        put16(&mut header, method);
        put16(&mut header, clock);
        put16(&mut header, date);
        put32(&mut header, crc);
        put32(&mut header, payload.len() as u32);
        put32(&mut header, data.len() as u32);
        put16(&mut header, name.len() as u16);
        put16(&mut header, 0);
        self.writer.write_all(&header).map_err(ZipError::Io)?;
        self.writer.write_all(name.as_bytes()).map_err(ZipError::Io)?;
        self.writer.write_all(&payload).map_err(ZipError::Io)?;
        self.offset += header.len() as u64 + name.len() as u64 + payload.len() as u64;

        put32(&mut self.central, CENTRAL_HEADER);
        put16(&mut self.central, VERSION);
        put16(&mut self.central, VERSION);
        put16(&mut self.central, flags);
        put16(&mut self.central, method);
        put16(&mut self.central, clock);
        put16(&mut self.central, date);
        put32(&mut self.central, crc);
        put32(&mut self.central, payload.len() as u32);
        put32(&mut self.central, data.len() as u32);
        put16(&mut self.central, name.len() as u16);
        put16(&mut self.central, 0);
        put16(&mut self.central, 0);
        put16(&mut self.central, 0);
        put16(&mut self.central, 0);
        put32(&mut self.central, 0);
        put32(&mut self.central, offset as u32);
        self.central.extend_from_slice(name.as_bytes());
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, ZipError> {
        if self.offset > TOO_LARGE || self.central.len() as u64 > TOO_LARGE || self.offset + self.central.len() as u64 > TOO_LARGE {
            return Err(ZipError::TooLarge("the zip archive is too large for a zip archive without zip64".to_string()));
        }
        let start = self.offset;
        self.writer.write_all(&self.central).map_err(ZipError::Io)?;
        let mut end = Vec::with_capacity(22);
        put32(&mut end, END_OF_DIRECTORY);
        put16(&mut end, 0);
        put16(&mut end, 0);
        put16(&mut end, self.count as u16);
        put16(&mut end, self.count as u16);
        put32(&mut end, self.central.len() as u32);
        put32(&mut end, start as u32);
        put16(&mut end, 0);
        self.writer.write_all(&end).map_err(ZipError::Io)?;
        Ok(self.writer)
    }
}

fn get16(b: &[u8], at: usize) -> Result<u16, ZipError> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or(ZipError::Truncated)
}

fn get32(b: &[u8], at: usize) -> Result<u32, ZipError> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or(ZipError::Truncated)
}

pub fn entries(bytes: &[u8]) -> Result<Vec<ZipEntry>, ZipError> {
    let search_from = bytes.len().saturating_sub(22 + usize::from(u16::MAX));
    let end = (search_from..=bytes.len().saturating_sub(22)).rev().find(|&at| matches!(get32(bytes, at), Ok(END_OF_DIRECTORY))).ok_or(ZipError::NotAZip)?;
    let count = get16(bytes, end + 10)?;
    let mut at = get32(bytes, end + 16)? as usize;
    let mut list = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        if get32(bytes, at)? != CENTRAL_HEADER {
            return Err(ZipError::NotAZip);
        }
        let name_len = usize::from(get16(bytes, at + 28)?);
        let extra_len = usize::from(get16(bytes, at + 30)?);
        let comment_len = usize::from(get16(bytes, at + 32)?);
        let flags = get16(bytes, at + 8)?;
        let name = bytes.get(at + 46..at + 46 + name_len).ok_or(ZipError::Truncated)?;
        list.push(ZipEntry {
            name: decode_entry_name(name, flags & UTF8_NAMES != 0).replace('\\', "/"),
            time: LocalTime::from_dos(get16(bytes, at + 14)?, get16(bytes, at + 12)?),
            method: get16(bytes, at + 10)?,
            crc: get32(bytes, at + 16)?,
            compressed: u64::from(get32(bytes, at + 20)?),
            size: u64::from(get32(bytes, at + 24)?),
            offset: u64::from(get32(bytes, at + 42)?),
            attributes: get32(bytes, at + 38)?,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    Ok(list)
}

// Forced by LiChuang EDA exports: their archives carry GB18030 entry names without the UTF-8 flag, and KiCad decodes those as CP437, which would write the wrong names into the user's project.
fn decode_entry_name(name: &[u8], utf8_flagged: bool) -> String {
    if utf8_flagged {
        return String::from_utf8_lossy(name).into_owned();
    }
    match std::str::from_utf8(name) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::GB18030.decode(name).0.into_owned(),
    }
}

pub fn read(bytes: &[u8], entry: &ZipEntry) -> Result<Vec<u8>, ZipError> {
    let at = entry.offset as usize;
    if get32(bytes, at)? != LOCAL_HEADER {
        return Err(ZipError::NotAZip);
    }
    let start = at + 30 + usize::from(get16(bytes, at + 26)?) + usize::from(get16(bytes, at + 28)?);
    let payload = bytes.get(start..start + entry.compressed as usize).ok_or(ZipError::Truncated)?;
    let data = match entry.method {
        STORED => payload.to_vec(),
        DEFLATED => miniz_oxide::inflate::decompress_to_vec_with_limit(payload, entry.size as usize).map_err(|_| ZipError::Corrupt(entry.name.clone()))?,
        other => return Err(ZipError::UnknownMethod(other)),
    };
    if data.len() as u64 != entry.size || crc32(&data) != entry.crc {
        return Err(ZipError::Corrupt(entry.name.clone()));
    }
    Ok(data)
}
