// Port of zint 2.15.0.9 backend/eci.c (is_eci_convertible, utf8_to_eci for ECI 0 and 3, u_sjis_int, sjis_utf8). KiCad sets ECI 26 or none, so
// the other single-byte and multibyte conversions of utf8_to_eci are not reached.

use super::common::utf8_to_unicode_bmp;
use super::sjis_tables::{SJIS_MB, SJIS_U, SJIS_URO_MB_IND, SJIS_URO_U};
use super::{error, ZintError};

pub fn is_eci_convertible(eci: i32) -> bool {
    !(eci == 26 || (eci > 35 && eci != 170))
}

pub fn utf8_to_eci(eci: i32, source: &[u8]) -> Result<Vec<u8>, ()> {
    assert!(eci == 0 || eci == 3, "only ISO/IEC 8859-1 is reachable from PCB_BARCODE");
    let text = std::str::from_utf8(source).map_err(|_| ())?;
    text.chars().map(|c| u8::try_from(c).ok().filter(|latin| !(0x80..0xA0).contains(latin)).ok_or(())).collect()
}

fn lookup_uro(u: u32) -> Option<u32> {
    let row = ((u - 0x4E00) >> 4) as usize;
    let v = 1 << (u & 0xF);
    let (&bits, &start) = SJIS_URO_U.get(row).zip(SJIS_URO_MB_IND.get(row))?;
    if bits & v == 0 {
        return None;
    }
    let prior = (bits & (v - 1)).count_ones();
    SJIS_MB.get((u32::from(start) + prior) as usize).copied().map(u32::from)
}

pub fn u_sjis_int(u: u32) -> Option<u32> {
    if u < 0x80 && u != 0x5C && u != 0x7E {
        return Some(u);
    }
    if (0x4E00..=0xDFFF).contains(&u) {
        if u >= 0x9FB0 {
            return None;
        }
        return lookup_uro(u);
    }
    if (0xE000..=0xE757).contains(&u) {
        let u2 = u - 0xE000;
        let dv = u2 / 188;
        let md = u2 - dv * 188;
        return Some(((dv + 0xF0) << 8) | (md + 0x40 + u32::from(md >= 0x3F)));
    }
    let index = SJIS_U.binary_search(&u16::try_from(u).ok()?).ok()?;
    SJIS_MB.get(if u >= 0x4E00 { index + 6356 } else { index }).copied().map(u32::from)
}

pub fn sjis_utf8(source: &[u8]) -> Result<Vec<u32>, ZintError> {
    let unicode = utf8_to_unicode_bmp(source)?;
    unicode.into_iter().map(|u| u_sjis_int(u).ok_or_else(|| error(800, "Invalid character in input"))).collect()
}
