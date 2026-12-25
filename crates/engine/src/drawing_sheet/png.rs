// Port of KiCad 10.0.8 common/bitmap_base.cpp (BITMAP_BASE::updatePPI): the size and the resolution of a PNG, as wxImage gives them.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PngHeader {
    pub width: u32,
    pub height: u32,
    pub ppi: u32,
    pub legacy_ppi: u32,
}

const DEFAULT_PPI: u32 = 300;

impl PngHeader {
    pub fn read(data: &[u8]) -> Option<PngHeader> {
        let header = crate::sch::wx_image::header(data)?;
        let resolution = header.resolution;
        let legacy_ppi = if resolution.x > 1 {
            if resolution.unit == crate::sch::wx_image::RESOLUTION_CM { (f64::from(resolution.x) * 2.54).round() as u32 } else { resolution.x as u32 }
        } else {
            DEFAULT_PPI
        };
        let ppi = pixels_per_metre(data).filter(|&x| crate::backplane::compatible() && x > 100).map_or(legacy_ppi, |x| (f64::from(x) / 100.0 * 2.54).round() as u32);
        Some(PngHeader { width: header.width, height: header.height, ppi, legacy_ppi })
    }
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/bitmap_base.cpp (updatePPI): the resolution keeps
// its fraction of a pixel per centimetre.
fn pixels_per_metre(data: &[u8]) -> Option<u32> {
    let mut rest = data.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    loop {
        let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let body = rest.get(8..8 + length)?;
        match &rest[4..8] {
            b"pHYs" if body.len() == 9 && body[8] == 1 => return Some(u32::from_be_bytes(body[..4].try_into().ok()?)),
            b"IDAT" => return None,
            _ => rest = rest.get(length + 12..)?,
        }
    }
}
