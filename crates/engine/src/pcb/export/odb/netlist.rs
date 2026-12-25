// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_netlist.cpp.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::pcb::board::Board;
use crate::pcb::layer::*;
use crate::pcb::padstack::PadShape;
use crate::pcb::track::BoardTrack;

use super::util::{gen_legal_net_name, Units};

struct NetRecord {
    netname: String,
    side: &'static str,
    hole: bool,
    drill_radius: i32,
    is_via: bool,
    x_location: i32,
    y_location: i32,
    x_size: i32,
    y_size: i32,
    soldermask: i32,
}

fn soldermask(layers: Lset) -> i32 {
    let mut value = 3;
    if layers.contains(F_MASK) {
        value &= !1;
    }
    if layers.contains(B_MASK) {
        value &= !2;
    }
    value
}

fn net_name(board: &Board, code: i32) -> String {
    if code == 0 {
        return "$NONE$".into();
    }
    board.nets.get(code as usize).cloned().unwrap_or_default()
}

fn init_via_net_points(board: &Board, records: &mut BTreeMap<i32, Vec<NetRecord>>) {
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        let (top, bottom) = via.layer_pair();
        let side = if top == F_CU && bottom == B_CU {
            "B"
        } else if top == F_CU {
            "T"
        } else if bottom == B_CU {
            "D"
        } else {
            continue;
        };
        let code = via.net.max(0);
        records.entry(code).or_default().push(NetRecord {
            netname: net_name(board, code),
            side,
            hole: true,
            drill_radius: via.drill_value(&board.legacy, board.net_name(via.net)),
            is_via: true,
            x_location: via.pos.x,
            y_location: -via.pos.y,
            x_size: 0,
            y_size: 0,
            soldermask: soldermask(via.board_layer_set(board)),
        });
    }
}

fn init_pad_net_points(board: &Board, records: &mut BTreeMap<i32, Vec<NetRecord>>) {
    let copper = Lset::all_cu_mask(board.copper_layer_count);
    for fp in &board.footprints {
        for pad in &fp.pads {
            let layers = pad.padstack.layer_set;
            let copper_layers = layers.and(copper);
            if !copper_layers.any() {
                continue;
            }
            let side = match (copper_layers.contains(F_CU), copper_layers.contains(B_CU)) {
                (true, true) => "B",
                (true, false) => "T",
                (false, true) => "D",
                (false, false) => continue,
            };
            let code = pad.net.max(0);
            let drill = pad.padstack.drill.size;
            let hole = drill.x > 0 && drill.y > 0;
            let size = pad.size(F_CU);
            records.entry(code).or_default().push(NetRecord {
                netname: if code == 0 { "$NONE$".into() } else { net_name(board, code) },
                side,
                hole,
                drill_radius: if hole { drill.x.min(drill.y) } else { 0 },
                is_via: false,
                x_location: pad.pos.x,
                y_location: -pad.pos.y,
                x_size: size.x,
                y_size: if pad.shape(F_CU) == PadShape::Circle { size.x } else { size.y },
                soldermask: soldermask(layers),
            });
        }
    }
}

pub fn write_netlist(board: &Board, units: &Units) -> String {
    let mut records = BTreeMap::new();
    init_via_net_points(board, &mut records);
    init_pad_net_points(board, &mut records);
    let mut out = String::from("H optimize n staggered n\n");
    for (code, records) in &records {
        let _ = writeln!(out, "${code} {}", gen_legal_net_name(&records[0].netname));
    }
    out.push_str("#\n#Netlist points\n#\n");
    for (code, records) in &records {
        for record in records {
            let _ = write!(out, "{code} ");
            if record.hole {
                units.write_data(&mut out, f64::from(record.drill_radius));
            } else {
                out.push('0');
            }
            out.push(' ');
            units.write_data(&mut out, f64::from(record.x_location));
            out.push(' ');
            units.write_data(&mut out, f64::from(record.y_location));
            let _ = write!(out, " {} ", record.side);
            if !record.hole {
                units.write_data(&mut out, f64::from(record.x_size));
                out.push(' ');
                units.write_data(&mut out, f64::from(record.y_size));
                out.push(' ');
            }
            let exposure = match record.soldermask {
                3 => "c",
                2 => "s",
                1 => "p",
                _ => "e",
            };
            let _ = write!(out, "e {exposure}");
            if record.hole {
                out.push_str(" staggered 0 0 0");
            }
            if record.is_via {
                out.push_str(" v");
            }
            out.push('\n');
        }
    }
    out
}
