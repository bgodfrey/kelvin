// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_parser.cpp: the sections *PARTTYPE*, *PART*, *OFFPAGE REFS*,
// *TIEDOTS*, *CONNECTION*, *NETNAMES*, and the lookups of the parser.

use std::collections::BTreeSet;

use super::common::parse_int;
use super::sch_parser::{extract_section_name, first_byte, font_line, is_section_marker, quoted_name, section_end, trim_start_blank, PadsSchParser};
use super::sch_types::*;
use super::stream::Iss;

fn getline_fields(text: &str, delimiter: char) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut fields: Vec<String> = text.split(delimiter).map(str::to_string).collect();
    if text.ends_with(delimiter) {
        fields.pop();
    }
    fields
}

fn getline_keep(iss: &mut Iss, rest: &mut String) {
    let line = iss.rest();
    if !iss.fail() {
        *rest = line;
    }
}

fn is_alpha(text: &str) -> bool {
    first_byte(text).is_some_and(|b| b.is_ascii_alphabetic())
}

impl PadsSchParser {
    pub(super) fn parse_section_parttype(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                return i - 1;
            }

            let mut pt = ParttypeDef::default();
            let mut iss = Iss::new(line);
            iss.word(&mut pt.name);
            iss.word(&mut pt.category);
            iss.i32(&mut pt.num_physical);
            iss.i32(&mut pt.num_sigpins);
            iss.i32(&mut pt.unused);
            iss.i32(&mut pt.num_swap_groups);

            if pt.name.is_empty() {
                i += 1;
                continue;
            }
            i += 1;

            if i < lines.len() && lines[i].starts_with("TIMESTAMP") {
                let mut tiss = Iss::new(&lines[i]);
                tiss.next_word();
                tiss.word(&mut pt.timestamp);
                i += 1;
            }

            let is_special = matches!(pt.name.as_str(), "$GND_SYMS" | "$PWR_SYMS" | "$OSR_SYMS");
            let is_v52_gates = i < lines.len() && lines[i].len() >= 3 && lines[i].starts_with("G:");

            if is_special && !is_v52_gates {
                if i < lines.len() {
                    let mut siss = Iss::new(&lines[i]);
                    let mut num_variants = 0;
                    siss.word(&mut pt.special_keyword);
                    siss.i32(&mut num_variants);
                    i += 1;

                    let mut v = 0;
                    while v < num_variants && i < lines.len() {
                        let mut sv = SpecialVariant::default();
                        let mut viss = Iss::new(&lines[i]);
                        viss.word(&mut sv.decal_name);
                        viss.word(&mut sv.pin_type);
                        let mut rest = String::new();
                        viss.word(&mut rest);
                        if !viss.fail() {
                            sv.net_suffix = rest;
                        }
                        pt.special_variants.push(sv);
                        i += 1;
                        v += 1;
                    }
                }
            } else if i < lines.len() {
                if is_special {
                    pt.special_keyword = match pt.name.as_str() {
                        "$GND_SYMS" => "GND",
                        "$PWR_SYMS" => "PWR",
                        _ => "OSR",
                    }
                    .to_string();
                }
                i = parse_gate_blocks(lines, i, &mut pt, is_special);
            }

