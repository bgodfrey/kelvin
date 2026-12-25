// Port of the archives that KiCad 10.0.8 writes: zip with wxZipOutputStream (deflated files and stored directories, no data
// descriptors, no extra fields) and gzipped tar with wxTarOutputStream.

use std::io::{Read, Write};

use flate2::read::GzDecoder;
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::{Compress, Compression, Crc, FlushCompress, Status};
use rayon::prelude::*;

use super::DateTime;
use crate::project::zip as project_zip;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;

fn dos_time(time: &DateTime) -> (u16, u16) {
    let date = (((time.year - 1980).clamp(0, 127) as u16) << 9) | ((time.month as u16) << 5) | time.day as u16;
    let clock = ((time.hour as u16) << 11) | ((time.minute as u16) << 5) | (time.second as u16 / 2);
    (clock, date)
}

const DEFLATE_CHUNK: usize = 1 << 20;

fn deflate_chunk(chunk: &[u8], flush: FlushCompress) -> Vec<u8> {
    let mut compressor = Compress::new(Compression::default(), false);
    let mut out: Vec<u8> = Vec::with_capacity(chunk.len() / 2 + 64);
    let mut input: &[u8] = chunk;
    loop {
        let before = compressor.total_in();
        let status = compressor.compress_vec(input, &mut out, flush).expect("deflate of a memory buffer");
        input = &input[(compressor.total_in() - before) as usize..];
        if status == Status::StreamEnd || (input.is_empty() && out.len() < out.capacity()) {
            break;
        }
        out.reserve(chunk.len() / 4 + 64);
    }
    out
}

fn deflate_entry(data: &[u8]) -> Vec<u8> {
    if data.len() <= 2 * DEFLATE_CHUNK {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).expect("writing to a vector cannot fail");
        return encoder.finish().expect("writing to a vector cannot fail");
    }
    let chunks: Vec<&[u8]> = data.chunks(DEFLATE_CHUNK).collect();
    let last = chunks.len() - 1;
    let pieces: Vec<Vec<u8>> = chunks
        .par_iter()
        .enumerate()
        .map(|(index, chunk)| deflate_chunk(chunk, if index == last { FlushCompress::Finish } else { FlushCompress::Sync }))
        .collect();
    pieces.concat()
}

pub fn zip(entries: &[(&str, &[u8])], time: &DateTime) -> Result<Vec<u8>, ZipLimit> {
    let packed: Vec<(Vec<u8>, u32)> = entries
        .par_iter()
        .map(|(name, data)| {
            if name.ends_with('/') {
                return (Vec::new(), 0);
            }
            let mut crc = Crc::new();
            crc.update(data);
            (deflate_entry(data), crc.sum())
        })
        .collect();
    let sizes: Vec<(&str, usize)> = entries.iter().map(|(name, data)| (*name, data.len())).collect();
    assemble_zip(&sizes, &packed, time)
}

pub fn zip_stream(name: &str, time: &DateTime, produce: impl FnOnce(&mut dyn FnMut(Vec<u8>))) -> Result<Vec<u8>, ZipLimit> {
    let mut crc = Crc::new();
    let mut size = 0usize;
    let mut queue = std::collections::VecDeque::new();
    let mut pieces: Vec<Vec<u8>> = Vec::new();
    let in_flight = 2 * rayon::current_num_threads();
    produce(&mut |chunk: Vec<u8>| {
        crc.update(&chunk);
        size += chunk.len();
        queue.push_back(crate::threads::pooled(move || deflate_chunk(&chunk, FlushCompress::Sync)));
        while queue.len() > in_flight {
            pieces.push(queue.pop_front().expect("a queued chunk").wait());
        }
    });
    pieces.extend(queue.into_iter().map(crate::threads::Pending::wait));
    pieces.push(deflate_chunk(&[], FlushCompress::Finish));
    assemble_zip(&[(name, size)], &[(pieces.concat(), crc.sum())], time)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipLimit {
    Member(String),
    Entries(usize),
    Archive,
}

impl std::fmt::Display for ZipLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipLimit::Member(name) => write!(f, "The archive member '{name}' is too large for a zip file without ZIP64."),
            ZipLimit::Entries(count) => write!(f, "The archive has {count} members, more than a zip file without ZIP64 can hold."),
            ZipLimit::Archive => f.write_str("The archive is too large for a zip file without ZIP64."),
        }
    }
}

impl std::error::Error for ZipLimit {}

