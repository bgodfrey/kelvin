// Port of KiCad 10.0.8 pcbnew/exporters/export_d356.cpp.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::pcb::board::Board;
use crate::pcb::layer::*;
use crate::pcb::pad::PadAttrib;
use crate::pcb::padstack::PadShape;
use crate::pcb::padstack::PadstackMode;
use crate::pcb::track::BoardTrack;
use crate::pcb::units::{ki_round, IU_PER_MILS};

use super::BoardFile;

#[derive(Debug, Clone, Default)]
struct D356Record {
    smd: bool,
    hole: bool,
    netname: String,
    refdes: String,
    pin: String,
    midpoint: bool,
    drill: i32,
    mechanical: bool,
    access: i32,
    soldermask: i32,
    start_layer: i32,
    end_layer: i32,
    x_location: i32,
    y_location: i32,
    x_size: i32,
    y_size: i32,
    rotation: i32,
}

pub struct Ipc356dWriter<'a> {
    pcb: &'a Board,
    board_file: BoardFile,
    do_not_export_unconnected_pads: bool,
}

fn physical_layer(pcb: &Board, layer: PcbLayerId) -> i32 {
    if layer == B_CU {
        return pcb.copper_layer_count;
    }
    let ordinal = if layer == F_CU { 0 } else { (layer.0 - B_CU.0) / 2 };
    ordinal + 1
}

fn compute_pad_access_code(pcb: &Board, layer_mask: Lset) -> i32 {
    let layer_mask = layer_mask.and(Lset::all_cu());
    if !layer_mask.any() {
        return -1;
    }
    if layer_mask.contains(F_CU) && layer_mask.contains(B_CU) {
        return 0;
    }
    if layer_mask.contains(F_CU) {
        return 1;
    }
    if layer_mask.contains(B_CU) {
        return pcb.copper_layer_count;
    }
    for layer in Lset::all_cu_mask(pcb.copper_layer_count).cu_stack() {
        if layer != F_CU && layer_mask.contains(layer) {
            return physical_layer(pcb, layer);
        }
    }
    -1
}

fn iu_to_d356(iu: i32, clamp: i32) -> i32 {
    ki_round(f64::from(iu) / (IU_PER_MILS / 10.0)).clamp(-clamp, clamp)
}

fn via_access_code(pcb: &Board, top_layer: PcbLayerId, bottom_layer: PcbLayerId) -> i32 {
    if top_layer == F_CU && bottom_layer == B_CU {
        return 0;
    }
    if top_layer == F_CU {
        return 1;
    }
    if bottom_layer == B_CU {
        return pcb.copper_layer_count;
    }
    physical_layer(pcb, top_layer)
}

fn build_via_testpoints(pcb: &Board, records: &mut Vec<D356Record>) {
    let origin = pcb.design.aux_origin;
    for track in &pcb.tracks {
        let BoardTrack::Via(via) = track else { continue };
        let mut rk = D356Record {
            hole: true,
            netname: pcb.net_name(via.net).to_string(),
            refdes: "VIA".to_string(),
            midpoint: true,
            drill: via.drill_value(&pcb.legacy, pcb.net_name(via.net)),
            ..D356Record::default()
        };
        let (top_layer, bottom_layer) = via.layer_pair();
        rk.access = via_access_code(pcb, top_layer, bottom_layer);
        if rk.access != 0 {
            rk.start_layer = physical_layer(pcb, top_layer);
            rk.end_layer = physical_layer(pcb, bottom_layer);
        }
        rk.x_location = via.pos.x - origin.x;
        rk.y_location = origin.y - via.pos.y;
        let width = |layer: PcbLayerId| via.padstack.copper_layer(layer).shape.size.x;
        rk.x_size = if rk.access == 1 {
            width(F_CU)
        } else if rk.access == pcb.copper_layer_count {
            width(B_CU)
        } else if via.padstack.mode != PadstackMode::Normal {
            width(F_CU).min(width(B_CU))
        } else {
            width(F_CU)
        };
        if via.padstack.front_mask.unwrap_or(pcb.design.tent_vias_front) {
            rk.soldermask |= 1;
        }
        if via.padstack.back_mask.unwrap_or(pcb.design.tent_vias_back) {
            rk.soldermask |= 2;
        }
        records.push(rk);
    }
}