            self.part_types.insert(pt.name.clone(), pt);
        }
        lines.len() - 1
    }

    pub(super) fn parse_section_part(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() && lines[i].is_empty() {
            i += 1;
        }
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                return i - 1;
            }
            if is_alpha(line) {
                let mut part = PartPlacement::default();
                i = parse_part_placement(lines, i, &mut part);
                if !part.reference.is_empty() {
                    part.sheet_number = self.current_sheet;
                    self.part_placements.push(part);
                }
                i += 1;
                continue;
            }
            i += 1;
        }
        lines.len() - 1
    }

    pub(super) fn parse_section_offpagerefs(&mut self, lines: &[String], start_line: usize) -> usize {
        let end = section_end(lines, start_line);
        for line in lines[start_line + 1..=end].iter().filter(|line| !line.is_empty()) {
            if line.starts_with("@@@O") {
                let mut opc = OffPageConnector::default();
                let mut iss = Iss::new(line);
                let id_token = iss.next_word();
                if id_token.len() > 4 {
                    opc.id = parse_int(&id_token[4..], 0);
                }
                let (mut x, mut y) = (0, 0);
                iss.word(&mut opc.signal_name);
                iss.word(&mut opc.symbol_lib);
                iss.i32(&mut x);
                iss.i32(&mut y);
                iss.i32(&mut opc.rotation);
                iss.i32(&mut opc.flags1);
                iss.i32(&mut opc.flags2);
                opc.position = Point { x: x as f64, y: y as f64 };
                opc.source_sheet = self.current_sheet;
                self.off_page_connectors.push(opc);
            }
        }
        end
    }

    pub(super) fn parse_section_tiedots(&mut self, lines: &[String], start_line: usize) -> usize {
        let end = section_end(lines, start_line);
        for line in lines[start_line + 1..=end].iter().filter(|line| !line.is_empty()) {
            if line.starts_with("@@@D") {
                let mut dot = TiedDot::default();
                let mut iss = Iss::new(line);
                let id_token = iss.next_word();
                if id_token.len() > 4 {
                    dot.id = parse_int(&id_token[4..], 0);
                }
                let (mut x, mut y) = (0, 0);
                iss.i32(&mut x);
                iss.i32(&mut y);
                dot.position = Point { x: x as f64, y: y as f64 };
                dot.sheet_number = self.current_sheet;
                self.tied_dots.push(dot);
            }
        }
        end
    }

    pub(super) fn parse_section_connection(&mut self, lines: &[String], start_line: usize) -> usize {
        let mut i = start_line + 1;
        while i < lines.len() {
            let line = lines[i].as_str();
            if line.is_empty() {
                i += 1;
                continue;
            }
            if is_section_marker(line) {
                if extract_section_name(line) == "SIGNAL" {
                    let mut signal = SchSignal::default();
                    i = parse_signal_def(lines, i, &mut signal);

                    if !signal.name.is_empty() {
                        for wire in &mut signal.wires {
                            wire.sheet_number = self.current_sheet;
                        }
                        let endpoints: Vec<String> = signal.wires.iter().flat_map(|w| [w.endpoint_a.clone(), w.endpoint_b.clone()]).collect();
                        for ep in endpoints {
                            if let Some(dot_pos) = ep.find('.') && !ep.contains("@@@") {
                                let conn = PinConnection {
                                    reference: ep[..dot_pos].to_string(),
                                    pin_number: ep[dot_pos + 1..].to_string(),
                                    sheet_number: self.current_sheet,
                                };
                                let found = signal.connections.iter().any(|existing| existing.reference == conn.reference && existing.pin_number == conn.pin_number);
                                if !found {
                                    signal.connections.push(conn);
                                }
                            }
                        }
                        self.signals.push(signal);
                    }
                    i += 1;
                    continue;
                }
                return i - 1;
            }
            i += 1;
        }
        lines.len() - 1
    }

    pub(super) fn parse_section_netnames(&mut self, lines: &[String], start_line: usize) -> usize {
        let end = section_end(lines, start_line);
        for line in lines[start_line + 1..=end].iter().filter(|line| !line.is_empty()) {
            let mut label = NetnameLabel::default();
            let mut iss = Iss::new(line);
            iss.word(&mut label.net_name);
            iss.word(&mut label.anchor_ref);
            iss.i32(&mut label.x_offset);
            iss.i32(&mut label.y_offset);
            iss.i32(&mut label.rotation);
            iss.i32(&mut label.justification);
            iss.i32(&mut label.f3);
            iss.i32(&mut label.f4);
            iss.i32(&mut label.f5);
            iss.i32(&mut label.f6);
            iss.i32(&mut label.f7);
            iss.i32(&mut label.height);
            iss.i32(&mut label.width_pct);
            if let Some(name) = quoted_name(&iss.rest()) {
                label.font_name = name;
            }
            self.net_name_labels.push(label);
        }
        end
    }

    pub fn get_symbol_def(&self, name: &str) -> Option<&SymbolDef> {
        self.symbol_defs.iter().find(|sym| sym.name == name)
    }

    pub fn get_sheet_numbers(&self) -> BTreeSet<i32> {
        let mut sheets = BTreeSet::new();
        for header in &self.sheet_headers {
            sheets.insert(header.sheet_num);
        }
        for part in &self.part_placements {
            sheets.insert(part.sheet_number);
        }
        for signal in &self.signals {
            for wire in &signal.wires {
                sheets.insert(wire.sheet_number);
            }
            for conn in &signal.connections {
                sheets.insert(conn.sheet_number);
            }
        }
        if sheets.is_empty() {
            sheets.insert(1);
        }
        sheets
    }

    pub fn get_signals_on_sheet(&self, sheet_number: i32) -> Vec<SchSignal> {
        let mut result = Vec::new();
        for signal in &self.signals {
            let filtered = SchSignal {
                name: signal.name.clone(),
                wires: signal.wires.iter().filter(|w| w.sheet_number == sheet_number).cloned().collect(),
                connections: signal.connections.iter().filter(|c| c.sheet_number == sheet_number).cloned().collect(),
                ..SchSignal::default()
            };
            if !filtered.wires.is_empty() || !filtered.connections.is_empty() {
                result.push(filtered);
            }
        }
        result
    }

    pub fn get_parts_on_sheet(&self, sheet_number: i32) -> Vec<PartPlacement> {
        self.part_placements.iter().filter(|part| part.sheet_number == sheet_number).cloned().collect()
    }
}

