use std::collections::BTreeMap;

use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::drawing_bbox;
use crate::pcb::layer::{B_CU, B_MASK, B_PASTE, B_SILKS, F_CU, F_MASK, F_PASTE, F_SILKS};
use crate::pcb::pad::PadAttrib;

use super::super::names::pad_label;
use super::super::summary;
use super::{Cause, Pass, Raw, count, listed};

pub(super) fn fab(board: &Board) -> Pass {
    let mut looked_at = 0;
    let mut covered: BTreeMap<(&str, &str), Vec<(String, String, crate::geom::V2)>> = BTreeMap::new();
    for footprint in &board.footprints {
        for (p, pad) in footprint.pads.iter().enumerate().filter(|(_, pad)| !pad.number.is_empty() && matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Smd)) {
            looked_at += 1;
            let through = pad.attribute == PadAttrib::Pth;
            let open = |mask| footprint.pads.iter().any(|other| other.number == pad.number && other.padstack.layer_set.contains(mask));
            let shut = |copper, mask| pad.is_on_layer(copper) && !open(mask);
            let side = match (shut(F_CU, F_MASK), shut(B_CU, B_MASK)) {
                (true, true) => "both",
                (true, false) => "front",
                (false, true) => "back",
                (false, false) => continue,
            };
            covered.entry((if through { "through-hole" } else { "SMD" }, side)).or_default().push((pad_label(footprint, p), footprint.reference().to_owned(), pad.pos));
        }
    }
    let mut found = Vec::new();
    for ((kind, side), pads) in covered {
        let mut refs: Vec<String> = pads.iter().map(|(_, part, _)| part.clone()).collect();
        refs.sort();
        refs.dedup();
        let names: Vec<String> = pads.iter().map(|(name, _, _)| name.clone()).collect();
        let sides = if side == "both" { "either side" } else { side };
        let (kept, wanted) = match side {
            "both" => ("none", if kind == "SMD" { "front" } else { "both" }),
            "front" if kind == "SMD" => ("none", "front"),
            "back" if kind == "SMD" => ("none", "back"),
            "front" => ("back", "both"),
            _ => ("front", "both"),
        };
        let what = format!("solder mask covers {} on {}{}, so they cannot be soldered there", count(pads.len(), &format!("{kind} pad")), if side == "both" { "" } else { "the " }, sides);
        let fix = format!("kelvin.patch(kelvin.find({{kind: \"pad\", fields: [\"id\", \"ref\", \"pad\", \"type\", \"mask\"]}}).filter((p) => p.type === \"{}\" && p.mask === \"{kept}\"), {{mask: \"{wanted}\"}}), unless the cover is meant", if kind == "SMD" { "smd" } else { "pth" });
        found.push(Raw::new(Cause::CoveredPad, pads[0].2, refs, Vec::new(), listed(&names, 4), what, fix).sized(pads.len() as f64));
    }
    if let Some(outline) = summary::outline(board) {
        let mut outside: BTreeMap<String, (usize, crate::geom::V2)> = BTreeMap::new();
        for drawing in &board.drawings {
            let layer = drawing.layer();
            if !(layer.is_copper() || [F_MASK, B_MASK, F_PASTE, B_PASTE, F_SILKS, B_SILKS].contains(&layer)) || matches!(drawing, Drawing::ReferenceImage(_)) {
                continue;
            }
            looked_at += 1;
            if let Some(area) = drawing_bbox(board, None, drawing).filter(|area| !area.intersects(&outline)) {
                outside.entry(layer.standard_name()).or_insert((0, area.center())).0 += 1;
            }
        }
        if let Some(&(_, at)) = outside.values().next() {
            let layers: Vec<String> = outside.iter().map(|(layer, (drawings, _))| format!("{drawings} on {layer}")).collect();
            let [x1, y1, x2, y2] = [outline.left(), outline.top(), outline.right(), outline.bottom()].map(|edge| super::mm(edge.into()));
            let what = format!("drawings lie wholly outside the board outline on layers that go to the fab: {}", layers.join(", "));
            let fix = format!("for (const kind of [\"text\", \"shape\"]) kelvin.patch(kelvin.find({{kind}}).filter((d) => {}.includes(d.layer) && ((d.x ?? d.x1) < {x1} || (d.x ?? d.x1) > {x2} || (d.y ?? d.y1) < {y1} || (d.y ?? d.y1) > {y2})), {{layer: \"Dwgs.User\"}})", serde_json::json!(outside.keys().collect::<Vec<_>>()));
            found.push(Raw::new(Cause::OutsideBoard, at, Vec::new(), Vec::new(), "outside the outline".to_owned(), what, fix).sized(outside.values().map(|(drawings, _)| *drawings as f64).sum()));
        }
    }
    Pass { looked_at, not_judged: 0, found }
}
