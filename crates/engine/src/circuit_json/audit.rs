use crate::sexpr::{List, Node, parse};

use super::Error;
use super::report::{Category, Report};

fn atom<'a>(node: &Node<'a>) -> Option<&'a str> {
    match node {
        Node::Atom(atom) => Some(atom.raw),
        Node::List(_) => None,
    }
}

fn head<'a>(list: &List<'a>) -> &'a str {
    list.items.first().and_then(atom).unwrap_or("")
}

fn carried(parent: &str) -> &'static [&'static str] {
    match parent {
        "kicad_pcb" => &["version", "generator", "generator_version", "general", "layers", "setup", "net", "footprint", "segment", "arc", "via", "zone", "gr_line", "gr_rect", "gr_circle", "gr_arc", "gr_poly", "gr_text"],
        "general" => &["thickness"],
        "setup" => &["aux_axis_origin"],
        "footprint" => &["layer", "at", "property", "attr", "pad", "fp_line", "fp_rect", "fp_circle", "fp_arc", "fp_poly", "fp_text", "zone"],
        "property" | "gr_text" | "fp_text" => &["at", "layer", "effects", "hide"],
        "effects" => &["font", "justify", "hide"],
        "font" => &["size", "thickness"],
        "pad" => &["at", "size", "drill", "layers", "net", "pinfunction", "roundrect_rratio", "chamfer_ratio", "chamfer", "rect_delta", "options", "primitives", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio"],
        "drill" => &["offset"],
        "primitives" => &["gr_poly"],
        "segment" | "arc" => &["start", "mid", "end", "width", "layer", "net"],
        "via" => &["at", "size", "drill", "layers", "net", "tenting"],
        "zone" => &["net", "net_name", "layer", "layers", "polygon", "filled_polygon", "keepout", "name"],
        "gr_line" | "gr_rect" | "gr_circle" | "gr_arc" | "gr_poly" | "fp_line" | "fp_rect" | "fp_circle" | "fp_arc" | "fp_poly" => &["start", "mid", "end", "center", "pts", "layer", "layers", "stroke", "fill", "width"],
        "stroke" => &["width", "type"],
        _ => &[],
    }
}

fn walk(list: &List<'_>, path: &str, report: &mut Report) {
    let name = head(list);
    let allowed = carried(name);
    for child in list.items.iter().skip(1) {
        let Node::List(child) = child else { continue };
        let child_name = head(child);
        if child_name.is_empty() {
            continue;
        }
        let off = child.items.len() == 2 && child.items.get(1).and_then(atom) == Some("no");
        if off {
            continue;
        }
        if matches!(child_name, "uuid" | "tstamp") {
            report.add(Category::Field, "item identifiers (uuid)", "");
        } else if !allowed.contains(&child_name) {
            let inside = if path.is_empty() { child_name.to_owned() } else { format!("{path}.{child_name}") };
            report.add(Category::Field, format!("board file: {inside}"), "");
        } else if !matches!(child_name, "layers" | "at" | "net" | "pts" | "polygon" | "filled_polygon" | "keepout" | "options" | "tenting" | "size") {
            let inside = if path.is_empty() { child_name.to_owned() } else { format!("{path}.{child_name}") };
            walk(child, &inside, report);
        }
    }
}

pub(super) fn audit(source: &str, report: &mut Report) -> Result<(), Error> {
    let root = parse(source).map_err(|error| Error::Board(error.to_string()))?;
    walk(&root, "", report);
    Ok(())
}