fn parse_pin_line(line: &str, with_name: bool) -> ParttypePin {
    let mut pin = ParttypePin::default();
    let mut piss = Iss::new(line);
    let mut pin_type = String::new();
    piss.word(&mut pin.pin_id);
    piss.i32(&mut pin.swap_group);
    piss.word(&mut pin_type);
    if let Some(byte) = first_byte(&pin_type) {
        pin.pin_type = byte;
    }
    if with_name {
        let mut pin_name = String::new();
        piss.word(&mut pin_name);
        if !piss.fail() {
            pin.pin_name = pin_name;
        }
    }
    pin
}

fn parse_gate_blocks(lines: &[String], mut i: usize, pt: &mut ParttypeDef, is_special: bool) -> usize {
    while i < lines.len() {
        let gline = lines[i].as_str();
        if gline.is_empty() || is_section_marker(gline) {
            break;
        }
        let mut giss = Iss::new(gline);
        let keyword = giss.next_word();

        if keyword == "GATE" {
            let mut gate = GateDef::default();
            giss.i32(&mut gate.num_decal_variants);
            giss.i32(&mut gate.num_pins);
            giss.i32(&mut gate.swap_flag);
            i += 1;

            let mut d = 0;
            while d < gate.num_decal_variants && i < lines.len() {
                if lines[i].is_empty() || is_section_marker(&lines[i]) {
                    break;
                }
                gate.decal_names.push(lines[i].clone());
                i += 1;
                d += 1;
            }

            let mut p = 0;
            while p < gate.num_pins && i < lines.len() {
                if lines[i].is_empty() || is_section_marker(&lines[i]) {
                    break;
                }
                gate.pins.push(parse_pin_line(&lines[i], true));
                i += 1;
                p += 1;
            }
            pt.gates.push(gate);
        } else if keyword.len() >= 3 && keyword.starts_with("G:") {
            if pt.category == "CON" {
                pt.is_connector = true;
            }
            let mut gate = GateDef::default();
            gate.decal_names = getline_fields(&keyword[2..], ':').into_iter().filter(|name| !name.is_empty()).collect();
            gate.num_decal_variants = gate.decal_names.len() as i32;
            giss.i32(&mut gate.swap_flag);
            giss.i32(&mut gate.num_pins);
            i += 1;

            let mut pins_read = 0;
            while pins_read < gate.num_pins && i < lines.len() {
                let pline = lines[i].as_str();
                if pline.is_empty() || is_section_marker(pline) {
                    break;
                }
                if pline.starts_with("G:") || pline.starts_with("SIGPIN") {
                    break;
                }
                let mut piss = Iss::new(pline);
                loop {
                    let mut pin_token = String::new();
                    piss.word(&mut pin_token);
                    if piss.fail() || pins_read >= gate.num_pins {
                        break;
                    }
                    let mut pin = ParttypePin::default();
                    let fields = getline_fields(&pin_token, '.');
                    if !fields.is_empty() {
                        pin.pin_id = fields[0].clone();
                    }
                    if fields.len() >= 2 {
                        pin.swap_group = parse_int(&fields[1], 0);
                    }
                    if fields.len() >= 3 && let Some(byte) = first_byte(&fields[2]) {
                        pin.pin_type = byte;
                    }
                    if fields.len() >= 4 {
                        pin.pin_name = fields[3].clone();
                    }
                    gate.pins.push(pin);
                    pins_read += 1;
                }
                i += 1;
            }

            if is_special {
                let mut sv = SpecialVariant { decal_name: gate.decal_names.first().cloned().unwrap_or_default(), ..SpecialVariant::default() };
                if let Some(pin) = gate.pins.first() {
                    sv.pin_type = char::from(pin.pin_type).to_string();
                }
                pt.special_variants.push(sv);
            }
            pt.gates.push(gate);
        } else if keyword == "CONN" {
            pt.is_connector = true;
            let mut gate = GateDef::default();
            let mut num_pins = 0;
            giss.i32(&mut gate.num_decal_variants);
            giss.i32(&mut num_pins);
            gate.num_pins = num_pins;
            i += 1;

            let mut d = 0;
            while d < gate.num_decal_variants && i < lines.len() {
                if lines[i].is_empty() || is_section_marker(&lines[i]) {
                    break;
                }
                let mut diss = Iss::new(&lines[i]);
                let mut decal_name = String::new();
                let mut pin_type = String::new();
                diss.word(&mut decal_name);
                diss.word(&mut pin_type);
                gate.decal_names.push(decal_name);
                i += 1;
                d += 1;
            }

            let mut p = 0;
            while p < num_pins && i < lines.len() {
                if lines[i].is_empty() || is_section_marker(&lines[i]) {
                    break;
                }
                gate.pins.push(parse_pin_line(&lines[i], false));
                i += 1;
                p += 1;
            }
            pt.gates.push(gate);
        } else if keyword == "SIGPIN" {
            let mut sp = ParttypeSigpin::default();
            let token = giss.next_word();
            if token.contains('.') {
                let fields = getline_fields(&token, '.');
                if !fields.is_empty() {
                    sp.pin_number = fields[0].clone();
                }
                if fields.len() >= 3 {
                    sp.net_name = fields[fields.len() - 1].clone();
                }
            } else {
                sp.pin_number = token;
                giss.word(&mut sp.net_name);
            }
            pt.sigpins.push(sp);
            i += 1;
        } else {
            pt.swap_lines.push(gline.to_string());
            i += 1;
        }
    }
    i
}

