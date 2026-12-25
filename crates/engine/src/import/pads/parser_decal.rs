// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the sections *POUR* and *PARTDECAL*.

use super::common::parse_double;
use super::parser::Parser;
use super::parser_types::*;
use super::stream::Iss;

pub(super) fn set_corner(layer_data: &mut PadStackLayer, corner: f64) {
    if corner < 0.0 {
        layer_data.corner_radius = -corner;
        layer_data.chamfered = true;
    } else {
        layer_data.corner_radius = corner;
    }
}

pub(super) fn read_finger(iss: &mut Iss, layer_data: &mut PadStackLayer) -> bool {
    let (mut ori, mut length, mut offset) = (0.0, 0.0, 0.0);
    iss.f64(&mut ori);
    iss.f64(&mut length);
    iss.f64(&mut offset);
    if !iss.fail() {
        layer_data.rotation = ori;
        layer_data.size_b = length;
        layer_data.finger_offset = offset;
    }
    !iss.fail()
}

pub(super) fn read_thermal(iss: &mut Iss, layer_data: &mut PadStackLayer) {
    let (mut ori, mut outsize, mut spkwid) = (0.0, 0.0, 0.0);
    let mut spknum = 4;
    iss.f64(&mut ori);
    iss.f64(&mut outsize);
    iss.f64(&mut spkwid);
    iss.i32(&mut spknum);
    if !iss.fail() {
        layer_data.thermal_spoke_orientation = ori;
        layer_data.thermal_outer_diameter = outsize;
        layer_data.thermal_spoke_width = spkwid;
        layer_data.thermal_spoke_count = spknum;
    }
}

