// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the sections *ROUTE*, *TEXT* and *BOARD*.

use super::common::{parse_double, parse_int};
use super::parser::Parser;
use super::parser_lines::bbox_arc_points;
use super::parser_types::*;
use super::stream::Iss;

const M_PI: f64 = std::f64::consts::PI;

impl Parser {
    fn push_implicit_via(&mut self, route: usize, default_via_name: &str, pt: &ArcPoint) {
        let name = if default_via_name.is_empty() { &self.parameters.default_signal_via } else { default_via_name }.to_string();
        self.routes[route].vias.push(Via { name, location: Point { x: pt.x, y: pt.y } });
    }

    pub(super) fn parse_section_routes(&mut self) {
        let mut current_route: Option<usize> = None;
        let mut current_track = Track::default();
        let mut in_track = false;
        let mut prev_is_plane_connection = false;
        let mut last_plane_connection_pt = ArcPoint::default();
        let mut last_plane_connection_layer = 0;
        let mut last_plane_connection_width = 0.0;
        let mut last_plane_on_copper = false;
        let mut default_via_name = String::new();
        let mut has_pending_arc_center = false;
        let mut pending_arc_center = ArcPoint::default();
        let mut pending_arc_dir = String::new();

        while let Some(line) = self.read_line() {
            let first = line.as_bytes()[0];
            if first == b'*' {
                if line.starts_with("*SIGNAL*") {
                    if in_track && let Some(route) = current_route {
                        self.routes[route].tracks.push(current_track.clone());
                        current_track.points.clear();
                        in_track = false;
                    }
                    prev_is_plane_connection = false;
                    has_pending_arc_center = false;

                    let mut iss = Iss::new(&line);
                    let mut token = String::new();
                    iss.word(&mut token);
                    let mut net_name = String::new();
                    iss.word(&mut net_name);

                    default_via_name.clear();
                    loop {
                        iss.word(&mut token);
                        if iss.fail() {
                            break;
                        }
                        if token.ends_with(';') {
                            token.pop();
                        }
                        if self.via_defs.contains_key(&token) {
                            default_via_name = token.clone();
                        }
                    }

                    self.routes.push(Route { net_name, ..Route::default() });
                    current_route = Some(self.routes.len() - 1);
                    continue;
                }
                self.push_back_line(line);
                break;
            }

            if !first.is_ascii_digit() && first != b'-' && first != b'+' {
                if in_track && let Some(route) = current_route {
                    self.routes[route].tracks.push(current_track.clone());
                    current_track.points.clear();
                    in_track = false;
                }
                prev_is_plane_connection = false;

                if let Some(route) = current_route {
                    let mut pin_iss = Iss::new(&line);
                    loop {
                        let mut pin_token = String::new();
                        pin_iss.word(&mut pin_token);
                        if pin_iss.fail() {
                            break;
                        }
                        if let Some(dot_pos) = pin_token.find('.') {
                            let pin = NetPin { ref_des: pin_token[..dot_pos].to_string(), pin_name: pin_token[dot_pos + 1..].to_string(), ..NetPin::default() };
                            let found = self.routes[route].pins.iter().any(|existing| existing.ref_des == pin.ref_des && existing.pin_name == pin.pin_name);
                            if !found {
                                self.routes[route].pins.push(pin);
                            }
                        }
                    }
                }
                continue;
            }

            let mut iss = Iss::new(&line);
            let mut pt = ArcPoint::default();
            let mut layer = 0;
            let mut width = 0.0;
            let mut flags = 0;
            iss.f64(&mut pt.x);
            iss.f64(&mut pt.y);
            iss.i32(&mut layer);
            iss.f64(&mut width);
            iss.i32(&mut flags);
            if iss.fail() {
                continue;
            }

            let mut via_name = String::new();
            let mut arc_dir = String::new();
            let is_unrouted = layer == 0;
            let is_plane_connection = is_unrouted;
            let mut teardrop = Teardrop::default();
            let mut jumper = JumperMarker::default();
            let mut has_teardrop = false;
            let mut has_jumper = false;
            let mut has_power = false;

            loop {
                let mut token = String::new();
                iss.word(&mut token);
                if iss.fail() {
                    break;
                }
                if token == "CW" || token == "CCW" {
                    arc_dir = token;
                    continue;
                }
                if token == "POWER" {
                    has_power = true;
                    if self.via_defs.contains_key(&token) {
                        via_name = token;
                    }
                    continue;
                }
                if token == "THERMAL" {
                    continue;
                }
                if self.via_defs.contains_key(&token) {
                    via_name = token;
                    continue;
                }

                if token == "TEARDROP" {
                    has_teardrop = true;
                    loop {
                        let mut td_token = String::new();
                        iss.word(&mut td_token);
                        if iss.fail() {
                            break;
                        }
                        if td_token == "P" {
                            teardrop.has_pad_teardrop = true;
                            iss.f64(&mut teardrop.pad_width);
                            iss.f64(&mut teardrop.pad_length);
                            let pos = iss.tellg();
                            let mut td_flags = 0;
                            iss.i32(&mut td_flags);
                            if !iss.fail() {
                                teardrop.pad_flags = td_flags;
                            } else {
                                iss.clear_and_seek(pos);
                            }
                        } else if td_token == "N" {
                            teardrop.has_net_teardrop = true;
                            iss.f64(&mut teardrop.net_width);
                            iss.f64(&mut teardrop.net_length);
                            let pos = iss.tellg();
                            let mut td_flags = 0;
                            iss.i32(&mut td_flags);
                            if !iss.fail() {
                                teardrop.net_flags = td_flags;
                            } else {
                                iss.clear_and_seek(pos);
                            }
                        } else {
                            if td_token == "CW" || td_token == "CCW" {
                                arc_dir = td_token;
                            } else if td_token == "POWER" {
                                has_power = true;
                                if self.via_defs.contains_key(&td_token) {
                                    via_name = td_token;
                                }
                            } else if td_token == "THERMAL" {
                            } else if self.via_defs.contains_key(&td_token) {
                                via_name = td_token;
                            }
                            break;
                        }
                    }
                    continue;
                }

                let pos = iss.tellg();
                let mut jumper_flag = String::new();
                iss.word(&mut jumper_flag);
                if !iss.fail() {
                    if jumper_flag == "S" || jumper_flag == "E" {
                        has_jumper = true;
                        jumper.name = token;
                        jumper.is_start = jumper_flag == "S";
                        jumper.x = pt.x;
                        jumper.y = pt.y;
                        continue;
                    }
                    iss.clear_and_seek(pos);
                } else {
                    iss.clear_and_seek(pos);
                }

                if token == "REUSE" || token == ".REUSE." {
                    let mut instance = String::new();
                    iss.word(&mut instance);
                    continue;
                }
            }

            if !arc_dir.is_empty() {
                pending_arc_center = pt;
                pending_arc_dir = arc_dir;
                has_pending_arc_center = true;
                continue;
            }

            if has_pending_arc_center {
                has_pending_arc_center = false;
                if in_track && !current_track.points.is_empty() {
                    let arc_start = *current_track.points.last().expect("not empty");
                    let dx0 = arc_start.x - pending_arc_center.x;
                    let dy0 = arc_start.y - pending_arc_center.y;
                    let start_angle = dy0.atan2(dx0);
                    let end_angle = (pt.y - pending_arc_center.y).atan2(pt.x - pending_arc_center.x);
                    let mut sweep = end_angle - start_angle;
                    if pending_arc_dir == "CCW" {
                        while sweep <= 0.0 {
                            sweep += 2.0 * M_PI;
                        }
                    } else {
                        while sweep >= 0.0 {
                            sweep -= 2.0 * M_PI;
                        }
                    }
                    pt.is_arc = true;
                    pt.arc.cx = pending_arc_center.x;
                    pt.arc.cy = pending_arc_center.y;
                    pt.arc.radius = (dx0 * dx0 + dy0 * dy0).sqrt();
                    pt.arc.start_angle = start_angle * 180.0 / M_PI;
                    pt.arc.delta_angle = sweep * 180.0 / M_PI;
                }
            }

            let mut effective_layer = layer;
            let is_pad_connection = layer == 65;
            if is_unrouted && in_track {
                effective_layer = current_track.layer;
            }

            if !via_name.is_empty() && let Some(route) = current_route {
                self.routes[route].vias.push(Via { name: via_name.clone(), location: Point { x: pt.x, y: pt.y } });
            }

            if has_power && via_name.is_empty() && !is_unrouted && !is_pad_connection && let Some(route) = current_route {
                self.push_implicit_via(route, &default_via_name, &pt);
            }

            if has_teardrop && let Some(route) = current_route {
                self.routes[route].teardrops.push(teardrop);
            }
            if has_jumper && let Some(route) = current_route {
                self.routes[route].jumpers.push(jumper);
            }

            if is_plane_connection && prev_is_plane_connection {
                if !is_unrouted {
                    last_plane_connection_pt = pt;
                    last_plane_connection_layer = effective_layer;
                    last_plane_connection_width = width;
                    last_plane_on_copper = true;
                }
                prev_is_plane_connection = true;
                continue;
            }

            if is_plane_connection && !prev_is_plane_connection {
                if in_track {
                    current_track.points.push(pt);
                    if let Some(route) = current_route && current_track.points.len() > 1 {
                        self.routes[route].tracks.push(current_track.clone());
                    }
                    current_track.points.clear();
                    in_track = false;
                }
                last_plane_on_copper = !is_unrouted;
                if last_plane_on_copper {
                    last_plane_connection_pt = pt;
                    last_plane_connection_layer = effective_layer;
                    last_plane_connection_width = width;
                }
                prev_is_plane_connection = true;
                continue;
            }

            if !is_plane_connection && prev_is_plane_connection {
                if in_track && current_track.points.len() > 1 && let Some(route) = current_route {
                    self.routes[route].tracks.push(current_track.clone());
                }
                prev_is_plane_connection = false;
                if is_pad_connection {
                    in_track = false;
                    continue;
                }
                current_track.points.clear();
                if last_plane_on_copper && last_plane_connection_layer == effective_layer {
                    current_track.layer = effective_layer;
                    current_track.width = width.max(last_plane_connection_width);
                    current_track.points.push(last_plane_connection_pt);
                    current_track.points.push(pt);
                } else {
                    if !has_power
                        && via_name.is_empty()
                        && last_plane_on_copper
                        && (pt.x - last_plane_connection_pt.x).abs() < 0.001
                        && (pt.y - last_plane_connection_pt.y).abs() < 0.001
                    {
                        if let Some(route) = current_route {
                            self.push_implicit_via(route, &default_via_name, &pt);
                        }
                    }
                    current_track.layer = effective_layer;
                    current_track.width = width;
                    current_track.points.push(pt);
                }
                last_plane_on_copper = false;
                in_track = true;
                continue;
            }

            if is_pad_connection {
                if in_track && !current_track.points.is_empty() {
                    current_track.points.push(pt);
                    if let Some(route) = current_route && current_track.points.len() > 1 {
                        self.routes[route].tracks.push(current_track.clone());
                    }
                    current_track.points.clear();
                    in_track = false;
                }
                continue;
            }

            prev_is_plane_connection = false;
            if !in_track {
                current_track.layer = effective_layer;
                current_track.width = width;
                current_track.points.clear();
                current_track.points.push(pt);
                in_track = true;
            } else {
                let layer_changed = effective_layer != current_track.layer;
                let width_changed = (width - current_track.width).abs() > 0.001;
                if layer_changed || width_changed {
                    let mut connect = true;
                    if layer_changed && via_name.is_empty() {
                        let back = current_track.points.last().expect("a track in progress has a point");
                        let same_location = pt.x == back.x && pt.y == back.y;
                        if same_location {
                            if !has_power && let Some(route) = current_route {
                                let name = if default_via_name.is_empty() { "STANDARDVIA".to_string() } else { default_via_name.clone() };
                                self.routes[route].vias.push(Via { name, location: Point { x: pt.x, y: pt.y } });
                            }
                        } else if !has_power {
                            connect = false;
                        }
                    }
                    if connect {
                        current_track.points.push(pt);
                    }
                    if let Some(route) = current_route {
                        self.routes[route].tracks.push(current_track.clone());
                    }
                    let prev_pt = pt;
                    current_track.layer = effective_layer;
                    current_track.width = width;
                    current_track.points.clear();
                    current_track.points.push(prev_pt);
                } else {
                    current_track.points.push(pt);
                }
            }
        }

        if in_track && let Some(route) = current_route {
            self.routes[route].tracks.push(current_track);
        }
    }