fn parse_part_placement(lines: &[String], start_line: usize, part: &mut PartPlacement) -> usize {
    if start_line >= lines.len() {
        return start_line;
    }
    let header_line = lines[start_line].as_str();
    let mut iss = Iss::new(header_line);

    let mut refdes = String::new();
    let mut part_type = String::new();
    let (mut x, mut y, mut angle_code, mut mirror_flag) = (0, 0, 0, 0);

    iss.word(&mut refdes);
    iss.word(&mut part_type);
    iss.i32(&mut x);
    if iss.fail() {
        iss.clear();
        let mut actual_part_type = String::new();
        iss.word(&mut actual_part_type);
        iss.i32(&mut x);
        iss.i32(&mut y);
        iss.i32(&mut angle_code);
        iss.i32(&mut mirror_flag);
        part.power_net_name = part_type;
        part_type = actual_part_type;
    } else {
        iss.i32(&mut y);
        iss.i32(&mut angle_code);
        iss.i32(&mut mirror_flag);
    }

    part.reference = refdes.clone();
    part.part_type = part_type.clone();
    part.symbol_name = part_type;
    part.position = Point { x: x as f64, y: y as f64 };
    part.rotation = match angle_code {
        0 => 0.0,
        1 => 90.0,
        2 => 180.0,
        3 => 270.0,
        other => other as f64,
    };
    part.mirror_flags = mirror_flag;

    if !part.power_net_name.is_empty() {
        let mut variant_idx = 0;
        iss.i32(&mut variant_idx);
        if !iss.fail() {
            part.gate_index = variant_idx;
        }
    } else {
        let (mut num_attrs, mut num_displayed_values, mut num_pins, mut unused1, mut gate_idx, mut unused2) = (0, 0, 0, 0, 0, 0);
        iss.i32(&mut part.h1);
        iss.i32(&mut part.w1);
        iss.i32(&mut part.h2);
        iss.i32(&mut part.w2);
        iss.i32(&mut num_attrs);
        iss.i32(&mut num_displayed_values);
        iss.i32(&mut num_pins);
        iss.i32(&mut unused1);
        iss.i32(&mut gate_idx);
        iss.i32(&mut unused2);
        if !iss.fail() {
            part.num_attrs = num_attrs;
            part.num_displayed_values = num_displayed_values;
            part.num_pins = num_pins;
            part.gate_index = gate_idx;
            part.gate_number = gate_idx + 1;
        } else {
            let mut iss2 = Iss::new(header_line);
            let mut dummy = String::new();
            iss2.word(&mut dummy);
            iss2.word(&mut dummy);
            iss2.i32(&mut x);
            iss2.i32(&mut y);
            let mut rot_deg = 0.0;
            iss2.f64(&mut rot_deg);
            part.rotation = rot_deg;
            let mut mirror_str = String::new();
            iss2.word(&mut mirror_str);
            if !iss2.fail() && matches!(mirror_str.as_str(), "M" | "Y" | "1") {
                part.mirror_flags = 1;
            }
            iss2.i32(&mut part.sheet_number);
            iss2.i32(&mut part.gate_number);
        }
    }

    let sep_pos = refdes.rfind('-').or_else(|| refdes.rfind('.'));
    if let Some(sep_pos) = sep_pos && sep_pos + 1 < refdes.len() {
        let gate_letter = refdes.as_bytes()[sep_pos + 1];
        if gate_letter.is_ascii_alphabetic() && part.gate_index == 0 {
            part.gate_index = gate_letter.to_ascii_uppercase() as i32 - b'A' as i32;
            part.gate_number = part.gate_index + 1;
        }
    }

    let mut i = start_line + 1;

    if part.num_attrs > 0 || part.num_displayed_values > 0 {
        parse_part_fonts_and_attributes(lines, &mut i, part);

        while i < lines.len() {
            let pline = lines[i].as_str();
            if pline.is_empty() {
                break;
            }
            if is_section_marker(pline) || is_alpha(pline) {
                return i - 1;
            }
            if first_byte(pline).is_some_and(|b| b.is_ascii_digit()) {
                let mut po = PinOverride::default();
                let mut poiss = Iss::new(pline);
                let mut pin_idx = 0;
                poiss.i32(&mut pin_idx);
                poiss.i32(&mut po.height);
                poiss.i32(&mut po.width);
                poiss.i32(&mut po.angle);
                poiss.i32(&mut po.justification);
                part.pin_overrides.push(po);
            }
            i += 1;
        }
    } else {
        while i < lines.len() {
            let attr_line = lines[i].as_str();
            if attr_line.is_empty() {
                break;
            }
            if is_section_marker(attr_line) {
                return i - 1;
            }
            if attr_line.starts_with('@') {
                part.attributes.push(parse_simplified_attribute(&attr_line[1..]));
                i += 1;
            } else if is_alpha(attr_line) {
                return i - 1;
            } else {
                i += 1;
            }
        }
    }

    i - 1
}

