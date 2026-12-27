use serde_json::{Value, json};

use super::PartError;
use super::footprint::{body_box, courtyard_box, pad_box};
use super::named::footprint_errors;
use crate::core::Design;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::layer::{F_CRTYD, F_CU, Lset};
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::pad::Pad;
use crate::pcb::{parse_footprint, write_footprint};
use crate::sch::lib_symbol::LibItem;
use crate::sch::{parse_symbol_lib, write_symbol_lib};

pub struct LibraryText {
    pub text: String,
    pub summary: Value,
}

fn mm(value: i32) -> f64 {
    (f64::from(value) / 1e4).round() / 100.0
}

const PADS_SHOWN: usize = 32;

pub(super) fn land_line(footprint: &Footprint) -> String {
    let (windows, land): (Vec<&Pad>, Vec<&Pad>) = footprint.pads.iter().partition(|pad| pad.is_aperture_pad());
    let pads = land.iter().take(PADS_SHOWN).map(|pad| {
        let size = pad.size(F_CU);
        let hole = pad.padstack.drill.size;
        let drill = match (hole.x, hole.y) {
            (0, _) => String::new(),
            (x, y) if x == y => format!(" drill {}", mm(x)),
            (x, y) => format!(" drill {}x{}", mm(x), mm(y)),
        };
        format!("{} {},{} {}x{}{drill}", pad.number, mm(pad.pos.x), mm(pad.pos.y), mm(size.x), mm(size.y))
    }).collect::<Vec<_>>().join("; ");
    let more = land.len().saturating_sub(PADS_SHOWN);
    let mut line = format!("{} pads, mm: {pads}{}", land.len(), if more > 0 { format!("; {more} more") } else { String::new() });
    if let Some(window) = windows.first() {
        let size = window.size(F_CU);
        line.push_str(&format!(". {} paste windows, the first {}x{} at {},{}", windows.len(), mm(size.x), mm(size.y), mm(window.pos.x), mm(window.pos.y)));
    }
    if let Some((low, high)) = body_box(footprint) {
        line.push_str(&format!(". F.Fab body {},{} to {},{}", mm(low.x), mm(low.y), mm(high.x), mm(high.y)));
    }
    let (low, high) = courtyard_box(footprint);
    line.push_str(&format!(". courtyard {},{} to {},{}", mm(low.x), mm(low.y), mm(high.x), mm(high.y)));
    for zone in &footprint.zones {
        let layers: Vec<String> = if zone.layers == Lset::all_cu() { vec!["*.Cu".to_owned()] } else { zone.layers.seq().into_iter().map(|layer| layer.name()).collect() };
        let bounds = crate::pcb::board_bbox::zone_bbox(zone);
        line.push_str(&format!(". keepout {} on {}: {},{} to {},{}", zone.name, layers.join(" "), mm(bounds.left()), mm(bounds.top()), mm(bounds.right()), mm(bounds.bottom())));
    }
    line
}

pub fn footprint_text(design: &Design, name: &str, text: &str) -> Result<LibraryText, PartError> {
    let mut footprint = parse_footprint(text).map_err(|error| PartError::Spec(error.to_string()))?;
    footprint.fpid = LibId { library: String::new(), item: name.to_owned() };
    let errors = footprint_errors(design, &footprint);
    if !errors.is_empty() {
        return Err(PartError::Spec(format!("the footprint checker finds: {}", errors.join("; "))));
    }
    let mut summary = json!({ "pads": footprint.pads.len() });
    if !footprint.pads.is_empty() {
        let (low, high) = pad_box(&footprint);
        summary["pads_box_mm"] = json!([mm(low.x), mm(low.y), mm(high.x), mm(high.y)]);
    }
    if let Some((low, high)) = body_box(&footprint) {
        summary["body_mm"] = json!([mm(high.x - low.x), mm(high.y - low.y)]);
    }
    let yard = courtyard(&footprint, F_CRTYD);
    summary["courtyard_mm"] = if yard.outline_count() > 0 { let bbox = yard.bbox(0); json!([bbox.width() as f64 / 1e6, bbox.height() as f64 / 1e6]) } else { json!("none: draw a closed outline on F.CrtYd") };
    Ok(LibraryText { text: write_footprint(&footprint), summary })
}

pub fn symbols_text(text: &str) -> Result<LibraryText, PartError> {
    let library = parse_symbol_lib(text).map_err(|error| PartError::Spec(error.to_string()))?;
    if library.symbols.is_empty() {
        return Err(PartError::Spec("the library has no symbol".to_owned()));
    }
    let symbols: Vec<Value> = library.symbols.iter().map(|symbol| {
        let pins = symbol.items.iter().filter(|item| matches!(item, LibItem::Pin(_))).count();
        json!({ "symbol": symbol.name, "pins": pins })
    }).collect();
    Ok(LibraryText { text: write_symbol_lib(&library), summary: json!({ "symbols": symbols }) })
}