fn zip_u32(value: usize) -> Option<u32> {
    u32::try_from(value).ok().filter(|&value| value != u32::MAX)
}

fn assemble_zip(entries: &[(&str, usize)], packed: &[(Vec<u8>, u32)], time: &DateTime) -> Result<Vec<u8>, ZipLimit> {
    if entries.len() >= usize::from(u16::MAX) {
        return Err(ZipLimit::Entries(entries.len()));
    }
    let (clock, date) = dos_time(time);
    let mut out = Vec::new();
    let mut central = Vec::new();
    for ((name, size), (compressed, crc)) in entries.iter().zip(packed) {
        let directory = name.ends_with('/');
        let member = || ZipLimit::Member((*name).to_string());
        let offset = zip_u32(out.len()).ok_or(ZipLimit::Archive)?;
        let (compressed_size, size, name_length) =
            (zip_u32(compressed.len()).ok_or_else(member)?, zip_u32(*size).ok_or_else(member)?, u16::try_from(name.len()).map_err(|_| member())?);
        let common = |buffer: &mut Vec<u8>| {
            buffer.extend_from_slice(&20u16.to_le_bytes());
            buffer.extend_from_slice(&0u16.to_le_bytes());
            buffer.extend_from_slice(&(if directory { 0u16 } else { 8 }).to_le_bytes());
            buffer.extend_from_slice(&clock.to_le_bytes());
            buffer.extend_from_slice(&date.to_le_bytes());
            buffer.extend_from_slice(&crc.to_le_bytes());
            buffer.extend_from_slice(&compressed_size.to_le_bytes());
            buffer.extend_from_slice(&size.to_le_bytes());
            buffer.extend_from_slice(&name_length.to_le_bytes());
            buffer.extend_from_slice(&0u16.to_le_bytes());
        };
        out.extend_from_slice(&LOCAL_HEADER.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(compressed);
        central.extend_from_slice(&CENTRAL_HEADER.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        common(&mut central);
        central.extend_from_slice(&[0; 6]);
        central.extend_from_slice(&(if directory { 0x10u32 } else { 0 }).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = zip_u32(out.len()).ok_or(ZipLimit::Archive)?;
    let central_size = zip_u32(central.len()).ok_or(ZipLimit::Archive)?;
    zip_u32(out.len() + central.len() + 22).ok_or(ZipLimit::Archive)?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&END_OF_CENTRAL_DIRECTORY.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

pub fn unzip(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let entries = project_zip::entries(bytes).ok()?;
    entries.into_iter().map(|entry| project_zip::read(bytes, &entry).ok().map(|data| (entry.name, data))).collect()
}

fn tar_header(prefix: &[u8], name: &[u8], size: usize, kind: u8, mtime: i64) -> [u8; 512] {
    let mut header = [0u8; 512];
    let put = |header: &mut [u8; 512], at: usize, text: &[u8]| header[at..at + text.len()].copy_from_slice(text);
    put(&mut header, 0, name);
    put(&mut header, 345, prefix);
    put(&mut header, 100, if kind == b'5' { b"0000755\0" } else { b"0000644\0" });
    put(&mut header, 108, b"0000000\0");
    put(&mut header, 116, b"0000000\0");
    put(&mut header, 124, format!("{size:011o}\0").as_bytes());
    put(&mut header, 136, format!("{mtime:011o}\0").as_bytes());
    put(&mut header, 148, b"        ");
    header[156] = kind;
    put(&mut header, 257, b"ustar\0");
    put(&mut header, 263, b"00");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    put(&mut header, 148, format!("{sum:06o}\0 ").as_bytes());
    header
}

fn append_tar_entry(tar: &mut Vec<u8>, name: &str, data: &[u8], kind: u8, mtime: i64) {
    let name = name.as_bytes();
    let mut prefix: &[u8] = b"";
    let mut tail = name;
    if name.len() > 100 {
        let split = (1..name.len().min(156)).find(|&at| name[at] == b'/' && (1..=100).contains(&(name.len() - at - 1)));
        match split {
            Some(at) => (prefix, tail) = (&name[..at], &name[at + 1..]),
            None => {
                let mut long = name.to_vec();
                long.push(0);
                tar.extend_from_slice(&tar_header(b"", b"././@LongLink", long.len(), b'L', mtime));
                tar.extend_from_slice(&long);
                tar.resize(tar.len().div_ceil(512) * 512, 0);
                tail = &name[..100];
            }
        }
    }
    tar.extend_from_slice(&tar_header(prefix, tail, data.len(), kind, mtime));
    tar.extend_from_slice(data);
    tar.resize(tar.len().div_ceil(512) * 512, 0);
}

pub fn tgz(entries: &[(&str, &[u8])], mtime: i64) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, data) in entries {
        let kind = if name.ends_with('/') { b'5' } else { b'0' };
        append_tar_entry(&mut tar, name.trim_end_matches('/'), data, kind, mtime);
    }
    tar.resize(tar.len() + 1024, 0);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&tar).expect("writing to a vector cannot fail");
    encoder.finish().expect("writing to a vector cannot fail")
}

fn octal(field: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(field).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(text, 8).ok()
}

pub fn untgz(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let mut tar = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut tar).ok()?;
    let mut entries = Vec::new();
    let mut at = 0;
    let mut long_name: Option<String> = None;
    while at + 512 <= tar.len() {
        let header = &tar[at..at + 512];
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let field = |from: usize, to: usize| {
            let raw = &header[from..to];
            String::from_utf8_lossy(&raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())]).into_owned()
        };
        let mut name = field(0, 100);
        let prefix = field(345, 500);
        if !prefix.is_empty() && &header[257..262] == b"ustar" {
            name = format!("{prefix}/{name}");
        }
        let size = octal(&header[124..136])?;
        let kind = header[156];
        let data = tar.get(at + 512..at + 512 + size)?.to_vec();
        at += 512 + size.div_ceil(512) * 512;
        match kind {
            b'L' => long_name = Some(String::from_utf8_lossy(&data).trim_end_matches('\0').to_string()),
            b'x' | b'g' => {}
            _ => {
                let name = long_name.take().unwrap_or(name);
                if kind == b'5' {
                    entries.push((format!("{}/", name.trim_end_matches('/')), Vec::new()));
                } else {
                    entries.push((name, data));
                }
            }
        }
    }
    Some(entries)
}