fn parse_part_fonts_and_attributes(lines: &[String], i: &mut usize, part: &mut PartPlacement) {
    if *i < lines.len() && lines[*i].len() >= 2 && lines[*i].starts_with('"') {
        if let Some(name) = font_line(&lines[*i]) {
            part.font1 = name;
        }
        *i += 1;
    }
    if *i < lines.len() && lines[*i].len() >= 2 && lines[*i].starts_with('"') {
        if let Some(name) = font_line(&lines[*i]) {
            part.font2 = name;
        }
        *i += 1;
    }

    let mut a = 0;
    while a < part.num_attrs && *i + 1 < lines.len() {
        let mut attr = PartAttribute::default();
        let mut aiss = Iss::new(&lines[*i]);
        let (mut ax, mut ay, mut angle, mut disp, mut h, mut w, mut vis) = (0, 0, 0, 0, 0, 0, 0);
        aiss.i32(&mut ax);
        aiss.i32(&mut ay);
        aiss.i32(&mut angle);
        aiss.i32(&mut disp);
        aiss.i32(&mut h);
        aiss.i32(&mut w);
        aiss.i32(&mut vis);
        attr.position = Point { x: ax as f64, y: ay as f64 };
        attr.rotation = angle as f64;
        attr.justification = disp;
        attr.height = h;
        attr.width = w;
        attr.size = h as f64;
        attr.visibility = vis;
        attr.visible = vis == 0;
        if let Some(name) = quoted_name(&aiss.rest()) {
            attr.font_name = name;
        }
        *i += 1;
        if *i < lines.len() {
            attr.name = lines[*i].clone();
        }
        part.attributes.push(attr);
        *i += 1;
        a += 1;
    }

    let mut d = 0;
    while d < part.num_displayed_values && *i < lines.len() {
        if first_byte(&lines[*i]).is_some_and(|b| b.is_ascii_digit()) {
            *i += 1;
        }
        if *i >= lines.len() {
            break;
        }
        let val_line = lines[*i].as_str();
        if val_line.len() > 2 && val_line.starts_with('"') && let Some(close_q) = val_line[1..].find('"').map(|p| p + 1) {
            let attr_name = val_line[1..close_q].to_string();
            let attr_value = if close_q + 1 < val_line.len() { trim_start_blank(&val_line[close_q + 1..]).to_string() } else { String::new() };
            part.attr_overrides.insert(attr_name, attr_value);
        }
        *i += 1;
        d += 1;
    }

    for attr in &mut part.attributes {
        if let Some(value) = part.attr_overrides.get(&attr.name) {
            attr.value = value.clone();
        }
    }
}

