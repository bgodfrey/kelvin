// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/convert/allegro_parser.cpp (PARSER::Parse, readObjects, ReadStringMap)
// and the lookups of convert/allegro_db.h that the board builder uses.

use std::collections::{HashMap, HashSet};

use crate::io_error::IoError;
use super::block_types::{Block, RawBoard};
use super::blocks::{BlockParser, Parsed};
use super::header::{parse_header, sentinel_keys};
use super::stream::{alt_hex, FileStream, R};
use super::structs::FmtVer;

const STRING_TABLE_OFFSET: usize = 0x1200;

pub fn wx(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap_or_default()
}

impl RawBoard {
    pub fn object_by_key(&self, key: u32) -> Option<&Block> {
        self.key_map.get(&key).map(|index| &self.blocks[*index])
    }

    pub fn db_object_by_key(&self, key: u32) -> Option<&Block> {
        self.object_by_key(key).filter(|block| counts_as_object(block.block_type))
    }

    pub fn string(&self, key: u32) -> String {
        self.string_table.get(&key).map(|bytes| wx(bytes)).unwrap_or_default()
    }

    pub fn is_sentinel(&self, key: u32) -> bool {
        self.sentinels.contains(&key)
    }
}

fn counts_as_object(block_type: u8) -> bool {
    matches!(
        block_type,
        0x03 | 0x04 | 0x05 | 0x06 | 0x07 | 0x08 | 0x0E | 0x0F | 0x10 | 0x11 | 0x12 | 0x1B | 0x20 | 0x28 | 0x2B | 0x2D | 0x2E | 0x32 | 0x33 | 0x37
    )
}

fn wrap_error(error: &IoError, position: usize, magic: Option<u32>) -> IoError {
    let magic = magic.map_or_else(|| "Unknown".to_string(), |magic| alt_hex(u64::from(magic), 10));
    IoError::new(format!("Error parsing Allegro file: {error}\nStream position: {}\nFile magic: {magic}\n", alt_hex(position as u64, 10)))
}

fn read_objects(stream: &mut FileStream, board: &mut RawBoard, x27_end: usize) -> R<()> {
    let ver = board.fmt_ver;
    let mut object_keys: HashSet<u32> = HashSet::new();
    loop {
        let offset = stream.position();
        let block_type_byte = stream.get_u8().unwrap_or(0);
        stream.seek(offset)?;
        let parsed = BlockParser { stream, ver, x27_end }.parse_block()?;
        let end_of_objects = matches!(parsed, Parsed::EndOfObjects);
        if end_of_objects {
            if ver >= FmtVer::V180 {
                let mut scan_pos = stream.position();
                let mut next_byte = 0u8;
                while let Some(byte) = stream.get_u8() {
                    next_byte = byte;
                    if byte != 0 {
                        break;
                    }
                    scan_pos = stream.position();
                }
                if next_byte > 0x00 && next_byte <= 0x3E {
                    let mut block_start = scan_pos;
                    if !block_start.is_multiple_of(4) {
                        block_start -= block_start % 4;
                    }
                    stream.seek(block_start)?;
                    let aligned_byte = stream.get_u8().unwrap_or(0);
                    stream.seek(block_start)?;
                    if aligned_byte == 0x00 || aligned_byte > 0x3E {
                        break;
                    }
                    continue;
                }
            }
            break;
        }
        match parsed {
            Parsed::Unknown => {
                return Err(IoError::new(format!(
                    "Do not have parser for block index {} type {} available at offset {}",
                    object_keys.len() + 1,
                    alt_hex(u64::from(block_type_byte), 2),
                    alt_hex(offset as u64, 10)
                )));
            }
            Parsed::Block(block) => {
                if counts_as_object(block.block_type) {
                    object_keys.insert(block.key);
                }
                if block.key != 0 {
                    board.key_map.insert(block.key, board.blocks.len());
                }
                board.blocks.push(*block);
            }
            Parsed::EndOfObjects => unreachable!("an end marker leaves the loop above"),
        }
    }
    Ok(())
}

pub fn parse(data: &[u8]) -> R<RawBoard> {
    let mut stream = FileStream::new(data);
    let (header, fmt_ver) = match parse_header(&mut stream) {
        Ok(parsed) => parsed,
        Err(error) => return Err(wrap_error(&error, stream.position(), None)),
    };
    if fmt_ver == FmtVer::PreV16 {
        let version = wx(&header.allegro_version);
        return Err(IoError::new(format!(
            "This file was created with {}, which uses a binary format that predates Allegro 16.0 and is not supported by this importer.\n\nTo import this design, open it in Cadence Allegro PCB Editor version 16.0 or later and re-save, then import the resulting file.",
            version.trim()
        )));
    }
    let magic = header.magic;
    let string_count = header.string_count;
    let x27_end = header.x27_end as usize;
    let mut board = RawBoard {
        sentinels: if fmt_ver >= FmtVer::V180 { sentinel_keys(&header).into_iter().collect::<HashSet<u32>>() } else { HashSet::new() },
        header,
        fmt_ver,
        string_table: HashMap::new(),
        blocks: Vec::new(),
        key_map: HashMap::new(),
    };
    let result = (|| -> R<()> {
        stream.seek(STRING_TABLE_OFFSET)?;
        for _ in 0..string_count {
            let id = stream.read_u32()?;
            let text = stream.read_string(true)?;
            board.string_table.insert(id, text);
        }
        read_objects(&mut stream, &mut board, x27_end)
    })();
    match result {
        Ok(()) => Ok(board),
        Err(error) => Err(wrap_error(&error, stream.position(), Some(magic))),
    }
}
