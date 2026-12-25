// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp (the shared helpers) and common/io/kicad/kicad_io_utils.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::Writer;

use super::layer::*;
use super::parser::FpFrame;
use super::polyline::{LineChain, PolySegment};
use super::trigo::rotate_point;
use super::units::{format_internal_units, format_internal_units_xy, push_internal_units_xy};

pub const CTL_OMIT_PAD_NETS: u32 = 1 << 1;
pub const CTL_OMIT_UUIDS: u32 = 1 << 2;
pub const CTL_OMIT_INITIAL_COMMENTS: u32 = 1 << 3;
pub const CTL_OMIT_PATH: u32 = 1 << 4;
pub const CTL_OMIT_AT: u32 = 1 << 5;
pub const CTL_OMIT_LIBNAME: u32 = 1 << 7;
pub const CTL_OMIT_FOOTPRINT_VERSION: u32 = 1 << 8;
pub const CTL_FOR_BOARD: u32 = CTL_OMIT_INITIAL_COMMENTS | CTL_OMIT_FOOTPRINT_VERSION;
pub const CTL_FOR_LIBRARY: u32 = CTL_OMIT_PAD_NETS | CTL_OMIT_UUIDS | CTL_OMIT_PATH | CTL_OMIT_AT | CTL_OMIT_LIBNAME;

pub struct Out<'b> {
    pub w: Writer,
    pub ctl: u32,
    pub copper_layer_count: Option<i32>,
    pub board_layers: Option<Lset>,
    pub nets: &'b [String],
    pub group_locked: std::collections::HashSet<Kiid>,
    pub legacy: Option<&'b super::legacy_settings::LegacySettings>,
    pub board: Option<&'b super::board::Board>,
}

pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub fn iu(value: i32) -> String {
    format_internal_units(value)
}

pub fn xy(point: V2) -> String {
    format_internal_units_xy(point.x, point.y)
}

fn in_frame(point: V2, frame: Option<&FpFrame>) -> V2 {
    match frame {
        Some(frame) => rotate_point(point - frame.pos, -frame.orient),
        None => point,
    }
}

pub fn fp_xy(point: V2, frame: Option<&FpFrame>) -> String {
    xy(in_frame(point, frame))
}

pub fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

impl<'b> Out<'b> {
    pub fn new(ctl: u32, copper_layer_count: Option<i32>, nets: &'b [String]) -> Out<'b> {
        Out { w: Writer::new(), ctl, copper_layer_count, board_layers: None, nets, group_locked: Default::default(), legacy: None, board: None }
    }

    pub fn format_in_parallel<T: Sync>(&mut self, items: &[T], chunk: usize, format: impl Fn(&mut Out<'b>, &T) + Sync) {
        use rayon::prelude::*;
        let parts: Vec<Writer> = items
            .par_chunks(chunk)
            .map(|items| {
                let mut part = Out { w: Writer::new(), group_locked: self.group_locked.clone(), ..*self };
                for item in items {
                    format(&mut part, item);
                }
                part.w
            })
            .collect();
        for part in parts {
            self.w.append(part);
        }
    }

    pub fn print(&mut self, text: &str) {
        self.w.raw(text);
    }

    pub fn net_name(&self, code: i32) -> &str {
        usize::try_from(code).ok().and_then(|c| self.nets.get(c)).map(String::as_str).unwrap_or("")
    }

    pub fn format_bool(&mut self, key: &str, value: bool) {
        self.print(&format!("({key} {})", yes_no(value)));
    }

    pub fn format_opt_bool(&mut self, key: &str, value: Option<bool>) {
        match value {
            Some(value) => self.format_bool(key, value),
            None => self.print(&format!("({key} none)")),
        }
    }

    pub fn format_uuid(&mut self, uuid: &Kiid) {
        self.print(&format!("(uuid {})", quote(&uuid.to_string())));
    }

    pub fn format_layer(&mut self, layer: PcbLayerId, knockout: bool) {
        self.print(&format!("(layer {} {})", quote(&layer.name()), if knockout { "knockout" } else { "" }));
    }

    pub fn format_layers(&mut self, mask: Lset, enumerate: bool, zone: bool) {
        let cu_board_mask = Lset::all_cu_mask(self.copper_layer_count.unwrap_or(MAX_CU_LAYERS));
        let fr_bk = Lset::of(&[B_CU, F_CU]);
        let mut mask = mask;
        let mut output = String::new();
        if !enumerate {
            if mask.and(cu_board_mask) == cu_board_mask {
                output += &format!(" {}", quote("*.Cu"));
                mask = mask.without(Lset::all_cu());
            } else if mask.and(cu_board_mask) == fr_bk {
                output += &format!(" {}", quote(if zone { "F&B.Cu" } else { "*.Cu" }));
                mask = mask.without(fr_bk);
            }
            for (pair, wildcard) in [
                ([B_ADHES, F_ADHES], "*.Adhes"),
                ([B_PASTE, F_PASTE], "*.Paste"),
                ([B_SILKS, F_SILKS], "*.SilkS"),
                ([B_MASK, F_MASK], "*.Mask"),
                ([B_CRTYD, F_CRTYD], "*.CrtYd"),
                ([B_FAB, F_FAB], "*.Fab"),
            ] {
                let set = Lset::of(&pair);
                if mask.and(set) == set {
                    output += &format!(" {}", quote(wildcard));
                    mask = mask.without(set);
                }
            }
        }
        for layer in mask.seq() {
            output += &format!(" {}", quote(&layer.name()));
        }
        self.print(&format!("(layers {output})"));
    }

    pub fn format_poly_pts(&mut self, chain: &LineChain, frame: Option<&FpFrame>) {
        self.print("(pts");
        let mut text = String::new();
        for segment in chain.segments() {
            match segment {
                PolySegment::Point(point) => {
                    let point = in_frame(point, frame);
                    text.clear();
                    text.push_str("(xy ");
                    push_internal_units_xy(&mut text, point.x, point.y);
                    text.push(')');
                    self.print(&text);
                }
                PolySegment::Arc(arc) => self.print(&format!(
                    "(arc (start {}) (mid {}) (end {}))",
                    fp_xy(arc.start, frame),
                    fp_xy(arc.mid, frame),
                    fp_xy(arc.end, frame)
                )),
            }
        }
        self.print(")");
    }
}