fn parse_simplified_attribute(text: &str) -> PartAttribute {
    let mut attr = PartAttribute::default();
    let mut aiss = Iss::new(text);
    aiss.word(&mut attr.name);

    let mut rest = String::new();
    getline_keep(&mut aiss, &mut rest);
    let trimmed = trim_start_blank(&rest);
    if !trimmed.is_empty() {
        rest = trimmed.to_string();
        if rest.starts_with('"') {
            if let Some(end_quote) = rest[1..].find('"').map(|p| p + 1) {
                attr.value = rest[1..end_quote].to_string();
                rest = rest[end_quote + 1..].to_string();
            }
        } else {
            let source = rest.clone();
            let mut viss = Iss::new(&source);
            viss.word(&mut attr.value);
            getline_keep(&mut viss, &mut rest);
        }

        let mut piss = Iss::new(&rest);
        piss.f64(&mut attr.position.x);
        piss.f64(&mut attr.position.y);
        piss.f64(&mut attr.rotation);
        piss.f64(&mut attr.size);
        let mut vis_str = String::new();
        piss.word(&mut vis_str);
        if !piss.fail() {
            attr.visible = !matches!(vis_str.as_str(), "N" | "0" | "H");
        }
    }
    attr
}

fn parse_signal_def(lines: &[String], start_line: usize, signal: &mut SchSignal) -> usize {
    if start_line >= lines.len() {
        return start_line;
    }
    let header_line = lines[start_line].as_str();
    if extract_section_name(header_line) != "SIGNAL" {
        return start_line;
    }
    let Some(after_marker) = header_line[1..].find('*').map(|p| p + 1) else { return start_line };

    let mut iss = Iss::new(&header_line[after_marker + 1..]);
    iss.word(&mut signal.name);
    iss.i32(&mut signal.flags1);
    iss.i32(&mut signal.flags2);

    let mut i = start_line + 1;

    if signal.flags2 == 1 && i < lines.len() {
        let func_line = lines[i].as_str();
        if func_line.contains("\"FUNCTION\"") || func_line.starts_with("FUNCTION") {
            if let Some(q_start) = func_line.find('"') && let Some(q_end) = func_line[q_start + 1..].find('"').map(|p| p + q_start + 1) {
                let after = &func_line[q_end + 1..];
                let trimmed = trim_start_blank(after);
                if !trimmed.is_empty() {
                    signal.function = trimmed.to_string();
                }
            }
            i += 1;
        }
    }

    while i < lines.len() {
        let line = lines[i].as_str();
        if line.is_empty() {
            i += 1;
            continue;
        }
        if is_section_marker(line) {
            return i - 1;
        }

        let mut wire = WireSegment::default();
        let mut wiss = Iss::new(line);
        wiss.word(&mut wire.endpoint_a);
        wiss.word(&mut wire.endpoint_b);
        wiss.i32(&mut wire.vertex_count);
        wiss.i32(&mut wire.flags);

        if wire.endpoint_a.is_empty() || wire.endpoint_b.is_empty() {
            i += 1;
            continue;
        }
        i += 1;

        let mut v = 0;
        while v < wire.vertex_count && i < lines.len() {
            let pt_line = lines[i].as_str();
            if pt_line.is_empty() || is_section_marker(pt_line) {
                break;
            }
            let mut pt = Point::default();
            let mut piss = Iss::new(pt_line);
            piss.f64(&mut pt.x);
            piss.f64(&mut pt.y);
            wire.vertices.push(pt);
            i += 1;
            v += 1;
        }

        if let (Some(first), Some(last)) = (wire.vertices.first().copied(), wire.vertices.last().copied()) {
            wire.start = first;
            wire.end = last;
        }
        signal.wires.push(wire);
    }

    if i > 0 {
        i - 1
    } else {
        start_line
    }
}