    pub(super) fn parse_section_text(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let mut text = Text::default();
            iss.f64(&mut text.location.x);
            iss.f64(&mut text.location.y);
            iss.f64(&mut text.rotation);
            iss.i32(&mut text.layer);
            iss.f64(&mut text.height);
            iss.f64(&mut text.width);
            if iss.fail() {
                continue;
            }

            let mut mirrored = String::new();
            iss.word(&mut mirrored);
            text.mirrored = mirrored == "M";
            iss.word(&mut text.hjust);
            iss.word(&mut text.vjust);

            let mut token = String::new();
            iss.word(&mut token);
            if !iss.fail() {
                if token == ".REUSE." {
                    iss.word(&mut text.reuse_instance);
                } else {
                    text.ndim = parse_int(&token, 0);
                    iss.word(&mut token);
                    if !iss.fail() && token == ".REUSE." {
                        iss.word(&mut text.reuse_instance);
                    }
                }
            }

            if self.has_font_lines && let Some(line) = self.read_line() {
                let mut fiss = Iss::new(&line);
                let mut font_style_part = String::new();
                fiss.word(&mut font_style_part);
                if let Some(colon_pos) = font_style_part.find(':') {
                    text.font_style = font_style_part[..colon_pos].to_string();
                    let remaining = &font_style_part[colon_pos + 1..];
                    if let Some(second_colon) = remaining.find(':') {
                        text.font_height = parse_double(&remaining[..second_colon], 0.0);
                        text.font_descent = parse_double(&remaining[second_colon + 1..], 0.0);
                    } else {
                        text.font_height = parse_double(remaining, 0.0);
                    }
                } else {
                    text.font_style = font_style_part;
                }

                match (line.find('<'), line.find('>')) {
                    (Some(bracket_start), Some(bracket_end)) => {
                        let face_end = if bracket_end > bracket_start { bracket_end } else { line.len() };
                        text.font_face = line[bracket_start + 1..face_end].to_string();
                    }
                    _ => {
                        let mut rest = fiss.rest();
                        if rest.starts_with(' ') {
                            rest.remove(0);
                        }
                        text.font_face = rest;
                    }
                }
            }

            if let Some(mut line) = self.read_line() {
                line = line.replace("\\n", "\n");
                if self.file_header.mode == "250L" {
                    line = line.replace('_', "\n");
                }
                text.content = line;
                self.texts.push(text);
            }
        }
    }

    pub(super) fn parse_section_board(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let (mut name, mut kind) = (String::new(), String::new());
            let (mut xloc, mut yloc) = (0.0, 0.0);
            let mut pieces = 0;
            iss.word(&mut name);
            iss.word(&mut kind);
            iss.f64(&mut xloc);
            iss.f64(&mut yloc);
            iss.i32(&mut pieces);

            for _ in 0..pieces {
                let Some(line) = self.read_line() else { break };
                if line.starts_with('*') {
                    self.push_back_line(line);
                    return;
                }
                let mut piss = Iss::new(&line);
                let mut shape_type = String::new();
                let mut corners = 0;
                let mut width = 0.0;
                let (mut linestyle, mut level) = (0, 0);
                piss.word(&mut shape_type);
                piss.i32(&mut corners);
                piss.f64(&mut width);
                piss.i32(&mut linestyle);
                piss.i32(&mut level);

                if shape_type == "CLOSED" || shape_type == "OPEN" || shape_type == "BRDCLS" {
                    let mut polyline = Polyline { layer: 0, width, closed: shape_type == "CLOSED" || shape_type == "BRDCLS", points: Vec::new() };
                    for _ in 0..corners {
                        let Some(line) = self.read_line() else { break };
                        if line.starts_with('*') {
                            self.push_back_line(line);
                            return;
                        }
                        let mut ciss = Iss::new(&line);
                        let (mut dx, mut dy) = (0.0, 0.0);
                        ciss.f64(&mut dx);
                        ciss.f64(&mut dy);
                        let (mut start_angle_tenths, mut delta_angle_tenths) = (0, 0);
                        let mut bbox = [0.0; 4];
                        ciss.i32(&mut start_angle_tenths);
                        ciss.i32(&mut delta_angle_tenths);
                        for value in &mut bbox {
                            ciss.f64(value);
                        }
                        if !ciss.fail() {
                            polyline.points.extend(bbox_arc_points(xloc, yloc, start_angle_tenths, delta_angle_tenths, bbox));
                        } else {
                            polyline.points.push(ArcPoint::new(xloc + dx, yloc + dy));
                        }
                    }
                    if !polyline.points.is_empty() {
                        self.board_outlines.push(polyline);
                    }
                } else if shape_type == "CIRCLE" || shape_type == "BRDCIR" {
                    let mut polyline = Polyline { layer: 0, width, closed: true, points: Vec::new() };
                    let (mut x1, mut y1, mut x2, mut y2) = (0.0, 0.0, 0.0, 0.0);
                    if let Some(line) = self.read_line() {
                        let mut c1 = Iss::new(&line);
                        c1.f64(&mut x1);
                        c1.f64(&mut y1);
                    }
                    if corners >= 2 && let Some(line) = self.read_line() {
                        let mut c2 = Iss::new(&line);
                        c2.f64(&mut x2);
                        c2.f64(&mut y2);
                    }
                    let cx = xloc + (x1 + x2) / 2.0;
                    let cy = yloc + (y1 + y2) / 2.0;
                    let radius = ((x2 - x1) * (x2 - x1) + (y2 - y1) * (y2 - y1)).sqrt() / 2.0;
                    let arc = Arc { cx, cy, radius, start_angle: 0.0, delta_angle: 360.0 };
                    polyline.points.push(ArcPoint::with_arc(cx + radius, cy, arc));
                    self.board_outlines.push(polyline);
                } else {
                    for _ in 0..corners {
                        let Some(line) = self.read_line() else { break };
                        if line.starts_with('*') {
                            self.push_back_line(line);
                            return;
                        }
                    }
                }
            }
        }
    }
}
