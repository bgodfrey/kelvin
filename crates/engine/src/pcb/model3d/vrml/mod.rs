// Port of KiCad 10.0.8 plugins/3d/vrml/vrml.cpp (Load and LoadVRML for VRML 2 files).

mod facet;
mod proc;
mod translate;
mod v2;

use std::path::Path;

use super::sg::Scene;
use proc::{WrlProc, WrlVersion};

pub(super) use facet::{Facet, ShapeData, calc_shape};

pub fn gunzip(bytes: &[u8]) -> Option<Vec<u8>> {
    const FHCRC: u8 = 2;
    const FEXTRA: u8 = 4;
    const FNAME: u8 = 8;
    const FCOMMENT: u8 = 16;
    if bytes.len() < 18 || bytes[0] != 0x1f || bytes[1] != 0x8b || bytes[2] != 8 {
        return None;
    }
    let flags = bytes[3];
    let mut at = 10;
    if flags & FEXTRA != 0 {
        let len = usize::from(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        at += 2 + len;
    }
    for flag in [FNAME, FCOMMENT] {
        if flags & flag != 0 {
            at += bytes.get(at..)?.iter().position(|&b| b == 0)? + 1;
        }
    }
    if flags & FHCRC != 0 {
        at += 2;
    }
    miniz_oxide::inflate::decompress_to_vec(bytes.get(at..)?).ok()
}

pub fn load_vrml(path: &Path) -> Option<Scene> {
    load(path, true, true)
}

fn load(path: &Path, use_inline: bool, apply_unit_conversion: bool) -> Option<Scene> {
    let bytes = std::fs::read(path).ok()?;
    let is_wrz = path.to_string_lossy().to_uppercase().ends_with("WRZ");
    let (bytes, dir) = if is_wrz {
        (gunzip(&bytes)?, std::env::temp_dir())
    } else {
        (bytes, path.parent().unwrap_or(Path::new("")).to_path_buf())
    };
    let mut proc = WrlProc::new(&bytes);
    if proc.version() != WrlVersion::V2 {
        return None;
    }
    let mut wrl = v2::Wrl2::new(use_inline, apply_unit_conversion);
    if !wrl.read(&mut proc) {
        return None;
    }
    translate::translate(&wrl, &dir)
}
