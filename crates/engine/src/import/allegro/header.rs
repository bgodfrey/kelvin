// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/convert/allegro_parser.cpp: HEADER_PARSER (FormatFromMagic, ParseHeader).

use crate::io_error::IoError;
use super::stream::{FileStream, R};
use super::structs::{BoardUnits, FmtVer, Header, LinkedList};

pub fn format_from_magic(magic: u32) -> R<FmtVer> {
    match magic & 0xFFFFFF00 {
        0x00130000 => return Ok(FmtVer::V160),
        0x00130400 => return Ok(FmtVer::V162),
        0x00130C00 => return Ok(FmtVer::V164),
        0x00131000 => return Ok(FmtVer::V165),
        0x00131500 => return Ok(FmtVer::V166),
        0x00140400 | 0x00140500 | 0x00140600 | 0x00140700 => return Ok(FmtVer::V172),
        0x00140900 | 0x00140E00 => return Ok(FmtVer::V174),
        0x00141500 => return Ok(FmtVer::V175),
        0x00150000 => return Ok(FmtVer::V180),
        0x00150200 => return Ok(FmtVer::V181),
        0x00160100 => return Ok(FmtVer::V190),
        _ => {}
    }
    let major_ver = (magic >> 16) & 0xFFFF;
    if major_ver <= 0x0012 {
        return Ok(FmtVer::PreV16);
    }
    Err(IoError::new(format!("Unknown Allegro file version {} (rev {})", super::stream::alt_hex(u64::from(magic), 10), i64::from(major_ver) - 3)))
}

fn read_ll(stream: &mut FileStream, ver: FmtVer) -> R<LinkedList> {
    let w1 = stream.read_u32()?;
    let w2 = stream.read_u32()?;
    Ok(if ver >= FmtVer::V180 { LinkedList { tail: w2, head: w1 } } else { LinkedList { tail: w1, head: w2 } })
}

pub fn parse_header(stream: &mut FileStream) -> R<(Header, FmtVer)> {
    let mut header = Header::default();
    let magic = stream.read_u32()?;
    let ver = format_from_magic(magic)?;
    header.magic = magic;
    stream.skip_u32(4)?;
    header.object_count = stream.read_u32()?;
    stream.skip_u32(2)?;
    if ver < FmtVer::V180 {
        stream.skip_u32(7)?;
    } else {
        stream.skip_u32(2)?;
        header.x27_end = stream.read_u32()?;
        stream.skip_u32(2)?;
        header.string_count = stream.read_u32()?;
        stream.skip_u32(1)?;
        let mut v18 = [LinkedList::default(); 6];
        for list in v18.iter_mut().take(5) {
            *list = read_ll(stream, ver)?;
        }
        header.ll_v18 = Some(v18);
    }
    header.ll_0x04 = read_ll(stream, ver)?;
    header.ll_0x06 = read_ll(stream, ver)?;
    header.ll_0x0c = read_ll(stream, ver)?;
    header.ll_shapes = read_ll(stream, ver)?;
    header.ll_0x14 = read_ll(stream, ver)?;
    header.ll_0x1b_nets = read_ll(stream, ver)?;
    header.ll_0x1c = read_ll(stream, ver)?;
    header.ll_0x24_0x28 = read_ll(stream, ver)?;
    header.ll_unknown1 = read_ll(stream, ver)?;
    header.ll_0x2b = read_ll(stream, ver)?;
    header.ll_0x03_0x30 = read_ll(stream, ver)?;
    header.ll_0x0a = read_ll(stream, ver)?;
    header.ll_0x1d_0x1e_0x1f = read_ll(stream, ver)?;
    header.ll_unknown2 = read_ll(stream, ver)?;
    header.ll_0x38 = read_ll(stream, ver)?;
    header.ll_0x2c = read_ll(stream, ver)?;
    header.ll_0x0c_2 = read_ll(stream, ver)?;
    header.ll_unknown3 = read_ll(stream, ver)?;
    if ver < FmtVer::V180 {
        stream.skip_u32(2)?;
    } else {
        header.ll_unknown5 = read_ll(stream, ver)?;
    }
    header.ll_0x36 = read_ll(stream, ver)?;
    if ver < FmtVer::V180 {
        header.ll_unknown5 = read_ll(stream, ver)?;
    }
    header.ll_unknown6 = read_ll(stream, ver)?;
    header.ll_0x0a_2 = read_ll(stream, ver)?;
    if ver < FmtVer::V180 {
        stream.skip_u32(1)?;
    } else {
        let v18_6 = read_ll(stream, ver)?;
        if let Some(v18) = header.ll_v18.as_mut() {
            v18[5] = v18_6;
        }
        stream.skip_u32(1)?;
        if ver >= FmtVer::V181 {
            stream.skip_u32(8)?;
        }
        stream.skip_u32(1)?;
    }
    header.allegro_version = stream.read_bytes(60)?.to_vec();
    stream.skip_u32(2)?;
    stream.skip_u32(if ver < FmtVer::V180 { 17 } else { 9 })?;
    let units = stream.read_u8()?;
    header.board_units = Some(match units {
        1 => BoardUnits::Mils,
        2 => BoardUnits::Inches,
        3 => BoardUnits::Millimeters,
        4 => BoardUnits::Centimeters,
        5 => BoardUnits::Micrometers,
        _ => return Err(IoError::new(format!("Unknown board units {units}"))),
    });
    stream.skip(3)?;
    stream.skip_u32(1)?;
    if ver < FmtVer::V180 {
        stream.skip_u32(1)?;
        header.x27_end = stream.read_u32()?;
    }
    stream.skip_u32(1)?;
    if ver < FmtVer::V180 {
        header.string_count = stream.read_u32()?;
    }
    stream.skip_u32(50)?;
    stream.skip_u32(3)?;
    header.units_divisor = stream.read_u32()?;
    stream.skip_u32(if ver >= FmtVer::V181 { 102 } else { 110 })?;
    for _ in 0..25 {
        stream.skip_u32(1)?;
        header.layer_map.push(stream.read_u32()?);
    }
    Ok((header, ver))
}

pub fn sentinel_keys(header: &Header) -> Vec<u32> {
    let mut lists = vec![
        header.ll_0x04,
        header.ll_0x06,
        header.ll_0x0c,
        header.ll_shapes,
        header.ll_0x14,
        header.ll_0x1b_nets,
        header.ll_0x1c,
        header.ll_0x24_0x28,
        header.ll_unknown1,
        header.ll_0x2b,
        header.ll_0x03_0x30,
        header.ll_0x0a,
        header.ll_0x1d_0x1e_0x1f,
        header.ll_unknown2,
        header.ll_0x38,
        header.ll_0x2c,
        header.ll_0x0c_2,
        header.ll_unknown3,
        header.ll_0x36,
        header.ll_unknown5,
        header.ll_unknown6,
        header.ll_0x0a_2,
    ];
    if let Some(v18) = header.ll_v18 {
        lists.extend(v18);
    }
    lists.into_iter().map(|list| list.tail).filter(|&tail| tail != 0).collect()
}