impl Parser {
    pub(super) fn parse_section_pour(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let (mut name, mut pour_type) = (String::new(), String::new());
            let (mut x, mut y) = (0.0, 0.0);
            let (mut pieces, mut flags) = (0, 0);
            iss.word(&mut name);
            iss.word(&mut pour_type);
            iss.f64(&mut x);
            iss.f64(&mut y);
            iss.i32(&mut pieces);
            iss.i32(&mut flags);
            if iss.fail() {
                continue;
            }

            let (mut owner, mut signame) = (String::new(), String::new());
            let (mut hatchgrid, mut hatchrad) = (0.0, 0.0);
            let mut priority = 0;
            iss.word(&mut owner);
            iss.word(&mut signame);
            if !iss.fail() {
                iss.f64(&mut hatchgrid);
                iss.f64(&mut hatchrad);
                iss.i32(&mut priority);
            }

            for _ in 0..pieces {
                let Some(line) = self.read_line() else { break };
                let mut iss2 = Iss::new(&line);
                let mut poly_type = String::new();
                let (mut corners, mut arcs) = (0, 0);
                let mut width = 0.0;
                let mut level = 0;
                iss2.word(&mut poly_type);
                iss2.i32(&mut corners);
                iss2.i32(&mut arcs);
                iss2.f64(&mut width);
                iss2.i32(&mut level);
                if iss2.fail() {
                    continue;
                }

                let mut pour = Pour {
                    name: name.clone(),
                    net_name: signame.clone(),
                    layer: level,
                    priority,
                    width,
                    is_cutout: matches!(poly_type.as_str(), "POCUT" | "CUTOUT" | "CIRCUT"),
                    owner_pour: owner.clone(),
                    hatch_grid: hatchgrid,
                    hatch_width: hatchrad,
                    ..Pour::default()
                };
                match pour_type.as_str() {
                    "HATOUT" => pour.style = PourStyle::Hatched,
                    "VOIDOUT" => {
                        pour.style = PourStyle::VoidOut;
                        pour.is_cutout = true;
                    }
                    "PADTHERM" => pour.thermal_type = ThermalType::Pad,
                    "VIATHERM" => pour.thermal_type = ThermalType::Via,
                    _ => {}
                }

                if poly_type == "CIRCLE" || poly_type == "CIRCUT" {
                    let Some(line) = self.read_line() else { break };
                    let mut iss3 = Iss::new(&line);
                    let (mut cx, mut cy, mut radius) = (0.0, 0.0, 0.0);
                    iss3.f64(&mut cx);
                    iss3.f64(&mut cy);
                    iss3.f64(&mut radius);
                    if !iss3.fail() {
                        let arc = Arc { cx: x + cx, cy: y + cy, radius, start_angle: 0.0, delta_angle: 360.0 };
                        pour.points.push(ArcPoint::with_arc(x + cx + radius, y + cy, arc));
                    }
                } else if poly_type == "SEG" {
                    for _ in 0..corners {
                        let Some(line) = self.read_line() else { break };
                        let mut iss3 = Iss::new(&line);
                        let (mut px, mut py) = (0.0, 0.0);
                        iss3.f64(&mut px);
                        iss3.f64(&mut py);
                        if !iss3.fail() {
                            pour.points.push(ArcPoint::new(x + px, y + py));
                        }
                    }
                } else {
                    let total_lines = corners + arcs;
                    let mut next_is_arc_endpoint = false;
                    let mut pending_arc = Arc::default();
                    for _ in 0..total_lines {
                        let Some(line) = self.read_line() else { break };
                        let mut iss3 = Iss::new(&line);
                        let (mut px, mut py) = (0.0, 0.0);
                        iss3.f64(&mut px);
                        iss3.f64(&mut py);
                        if iss3.fail() {
                            continue;
                        }
                        let (mut angle1, mut angle2) = (0, 0);
                        iss3.i32(&mut angle1);
                        iss3.i32(&mut angle2);
                        if !iss3.fail() {
                            pending_arc = Arc { cx: x + px, cy: y + py, start_angle: f64::from(angle1) / 10.0, delta_angle: f64::from(angle2) / 10.0, radius: 0.0 };
                            if let Some(last) = pour.points.last() {
                                let dx = last.x - pending_arc.cx;
                                let dy = last.y - pending_arc.cy;
                                pending_arc.radius = (dx * dx + dy * dy).sqrt();
                            }
                            next_is_arc_endpoint = true;
                        } else if next_is_arc_endpoint {
                            if pending_arc.radius == 0.0 {
                                let dx = (x + px) - pending_arc.cx;
                                let dy = (y + py) - pending_arc.cy;
                                pending_arc.radius = (dx * dx + dy * dy).sqrt();
                            }
                            pour.points.push(ArcPoint::with_arc(x + px, y + py, pending_arc));
                            next_is_arc_endpoint = false;
                        } else {
                            pour.points.push(ArcPoint::new(x + px, y + py));
                        }
                    }
                }
                self.pours.push(pour);
            }
        }
    }

    pub(super) fn parse_section_partdecal(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let (mut name, mut units) = (String::new(), String::new());
            let (mut orix, mut oriy) = (0.0, 0.0);
            let (mut pieces, mut terminals, mut stacks, mut text_cnt, mut labels) = (0, 0, 0, 0, 0);
            iss.word(&mut name);
            iss.word(&mut units);
            iss.f64(&mut orix);
            iss.f64(&mut oriy);
            iss.i32(&mut pieces);
            iss.i32(&mut terminals);
            iss.i32(&mut stacks);
            iss.i32(&mut text_cnt);
            iss.i32(&mut labels);
            if iss.fail() {
                continue;
            }

            let mut decal = PartDecal { name: name.clone(), units, ..PartDecal::default() };

            for _ in 0..pieces {
                let Some(line) = self.read_line() else { break };
                let mut iss2 = Iss::new(&line);
                let mut item_type = String::new();
                let mut corners = 0;
                let mut width = 0.0;
                let mut level = 0;
                iss2.word(&mut item_type);
                iss2.i32(&mut corners);
                iss2.f64(&mut width);
                if iss2.fail() {
                    continue;
                }
                let mut val1 = 0;
                iss2.i32(&mut val1);
                if !iss2.fail() {
                    let mut val2 = 0;
                    iss2.i32(&mut val2);
                    level = if !iss2.fail() { val2 } else { val1 };
                }

                let mut item = DecalItem { item_type: item_type.clone(), width, layer: level, ..DecalItem::default() };
                if item_type == "TAG" {
                    item.is_tag_open = level == 1;
                    item.is_tag_close = level == 0;
                    decal.items.push(item);
                    continue;
                }

                if item_type.starts_with("COP") {
                    let remaining = iss2.rest();
                    let mut rem_ss = Iss::new(remaining);
                    let mut pinnum_val = -1;
                    rem_ss.i32(&mut pinnum_val);
                    if !rem_ss.fail() {
                        item.pinnum = pinnum_val;
                    }
                }

                if item_type.starts_with("KPT") {
                    let mut restrictions = String::new();
                    iss2.word(&mut restrictions);
                    if !iss2.fail() {
                        item.restrictions = restrictions;
                    }
                }

                for _ in 0..corners {
                    let Some(line) = self.read_line() else { break };
                    let mut iss3 = Iss::new(&line);
                    let (mut px, mut py) = (0.0, 0.0);
                    iss3.f64(&mut px);
                    iss3.f64(&mut py);
                    if iss3.fail() {
                        continue;
                    }
                    let (mut start_angle_tenths, mut delta_angle_tenths) = (0, 0);
                    let (mut bbox_min_x, mut bbox_min_y, mut bbox_max_x, mut bbox_max_y) = (0.0, 0.0, 0.0, 0.0);
                    iss3.i32(&mut start_angle_tenths);
                    iss3.i32(&mut delta_angle_tenths);
                    iss3.f64(&mut bbox_min_x);
                    iss3.f64(&mut bbox_min_y);
                    iss3.f64(&mut bbox_max_x);
                    iss3.f64(&mut bbox_max_y);
                    if !iss3.fail() {
                        let cx = (bbox_min_x + bbox_max_x) / 2.0;
                        let cy = (bbox_min_y + bbox_max_y) / 2.0;
                        let radius = (bbox_max_x - bbox_min_x) / 2.0;
                        let start_angle = f64::from(start_angle_tenths) / 10.0;
                        let delta_angle = f64::from(delta_angle_tenths) / 10.0;
                        let start_angle_rad = start_angle * std::f64::consts::PI / 180.0;
                        let start_x = cx + radius * start_angle_rad.cos();
                        let start_y = cy + radius * start_angle_rad.sin();
                        let end_angle_rad = (start_angle + delta_angle) * std::f64::consts::PI / 180.0;
                        let end_x = cx + radius * end_angle_rad.cos();
                        let end_y = cy + radius * end_angle_rad.sin();
                        item.points.push(ArcPoint::new(start_x, start_y));
                        let arc = Arc { cx, cy, radius, start_angle, delta_angle };
                        item.points.push(ArcPoint::with_arc(end_x, end_y, arc));
                    } else {
                        item.points.push(ArcPoint::new(px, py));
                    }
                }
                decal.items.push(item);
            }

            for _ in 0..text_cnt + labels {
                let Some(attr_line) = self.read_line() else { break };
                let mut font_line = String::new();
                if self.has_font_lines {
                    let Some(line) = self.read_line() else { break };
                    font_line = line;
                }
                let Some(name_line) = self.read_line() else { break };

                let mut attr = Attribute::parse(&attr_line, &["M"]);
                attr.font_info = font_line;
                attr.name = name_line;
                decal.attributes.push(attr);
            }

            for i in 0..terminals {
                let Some(mut line) = self.read_line() else { break };
                if let Some(t_pos) = line.find('T') {
                    line.replace_range(t_pos..t_pos + 1, " ");
                }
                let mut iss_t = Iss::new(&line);
                let mut term = Terminal::default();
                let (mut nmx, mut nmy) = (0.0, 0.0);
                iss_t.f64(&mut term.x);
                iss_t.f64(&mut term.y);
                iss_t.f64(&mut nmx);
                iss_t.f64(&mut nmy);
                if !iss_t.fail() {
                    iss_t.word(&mut term.name);
                    if term.name.is_empty() {
                        term.name = (i + 1).to_string();
                    }
                    decal.terminals.push(term);
                }
            }

            for _ in 0..stacks {
                let Some(line) = self.read_line() else { break };
                let mut iss_pad = Iss::new(&line);
                let mut token = String::new();
                let (mut pin_idx, mut stack_lines) = (0, 0);
                iss_pad.word(&mut token);
                iss_pad.i32(&mut pin_idx);
                iss_pad.i32(&mut stack_lines);
                if token != "PAD" {
                    continue;
                }

                let mut plated_token = String::new();
                let mut default_plated = true;
                let mut header_drill = 0.0;
                iss_pad.word(&mut plated_token);
                if !iss_pad.fail() {
                    match plated_token.as_str() {
                        "P" => default_plated = true,
                        "N" => default_plated = false,
                        _ => header_drill = parse_double(&plated_token, 0.0),
                    }
                }

                let (mut header_slot_ori, mut header_slot_len, mut header_slot_off) = (0.0, 0.0, 0.0);
                iss_pad.f64(&mut header_slot_ori);
                iss_pad.f64(&mut header_slot_len);
                iss_pad.f64(&mut header_slot_off);

                let mut stack = Vec::new();
                for _ in 0..stack_lines {
                    let Some(line) = self.read_line() else { break };
                    let mut line_ss = Iss::new(&line);
                    let mut layer = 0;
                    let mut size = 0.0;
                    let mut shape = String::new();
                    line_ss.i32(&mut layer);
                    line_ss.f64(&mut size);
                    line_ss.word(&mut shape);
                    if line_ss.fail() {
                        continue;
                    }
                    let mut layer_data = PadStackLayer {
                        layer,
                        size_a: size,
                        size_b: size,
                        shape: shape.clone(),
                        plated: default_plated,
                        drill: header_drill,
                        slot_orientation: header_slot_ori,
                        slot_length: header_slot_len,
                        slot_offset: header_slot_off,
                        ..PadStackLayer::default()
                    };
                    match shape.as_str() {
                        "S" => {
                            let mut corner = 0.0;
                            line_ss.f64(&mut corner);
                            if !line_ss.fail() {
                                set_corner(&mut layer_data, corner);
                            }
                        }
                        "A" => {
                            let mut intd = 0.0;
                            line_ss.f64(&mut intd);
                            if !line_ss.fail() {
                                layer_data.inner_diameter = intd;
                            }
                        }
                        "OF" => {
                            read_finger(&mut line_ss, &mut layer_data);
                        }
                        "RF" | "RC" => {
                            if read_finger(&mut line_ss, &mut layer_data) {
                                let mut corner = 0.0;
                                line_ss.f64(&mut corner);
                                if !line_ss.fail() {
                                    set_corner(&mut layer_data, corner);
                                }
                            }
                        }
                        "RT" | "ST" => {
                            read_thermal(&mut line_ss, &mut layer_data);
                        }
                        _ => {}
                    }

                    let mut remaining = Vec::new();
                    loop {
                        let mut token_rem = String::new();
                        line_ss.word(&mut token_rem);
                        if line_ss.fail() {
                            break;
                        }
                        remaining.push(token_rem);
                    }
                    if !remaining.is_empty() {
                        let mut idx = 0;
                        let drill_val = parse_double(&remaining[idx], -1.0);
                        if drill_val >= 0.0 {
                            layer_data.drill = drill_val;
                            idx += 1;
                        }
                        if idx < remaining.len() {
                            if remaining[idx] == "P" || remaining[idx] == "Y" {
                                layer_data.plated = true;
                                idx += 1;
                            } else if remaining[idx] == "N" {
                                layer_data.plated = false;
                                idx += 1;
                            }
                        }
                        if idx + 2 < remaining.len() {
                            layer_data.slot_orientation = parse_double(&remaining[idx], 0.0);
                            layer_data.slot_length = parse_double(&remaining[idx + 1], 0.0);
                            layer_data.slot_offset = parse_double(&remaining[idx + 2], 0.0);
                        }
                    }
                    stack.push(layer_data);
                }
                decal.pad_stacks.insert(pin_idx, stack);
            }
            self.decals.insert(name, decal);
        }
    }
}
