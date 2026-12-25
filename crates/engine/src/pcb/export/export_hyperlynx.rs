// Port of KiCad 10.0.8 pcbnew/exporters/export_hyperlynx.cpp.

use std::fmt::Write;

use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::*;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::setup::{is_prm_specified, StackupItemType};
use crate::pcb::track::{BoardTrack, Track, Via, via_layer_set};
use crate::pcb::trigo::calc_arc_center;
use crate::pcb::units::format_g;
use crate::pcb::zone::Zone;

fn iu2hyp(iu: f64) -> f64 {
    iu / 1e9 / 0.0254
}

#[derive(Clone)]
struct HyperlynxPadStack {
    id: usize,
    drill: i32,
    shape: PadShape,
    sx: i32,
    sy: i32,
    angle: f64,
    layers: Lset,
}

impl HyperlynxPadStack {
    fn from_pad(pad: &Pad) -> HyperlynxPadStack {
        let size = pad.size(F_CU);
        let mut angle = 180.0 - pad.padstack.orientation.degrees();
        if angle < 0.0 {
            angle += 360.0;
        }
        HyperlynxPadStack { id: 0, drill: pad.padstack.drill.size.x, shape: pad.shape(F_CU), sx: size.x, sy: size.y, angle, layers: pad.padstack.layer_set }
    }

    fn from_via(board: &Board, via: &Via) -> HyperlynxPadStack {
        let width = via.padstack.copper_layer(F_CU).shape.size.x;
        HyperlynxPadStack {
            id: 0,
            drill: via.drill_value(&board.legacy, board.net_name(via.net)),
            shape: PadShape::Circle,
            sx: width,
            sy: width,
            angle: 0.0,
            layers: via_layer_set(board, via),
        }
    }

    fn same(&self, other: &HyperlynxPadStack) -> bool {
        self.shape == other.shape && self.drill == other.drill && self.sx == other.sx && self.sy == other.sy && self.layers == other.layers && self.angle == other.angle
    }
}

fn format_pad_shape(stack: &HyperlynxPadStack) -> String {
    let shape_id = match stack.shape {
        PadShape::Circle | PadShape::Oval => 0,
        PadShape::RoundRect => 2,
        PadShape::Rectangle => 1,
        _ => 0,
    };
    format!("{shape_id}, {:.9}, {:.9}, {:.1}, M", iu2hyp(f64::from(stack.sx)), iu2hyp(f64::from(stack.sy)), stack.angle)
}