fn sanitize_d356_name(netname: &str, upper: bool) -> String {
    netname
        .encode_utf16()
        .map(|unit| match unit {
            0x21..=0x7e if upper && (u16::from(b'a')..=u16::from(b'z')).contains(&unit) => (unit as u8 - b'a' + b'A') as char,
            0x21..=0x7e => unit as u8 as char,
            _ => '?',
        })
        .collect()
}

fn d356_alias(index: i32) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut alias = String::from("M");
    let mut div = 36 * 36 * 36;
    while div > 0 {
        alias.push(DIGITS[((index / div) % 36) as usize] as char);
        div /= 36;
    }
    alias
}

fn put_str(out: &mut Vec<u8>, text: &str, width: usize, precision: usize) {
    put_bytes(out, text.as_bytes(), width, precision);
}

fn put_bytes(out: &mut Vec<u8>, text: &[u8], width: usize, precision: usize) {
    let bytes = &text[..text.len().min(precision)];
    out.extend_from_slice(bytes);
    out.resize(out.len() + width.saturating_sub(bytes.len()), b' ');
}

fn signed7(value: i32) -> String {
    format!("{}{:06}", if value < 0 { '-' } else { '+' }, value.unsigned_abs())
}

impl<'a> Ipc356dWriter<'a> {
    pub fn new(pcb: &'a Board, board_file: BoardFile) -> Ipc356dWriter<'a> {
        Ipc356dWriter { pcb, board_file, do_not_export_unconnected_pads: false }
    }

    pub fn set_do_not_export_unconnected_pads(&mut self, on: bool) {
        self.do_not_export_unconnected_pads = on;
    }

    fn build_pad_testpoints(&self, records: &mut Vec<D356Record>) {
        let pcb = self.pcb;
        let origin = pcb.design.aux_origin;
        for footprint in &pcb.footprints {
            for pad in &footprint.pads {
                let access = compute_pad_access_code(pcb, pad.padstack.layer_set);
                if access == -1 {
                    continue;
                }
                if self.do_not_export_unconnected_pads && pad.net == 0 {
                    continue;
                }
                let drill = pad.padstack.drill.size;
                let access_layer = if footprint.is_flipped() { B_CU } else { F_CU };
                let size = pad.size(access_layer);
                let mut rotation = -pad.padstack.orientation.degrees() as i32;
                if rotation < 0 {
                    rotation += 360;
                }
                let mut soldermask = 3;
                if pad.padstack.layer_set.contains(F_MASK) {
                    soldermask &= !1;
                }
                if pad.padstack.layer_set.contains(B_MASK) {
                    soldermask &= !2;
                }
                records.push(D356Record {
                    access,
                    netname: pcb.net_name(pad.net).to_string(),
                    pin: pad.number.clone(),
                    refdes: footprint.reference().to_string(),
                    midpoint: pad.number.is_empty(),
                    drill: drill.x.min(drill.y),
                    hole: drill.x.min(drill.y) != 0,
                    smd: matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn),
                    mechanical: pad.attribute == PadAttrib::Npth,
                    x_location: pad.pos.x - origin.x,
                    y_location: origin.y - pad.pos.y,
                    x_size: size.x,
                    y_size: if pad.shape(access_layer) == PadShape::Circle { 0 } else { size.y },
                    rotation,
                    soldermask,
                    ..D356Record::default()
                });
            }
        }
    }