#[cfg(test)]
mod tar_tests {
    use super::*;

    #[test]
    fn an_entry_path_over_100_bytes_survives_the_tgz() {
        let split = format!("odb/steps/pcb/layers/{}/features", "l".repeat(90));
        let unsplit = format!("odb/{}", "n".repeat(600));
        let bytes = tgz(&[(split.as_str(), b"ok"), (unsplit.as_str(), b"long"), ("odb/short", b"s")], 0);
        assert_eq!(untgz(&bytes).unwrap(), vec![(split, b"ok".to_vec()), (unsplit, b"long".to_vec()), ("odb/short".to_string(), b"s".to_vec())]);
    }
}

#[cfg(test)]
mod deflate_tests {
    use super::*;
    use flate2::read::DeflateDecoder;

    #[test]
    fn a_chunked_entry_inflates_to_its_input() {
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut data = Vec::new();
        while data.len() < 5 * DEFLATE_CHUNK + 12_345 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let word = (state % 5000) as u32;
            data.extend_from_slice(format!("OS {word}.25 -{word}.5\n").as_bytes());
        }
        let packed = deflate_entry(&data);
        let mut back = Vec::new();
        DeflateDecoder::new(&packed[..]).read_to_end(&mut back).unwrap();
        assert!(back == data);
        let time = DateTime { year: 2026, month: 12, day: 6, hour: 1, minute: 2, second: 4 };
        let archive = zip(&[("dir/", &[]), ("dir/file", &data), ("dir/small", b"x")], &time).unwrap();
        let entries = unzip(&archive).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[1].1 == data);
        assert_eq!(entries[2].1, b"x");
        let streamed = zip_stream("file.xml", &time, |sink| {
            for piece in data.chunks(300_001) {
                sink(piece.to_vec());
            }
        })
        .unwrap();
        let entries = unzip(&streamed).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].1 == data);
        let empty = unzip(&zip_stream("e", &time, |_| {}).unwrap()).unwrap();
        assert!(empty[0].1.is_empty());
    }

    #[test]
    fn an_entry_that_inflates_past_its_recorded_size_is_refused() {
        let time = DateTime { year: 2026, month: 12, day: 6, hour: 1, minute: 2, second: 4 };
        let mut archive = zip(&[("a", &[b'x'; 4096])], &time).unwrap();
        let end = archive.len() - 22;
        let central = u32::from_le_bytes(archive[end + 16..end + 20].try_into().unwrap()) as usize;
        archive[central + 24..central + 28].copy_from_slice(&16u32.to_le_bytes());
        assert!(unzip(&archive).is_none());
    }

}