fn at_most(text: &str, n: usize) -> &str {
    let mut end = n.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

enum NetObject<'a> {
    Pad(&'a Pad, &'a str, usize),
    Via(&'a Via, usize),
    Track(&'a Track),
    Zone(&'a Zone),
}

struct HyperlynxExporter<'a> {
    board: &'a Board,
    out: String,
    pad_stacks: Vec<HyperlynxPadStack>,
    pad_map: Vec<Vec<usize>>,
    via_map: Vec<Option<usize>>,
    poly_id: i32,
}

impl<'a> HyperlynxExporter<'a> {
    fn print(&mut self, nest_level: usize, text: &str) {
        for _ in 0..nest_level {
            self.out.push_str("  ");
        }
        self.out.push_str(text);
    }

    fn add_pad_stack(&mut self, mut stack: HyperlynxPadStack) -> usize {
        if let Some(found) = self.pad_stacks.iter().position(|p| p.same(&stack)) {
            return found;
        }
        stack.id = self.pad_stacks.len();
        self.pad_stacks.push(stack);
        self.pad_stacks.len() - 1
    }

    fn generate_headers(&mut self) {
        self.print(0, "{VERSION=2.14}\n");
        self.print(0, "{UNITS=ENGLISH LENGTH}\n\n");
    }

    fn write_single_pad_stack(&mut self, index: usize) {
        let stack = self.pad_stacks[index].clone();
        let layer_mask = Lset::all_cu_mask(self.board.copper_layer_count);
        let out_layers = stack.layers.and(layer_mask);
        if !out_layers.any() {
            return;
        }
        self.print(0, &format!("{{PADSTACK={}, {:.9}\n", stack.id, iu2hyp(f64::from(stack.drill))));
        if out_layers == layer_mask {
            self.print(1, &format!("(\"MDEF\", {})\n", format_pad_shape(&stack)));
        } else {
            for layer in out_layers.seq() {
                self.print(1, &format!("(\"{}\", {})\n", self.board.layer_name(layer), format_pad_shape(&stack)));
            }
        }
        self.print(0, "}\n\n");
    }

    fn write_board_info(&mut self, file_name: &str, errors: &mut Vec<String>) -> bool {
        self.print(0, &format!("{{BOARD \"{file_name}\"\n"));
        let (success, outlines) = board_polygon_outlines(self.board, false);
        if !success {
            errors.push("Board outline is malformed. Run DRC for a full analysis.".to_string());
            return false;
        }
        for o in 0..outlines.outline_count() {
            let outline = outlines.coutline(o);
            for i in 0..outline.segment_count() {
                let s = outline.segment(i);
                let line = format!(
                    "(PERIMETER_SEGMENT X1={:.9} Y1={:.9} X2={:.9} Y2={:.9})\n",
                    iu2hyp(f64::from(s.a.x)),
                    iu2hyp(f64::from(-s.a.y)),
                    iu2hyp(f64::from(s.b.x)),
                    iu2hyp(f64::from(-s.b.y))
                );
                self.print(1, &line);
            }
        }
        self.print(0, "}\n\n");
        true
    }

    fn write_stackup_info(&mut self) {
        let stackup = board_stackup(self.board);
        self.print(0, "{STACKUP\n");
        let mut layer_name = String::new();
        for item in &stackup.items {
            match item.item_type {
                StackupItemType::Copper => {
                    layer_name = self.board.layer_name(item.layer);
                    let plating_thickness = 0;
                    let resistivity = 1.724e-8;
                    let line = format!(
                        "(SIGNAL T={} P={} C={} L=\"{}\" M=COPPER)\n",
                        format_g(iu2hyp(f64::from(item.sublayers[0].thickness)), 6),
                        format_g(iu2hyp(f64::from(plating_thickness)), 6),
                        format_g(resistivity, 6),
                        at_most(&layer_name, 20)
                    );
                    self.print(1, &line);
                }
                StackupItemType::Dielectric if item.sublayers.len() < 2 => {
                    let line = format!(
                        "(DIELECTRIC T={} C={} L=\"DE_{}\" M=\"{}\")\n",
                        format_g(iu2hyp(f64::from(item.sublayers[0].thickness)), 6),
                        format_g(item.sublayers[0].epsilon_r, 6),
                        at_most(&layer_name, 17),
                        at_most(&item.sublayers[0].material, 20)
                    );
                    self.print(1, &line);
                }
                StackupItemType::Dielectric => {
                    for (idx, sublayer) in item.sublayers.iter().enumerate() {
                        let line = format!(
                            "(DIELECTRIC T={} C={} L=\"DE{idx}_{}\" M=\"{}\")\n",
                            format_g(iu2hyp(f64::from(sublayer.thickness)), 6),
                            format_g(sublayer.epsilon_r, 6),
                            at_most(&layer_name, 16),
                            at_most(&sublayer.material, 20)
                        );
                        self.print(1, &line);
                    }
                }
                StackupItemType::SolderMask => {
                    let mask_layer_name = self.board.layer_name(item.layer);
                    let material = if is_prm_specified(&item.sublayers[0].material) { item.sublayers[0].material.clone() } else { "Solder Mask".to_string() };
                    let line = format!(
                        "(DIELECTRIC T={} C={} L=\"{}\" M=\"{}\")\n",
                        format_g(iu2hyp(f64::from(item.sublayers[0].thickness)), 6),
                        format_g(item.sublayers[0].epsilon_r, 6),
                        at_most(&mask_layer_name, 20),
                        at_most(&material, 20)
                    );
                    self.print(1, &line);
                }
                _ => {}
            }
        }
        self.print(0, "}\n\n");
    }

    fn write_devices(&mut self) {
        self.print(0, "{DEVICES\n");
        for footprint in &self.board.footprints {
            let reference = if footprint.reference().is_empty() { "EMPTY" } else { footprint.reference() };
            let line = format!("(? REF=\"{reference}\" L=\"{}\")\n", self.board.layer_name(footprint.layer));
            self.print(1, &line);
        }
        self.print(0, "}\n\n");
    }

    fn write_pad_stacks(&mut self) {
        let board = self.board;
        for footprint in &board.footprints {
            let ids = footprint.pads.iter().map(|pad| self.add_pad_stack(HyperlynxPadStack::from_pad(pad))).collect();
            self.pad_map.push(ids);
        }
        for track in &board.tracks {
            let id = match track {
                BoardTrack::Via(via) => Some(self.add_pad_stack(HyperlynxPadStack::from_via(board, via))),
                BoardTrack::Track(_) => None,
            };
            self.via_map.push(id);
        }
        for index in 0..self.pad_stacks.len() {
            self.write_single_pad_stack(index);
        }
    }

    fn write_net_objects(&mut self, objects: &[NetObject<'a>]) {
        let board = self.board;
        for item in objects {
            match *item {
                NetObject::Pad(pad, reference, stack) => {
                    let reference = if reference.is_empty() { "EMPTY" } else { reference };
                    let pad_name = if pad.number.is_empty() { "1" } else { pad.number.as_str() };
                    let line = format!(
                        "(PIN X={:.10} Y={:.10} R=\"{reference}.{pad_name}\" P={})\n",
                        iu2hyp(f64::from(pad.pos.x)),
                        iu2hyp(f64::from(-pad.pos.y)),
                        self.pad_stacks[stack].id
                    );
                    self.print(1, &line);
                }
                NetObject::Via(via, stack) => {
                    let line = format!("(VIA X={:.10} Y={:.10} P={})\n", iu2hyp(f64::from(via.pos.x)), iu2hyp(f64::from(-via.pos.y)), self.pad_stacks[stack].id);
                    self.print(1, &line);
                }
                NetObject::Track(track) => match track.mid {
                    None => self.write_segment(track),
                    Some(_) => self.write_arc(track),
                },
                NetObject::Zone(zone) => {
                    for layer in zone.layers.seq() {
                        let layer_name = board.layer_name(layer);
                        let mut fill = zone.fill_poly_set(layer).clone_drop_triangulation();
                        fill.simplify();
                        for i in 0..fill.outline_count() {
                            let outline = fill.coutline(i);
                            let p0 = outline.cpoint(0);
                            let mut block = String::new();
                            let _ = writeln!(block, "{{POLYGON T=POUR L=\"{layer_name}\" ID={} X={:.10} Y={:.10}", self.poly_id, iu2hyp(f64::from(p0.x)), iu2hyp(f64::from(-p0.y)));
                            self.print(1, &block);
                            for v in 0..outline.point_count() {
                                let p = outline.cpoint(v);
                                self.print(2, &format!("(LINE X={:.10} Y={:.10})\n", iu2hyp(f64::from(p.x)), iu2hyp(f64::from(-p.y))));
                            }
                            self.print(2, &format!("(LINE X={:.10} Y={:.10})\n", iu2hyp(f64::from(p0.x)), iu2hyp(f64::from(-p0.y))));
                            self.print(1, "}\n");
                            for h in 0..fill.hole_count(i) {
                                let hole = fill.chole(i, h);
                                let ph0 = hole.cpoint(0);
                                self.print(1, &format!("{{POLYVOID ID={} X={:.10} Y={:.10}\n", self.poly_id, iu2hyp(f64::from(ph0.x)), iu2hyp(f64::from(-ph0.y))));
                                for v in 0..hole.point_count() {
                                    let p = hole.cpoint(v);
                                    self.print(2, &format!("(LINE X={:.10} Y={:.10})\n", iu2hyp(f64::from(p.x)), iu2hyp(f64::from(-p.y))));
                                }
                                self.print(2, &format!("(LINE X={:.10} Y={:.10})\n", iu2hyp(f64::from(ph0.x)), iu2hyp(f64::from(-ph0.y))));
                                self.print(1, "}\n");
                            }
                            self.poly_id += 1;
                        }
                    }
                }
            }
        }
    }

    fn write_segment(&mut self, track: &Track) {
        let line = format!(
            "(SEG X1={:.10} Y1={:.10} X2={:.10} Y2={:.10} W={:.10} L=\"{}\")\n",
            iu2hyp(f64::from(track.start.x)),
            iu2hyp(f64::from(-track.start.y)),
            iu2hyp(f64::from(track.end.x)),
            iu2hyp(f64::from(-track.end.y)),
            iu2hyp(f64::from(track.width)),
            self.board.layer_name(track.layer)
        );
        self.print(1, &line);
    }

    fn write_arc(&mut self, track: &Track) {
        let mid = track.mid.expect("an arc has a mid point");
        let center = calc_arc_center(track.start, mid, track.end);
        let (dx, dy) = (f64::from(track.start.x) - f64::from(center.x), f64::from(track.start.y) - f64::from(center.y));
        let radius = (dx * dx + dy * dy).sqrt().min(f64::from(i32::MAX) / 2.0);
        let start_end = (i64::from(track.end.x) - i64::from(track.start.x), i64::from(track.end.y) - i64::from(track.start.y));
        let start_mid = (i64::from(mid.x) - i64::from(track.start.x), i64::from(mid.y) - i64::from(track.start.y));
        let ccw = start_end.0 * start_mid.1 - start_end.1 * start_mid.0 < 0;
        let (start, end) = if ccw { (track.start, track.end) } else { (track.end, track.start) };
        let line = format!(
            "(ARC X1={:.10} Y1={:.10} X2={:.10} Y2={:.10} XC={:.10} YC={:.10} R={:.10} W={:.10} L=\"{}\")\n",
            iu2hyp(f64::from(start.x)),
            iu2hyp(f64::from(-start.y)),
            iu2hyp(f64::from(end.x)),
            iu2hyp(f64::from(-end.y)),
            iu2hyp(f64::from(center.x)),
            iu2hyp(f64::from(-center.y)),
            iu2hyp(radius),
            iu2hyp(f64::from(track.width)),
            self.board.layer_name(track.layer)
        );
        self.print(1, &line);
    }

    fn collect_net_objects(&self, netcode: i32) -> Vec<NetObject<'a>> {
        let board = self.board;
        let all_cu = Lset::all_cu_mask(MAX_CU_LAYERS);
        let check = |layers: Lset, net: i32| layers.and(all_cu).any() && (net == netcode || (netcode < 0 && net <= 0));
        let mut rv = Vec::new();
        for (f, footprint) in board.footprints.iter().enumerate() {
            for (p, pad) in footprint.pads.iter().enumerate() {
                if check(pad.padstack.layer_set, pad.net) {
                    rv.push(NetObject::Pad(pad, footprint.reference(), self.pad_map[f][p]));
                }
            }
        }
        for (t, track) in board.tracks.iter().enumerate() {
            match track {
                BoardTrack::Track(track) if check(track.layer_set(), track.net) => rv.push(NetObject::Track(track)),
                BoardTrack::Via(via) if check(via_layer_set(board, via), via.net) => rv.push(NetObject::Via(via, self.via_map[t].expect("every via has a pad stack"))),
                _ => {}
            }
        }
        for zone in &board.zones {
            if check(zone.layers, zone.net) {
                rv.push(NetObject::Zone(zone));
            }
        }
        rv
    }

    fn write_nets(&mut self) {
        self.poly_id = 1;
        let board = self.board;
        let mut nets: Vec<(i32, &str)> = (0..).zip(board.nets.iter()).map(|(code, name)| (code, name.as_str())).collect();
        nets.sort_by(|a, b| a.1.encode_utf16().cmp(b.1.encode_utf16()));
        for (netcode, name) in nets {
            if netcode <= 0 || name.is_empty() {
                continue;
            }
            let objects = self.collect_net_objects(netcode);
            if !objects.is_empty() {
                self.print(0, &format!("{{NET=\"{name}\"\n"));
                self.write_net_objects(&objects);
                self.print(0, "}\n\n");
            }
        }
        for (idx, object) in self.collect_net_objects(-1).into_iter().enumerate() {
            self.print(0, &format!("{{NET=\"EmptyNet{idx}\"\n"));
            self.write_net_objects(&[object]);
            self.print(0, "}\n\n");
        }
    }
}

pub fn write_hyperlynx(board: &Board, file_name: &str) -> (String, Vec<String>) {
    let mut exporter = HyperlynxExporter { board, out: String::new(), pad_stacks: Vec::new(), pad_map: Vec::new(), via_map: Vec::new(), poly_id: 1 };
    let mut errors = Vec::new();
    exporter.generate_headers();
    exporter.write_board_info(file_name, &mut errors);
    exporter.write_stackup_info();
    exporter.write_devices();
    exporter.write_pad_stacks();
    exporter.write_nets();
    (exporter.out, errors)
}