    fn write_d356_records(&self, records: &mut Vec<D356Record>, out: &mut Vec<u8>) {
        let nc = "N/C".to_string();
        let mut d356_net_map: BTreeMap<String, String> = BTreeMap::new();
        let mut d356_net_set: BTreeSet<String> = BTreeSet::from([nc.clone()]);
        let mut canon_count: BTreeMap<String, i32> = BTreeMap::new();
        for rk in records.iter() {
            if !rk.netname.is_empty() && !d356_net_map.contains_key(&rk.netname) {
                d356_net_map.insert(rk.netname.clone(), String::new());
                *canon_count.entry(sanitize_d356_name(&rk.netname, true)).or_default() += 1;
            }
        }
        for candidate in canon_count.keys() {
            d356_net_set.insert(candidate.clone());
        }
        for (netname, canon) in &mut d356_net_map {
            let candidate = sanitize_d356_name(netname, true);
            if candidate.encode_utf16().count() <= 14 && candidate != nc && canon_count[&candidate] == 1 {
                *canon = candidate;
            }
        }
        let mut alias_index = 0;
        for (netname, canon) in &mut d356_net_map {
            if !canon.is_empty() {
                continue;
            }
            loop {
                *canon = d356_alias(alias_index);
                alias_index += 1;
                if d356_net_set.insert(canon.clone()) {
                    break;
                }
            }
            let source = sanitize_d356_name(netname, false);
            let skip = source.len().saturating_sub(58);
            out.extend_from_slice(b"P  NNAME");
            put_str(out, canon, 5, 5);
            out.push(b' ');
            put_str(out, &source[skip..], 66, 66);
            out.push(b'\n');
        }
        let signal_name = |rk: &D356Record| -> String {
            if rk.netname.is_empty() { nc.clone() } else { d356_net_map[&rk.netname].clone() }
        };
        records.sort_by_key(|rk| signal_name(rk));
        let copper_count = self.pcb.copper_layer_count;
        for rk in records.iter() {
            let d356_net = signal_name(rk);
            let blind_or_buried = rk.start_layer != 0;
            let rktype = if rk.smd {
                327
            } else if rk.mechanical {
                367
            } else if blind_or_buried {
                307
            } else {
                317
            };
            let write_component = |out: &mut Vec<u8>, op_code: i32, midpoint: bool| {
                out.extend_from_slice(format!("{op_code:03}").as_bytes());
                put_str(out, &d356_net, 14, 14);
                out.extend_from_slice(b"   ");
                put_str(out, &rk.refdes, 6, 6);
                out.push(if rk.pin.is_empty() { b' ' } else { b'-' });
                put_str(out, &rk.pin, 4, 4);
                out.push(if midpoint { b'M' } else { b' ' });
            };
            let location = format!(
                "A{:02}X{}Y{}",
                rk.access,
                signed7(iu_to_d356(rk.x_location, 999999)),
                signed7(iu_to_d356(rk.y_location, 999999))
            );
            let access_and_size = format!(
                "{location}X{:04}Y{:04}R{:03}",
                iu_to_d356(rk.x_size, 9999),
                iu_to_d356(rk.y_size, 9999),
                rk.rotation
            );
            write_component(out, rktype, rk.midpoint);
            if rk.hole {
                out.extend_from_slice(
                    format!("D{:04}{}", iu_to_d356(rk.drill, 9999), if rk.mechanical { 'U' } else { 'P' }).as_bytes(),
                );
            } else {
                out.extend_from_slice(b"      ");
            }
            if blind_or_buried {
                out.extend_from_slice(format!("{location}{:14}", "").as_bytes());
            } else {
                out.extend_from_slice(access_and_size.as_bytes());
            }
            out.extend_from_slice(format!(" S{}", rk.soldermask).as_bytes());
            if blind_or_buried {
                out.extend_from_slice(format!("L{:02}L{:02}\n", rk.start_layer, rk.end_layer).as_bytes());
            } else {
                out.extend_from_slice(format!("{:6}\n", "").as_bytes());
            }
            if blind_or_buried && (rk.start_layer == 1 || rk.end_layer == copper_count) {
                write_component(out, 27, false);
                out.extend_from_slice(b"      ");
                out.extend_from_slice(access_and_size.as_bytes());
                out.extend_from_slice(format!(" S{}{:6}\n", rk.soldermask, "").as_bytes());
            }
        }
    }

    pub fn write(&self, filename: &Path) -> bool {
        let mut records = Vec::new();
        build_via_testpoints(self.pcb, &mut records);
        self.build_pad_testpoints(&mut records);
        let mut out = Vec::new();
        let write_record = |out: &mut Vec<u8>, record: &str| {
            put_bytes(out, &record.as_bytes()[..record.len().min(72)], 80, 80);
            out.push(b'\n');
        };
        write_record(&mut out, &format!("P  JOB   {}", self.board_file.name()));
        write_record(&mut out, "P  CODE  00");
        write_record(&mut out, "P  UNITS CUST 0");
        write_record(&mut out, "P  arrayDim   N");
        write_record(&mut out, "P  VER   IPC-D-356A");
        write_record(&mut out, "P  IMAGE PRIMARY");
        self.write_d356_records(&mut records, &mut out);
        write_record(&mut out, "999");
        crate::richio::write_text_output(filename, &out).is_ok()
    }
}
