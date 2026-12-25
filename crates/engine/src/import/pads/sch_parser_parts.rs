// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_parser.cpp: the sections *PARTTYPE*, *PART*, *OFFPAGE REFS*,
// *TIEDOTS*, *CONNECTION*, *NETNAMES*, and the lookups of the parser.

use std::collections::BTreeSet;

use super::common::parse_int;
use super::sch_parser::{first_byte, quoted_start, read_font, read_point, section_marker, trim_start_blank, Lines, PadsSchParser};
use super::sch_types::*;
use super::stream::Iss;

fn getline_fields(text: &str, delimiter: char) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.strip_suffix(delimiter).unwrap_or(text).split(delimiter).collect()
}

fn is_alpha(text: &str) -> bool {
    first_byte(text).is_some_and(|b| b.is_ascii_alphabetic())
}

fn is_digit(text: &str) -> bool {
    first_byte(text).is_some_and(|b| b.is_ascii_digit())
}

impl PadsSchParser {
    pub(super) fn parse_section_parttype(&mut self, lines: &mut Lines) {
        while let Some(line) = lines.in_section() {
            let mut pt = ParttypeDef::default();
            let mut iss = Iss::new(line);
            iss.word(&mut pt.name);
            iss.word(&mut pt.category);
            iss.read_i32s([&mut pt.num_physical, &mut pt.num_sigpins, &mut pt.unused, &mut pt.num_swap_groups]);
            if pt.name.is_empty() {
                continue;
            }
            lines.timestamp(&mut pt.timestamp);

            let keyword = match pt.name.as_str() {
                "$GND_SYMS" => Some("GND"),
                "$PWR_SYMS" => Some("PWR"),
                "$OSR_SYMS" => Some("OSR"),
                _ => None,
            };
            let is_v52_gates = lines.peek().is_some_and(|line| line.len() >= 3 && line.starts_with("G:"));
            match keyword {
                Some(_) if !is_v52_gates => parse_special_variants(lines, &mut pt),
                _ => {
                    if let Some(keyword) = keyword {
                        keyword.clone_into(&mut pt.special_keyword);
                    }
                    parse_gate_blocks(lines, &mut pt, keyword.is_some());
                }
            }
            self.part_types.insert(pt.name.clone(), pt);
        }
    }

    pub(super) fn parse_section_part(&mut self, lines: &mut Lines) {
        while let Some(line) = lines.in_section() {
            if !is_alpha(line) {
                continue;
            }
            let mut part = parse_part_placement(line, lines);
            if !part.reference.is_empty() {
                part.sheet_number = self.current_sheet;
                self.part_placements.push(part);
            }
        }
    }

    pub(super) fn parse_section_offpagerefs(&mut self, lines: &mut Lines) {
        for line in lines.section().filter(|line| line.starts_with("@@@O")) {
            let mut iss = Iss::new(line);
            let mut opc = OffPageConnector { id: numbered_id(&mut iss, "@@@O"), source_sheet: self.current_sheet, ..OffPageConnector::default() };
            iss.word(&mut opc.signal_name);
            iss.word(&mut opc.symbol_lib);
            opc.position = read_point(&mut iss);
            iss.read_i32s([&mut opc.rotation, &mut opc.flags1, &mut opc.flags2]);
            self.off_page_connectors.push(opc);
        }
    }

    pub(super) fn parse_section_tiedots(&mut self, lines: &mut Lines) {
        for line in lines.section().filter(|line| line.starts_with("@@@D")) {
            let mut iss = Iss::new(line);
            let id = numbered_id(&mut iss, "@@@D");
            self.tied_dots.push(TiedDot { id, position: read_point(&mut iss), sheet_number: self.current_sheet });
        }
    }

    pub(super) fn parse_section_connection(&mut self, lines: &mut Lines) {
        loop {
            while lines.in_section().is_some() {}
            let Some(header) = lines.next_if(|line| section_marker(line).is_some_and(|(name, _)| name == "SIGNAL")) else { return };
            let mut signal = parse_signal_def(header, lines);
            if signal.name.is_empty() {
                continue;
            }
            for wire in &mut signal.wires {
                wire.sheet_number = self.current_sheet;
            }
            for endpoint in signal.wires.iter().flat_map(|wire| [&wire.endpoint_a, &wire.endpoint_b]).filter(|endpoint| !endpoint.contains("@@@")) {
                let Some((reference, pin_number)) = endpoint.split_once('.') else { continue };
                if !signal.connections.iter().any(|existing| existing.reference == reference && existing.pin_number == pin_number) {
                    signal.connections.push(PinConnection { reference: reference.to_owned(), pin_number: pin_number.to_owned(), sheet_number: self.current_sheet });
                }
            }
            self.signals.push(signal);
        }
    }

    pub(super) fn parse_section_netnames(&mut self, lines: &mut Lines) {
        for line in lines.section() {
            let mut label = NetnameLabel::default();
            let mut iss = Iss::new(line);
            iss.word(&mut label.net_name);
            iss.word(&mut label.anchor_ref);
            iss.read_i32s([&mut label.x_offset, &mut label.y_offset, &mut label.rotation, &mut label.justification]);
            iss.read_i32s([&mut label.f3, &mut label.f4, &mut label.f5, &mut label.f6, &mut label.f7]);
            iss.read_i32s([&mut label.height, &mut label.width_pct]);
            read_font(&mut iss, &mut label.font_name);
            self.net_name_labels.push(label);
        }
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

fn numbered_id(iss: &mut Iss, prefix: &str) -> i32 {
    iss.next_word().strip_prefix(prefix).map_or(0, |id| parse_int(id, 0))
}

fn parse_special_variants(lines: &mut Lines, pt: &mut ParttypeDef) {
    let Some(line) = lines.next() else { return };
    let mut iss = Iss::new(line);
    iss.word(&mut pt.special_keyword);
    let [num_variants] = iss.i32s();
    for _ in 0..num_variants {
        let Some(line) = lines.next() else { return };
        let mut variant = SpecialVariant::default();
        let mut iss = Iss::new(line);
        iss.word(&mut variant.decal_name);
        iss.word(&mut variant.pin_type);
        iss.word(&mut variant.net_suffix);
        pt.special_variants.push(variant);
    }
}

fn parse_pin_line(line: &str, with_name: bool) -> ParttypePin {
    let mut pin = ParttypePin::default();
    let mut iss = Iss::new(line);
    iss.word(&mut pin.pin_id);
    iss.i32(&mut pin.swap_group);
    if let Some(byte) = first_byte(iss.next_word()) {
        pin.pin_type = byte;
    }
    if with_name {
        iss.word(&mut pin.pin_name);
    }
    pin
}

fn parse_pin_token(token: &str) -> ParttypePin {
    let mut pin = ParttypePin::default();
    let mut fields = getline_fields(token, '.').into_iter();
    if let Some(id) = fields.next() {
        id.clone_into(&mut pin.pin_id);
    }
    if let Some(group) = fields.next() {
        pin.swap_group = parse_int(group, 0);
    }
    if let Some(byte) = fields.next().and_then(first_byte) {
        pin.pin_type = byte;
    }
    if let Some(name) = fields.next() {
        name.clone_into(&mut pin.pin_name);
    }
    pin
}

fn parse_v52_gate(decals: &str, fields: &mut Iss, lines: &mut Lines) -> GateDef {
    let decal_names: Vec<String> = decals.split(':').filter(|name| !name.is_empty()).map(str::to_owned).collect();
    let mut gate = GateDef { num_decal_variants: decal_names.len() as i32, decal_names, ..GateDef::default() };
    fields.read_i32s([&mut gate.swap_flag, &mut gate.num_pins]);

    let wanted = usize::try_from(gate.num_pins).unwrap_or(0);
    while gate.pins.len() < wanted {
        let Some(line) = lines.next_if(|line| !line.is_empty() && section_marker(line).is_none() && !line.starts_with("G:") && !line.starts_with("SIGPIN")) else { break };
        let mut iss = Iss::new(line);
        let missing = wanted - gate.pins.len();
        gate.pins.extend(std::iter::from_fn(|| iss.try_word()).take(missing).map(parse_pin_token));
    }
    gate
}

fn parse_gate_blocks(lines: &mut Lines, pt: &mut ParttypeDef, is_special: bool) {
    while let Some(line) = lines.adjacent() {
        let mut iss = Iss::new(line);
        match iss.next_word() {
            "GATE" => {
                let mut gate = GateDef::default();
                iss.read_i32s([&mut gate.num_decal_variants, &mut gate.num_pins, &mut gate.swap_flag]);
                gate.decal_names.extend((0..gate.num_decal_variants).map_while(|_| lines.adjacent()).map(str::to_owned));
                gate.pins.extend((0..gate.num_pins).map_while(|_| lines.adjacent()).map(|line| parse_pin_line(line, true)));
                pt.gates.push(gate);
            }
            "CONN" => {
                pt.is_connector = true;
                let mut gate = GateDef::default();
                iss.read_i32s([&mut gate.num_decal_variants, &mut gate.num_pins]);
                gate.decal_names.extend((0..gate.num_decal_variants).map_while(|_| lines.adjacent()).map(|line| Iss::new(line).next_word().to_owned()));
                gate.pins.extend((0..gate.num_pins).map_while(|_| lines.adjacent()).map(|line| parse_pin_line(line, false)));
                pt.gates.push(gate);
            }
            "SIGPIN" => {
                let mut sigpin = ParttypeSigpin::default();
                let token = iss.next_word();
                if token.contains('.') {
                    let fields = getline_fields(token, '.');
                    if let Some(number) = fields.first() {
                        (*number).clone_into(&mut sigpin.pin_number);
                    }
                    if let [_, _, .., net_name] = fields[..] {
                        net_name.clone_into(&mut sigpin.net_name);
                    }
                } else {
                    token.clone_into(&mut sigpin.pin_number);
                    iss.word(&mut sigpin.net_name);
                }
                pt.sigpins.push(sigpin);
            }
            keyword => match keyword.strip_prefix("G:").filter(|decals| !decals.is_empty()) {
                Some(decals) => {
                    pt.is_connector |= pt.category == "CON";
                    let gate = parse_v52_gate(decals, &mut iss, lines);
                    if is_special {
                        pt.special_variants.push(SpecialVariant {
                            decal_name: gate.decal_names.first().cloned().unwrap_or_default(),
                            pin_type: gate.pins.first().map(|pin| char::from(pin.pin_type).to_string()).unwrap_or_default(),
                            ..SpecialVariant::default()
                        });
                    }
                    pt.gates.push(gate);
                }
                None => pt.swap_lines.push(line.to_owned()),
            },
        }
    }
}

fn parse_part_placement(header: &str, lines: &mut Lines) -> PartPlacement {
    let mut part = PartPlacement::default();
    let mut iss = Iss::new(header);
    let refdes = iss.next_word();
    let mut part_type = iss.next_word();
    let [mut x] = iss.i32s();
    if iss.fail() {
        iss.clear();
        part_type.clone_into(&mut part.power_net_name);
        part_type = iss.next_word();
        iss.i32(&mut x);
    }
    let [y, angle_code, mirror_flag] = iss.i32s();

    refdes.clone_into(&mut part.reference);
    part_type.clone_into(&mut part.part_type);
    part_type.clone_into(&mut part.symbol_name);
    part.position = Point { x: f64::from(x), y: f64::from(y) };
    part.rotation = match angle_code {
        1 => 90.0,
        2 => 180.0,
        3 => 270.0,
        other => f64::from(other),
    };
    part.mirror_flags = mirror_flag;

    if part.power_net_name.is_empty() {
        iss.read_i32s([&mut part.h1, &mut part.w1, &mut part.h2, &mut part.w2]);
        let [num_attrs, num_displayed_values, num_pins, _, gate_index, _] = iss.i32s();
        if iss.fail() {
            let mut iss = Iss::new(header);
            iss.next_word();
            iss.next_word();
            let [_, _] = iss.i32s();
            part.rotation = 0.0;
            iss.f64(&mut part.rotation);
            if matches!(iss.next_word(), "M" | "Y" | "1") {
                part.mirror_flags = 1;
            }
            iss.read_i32s([&mut part.sheet_number, &mut part.gate_number]);
        } else {
            part = PartPlacement { num_attrs, num_displayed_values, num_pins, gate_index, gate_number: gate_index + 1, ..part };
        }
    } else {
        let [variant] = iss.i32s();
        if !iss.fail() {
            part.gate_index = variant;
        }
    }

    let suffix = refdes.rsplit_once('-').or_else(|| refdes.rsplit_once('.')).and_then(|(_, suffix)| first_byte(suffix));
    if let Some(letter) = suffix.filter(u8::is_ascii_alphabetic)
        && part.gate_index == 0
    {
        part.gate_index = i32::from(letter.to_ascii_uppercase() - b'A');
        part.gate_number = part.gate_index + 1;
    }

    let detailed = part.num_attrs > 0 || part.num_displayed_values > 0;
    if detailed {
        parse_part_fonts_and_attributes(lines, &mut part);
    }
    while let Some(line) = lines.next_if(|line| !line.is_empty() && section_marker(line).is_none() && !is_alpha(line)) {
        if !detailed {
            part.attributes.extend(line.strip_prefix('@').map(parse_simplified_attribute));
        } else if is_digit(line) {
            let mut pin = PinOverride::default();
            let mut iss = Iss::new(line);
            let [_] = iss.i32s();
            iss.read_i32s([&mut pin.height, &mut pin.width, &mut pin.angle, &mut pin.justification]);
            part.pin_overrides.push(pin);
        }
    }
    part
}

fn parse_part_fonts_and_attributes(lines: &mut Lines, part: &mut PartPlacement) {
    lines.font(&mut part.font1);
    lines.font(&mut part.font2);

    for _ in 0..part.num_attrs {
        let Some((line, name)) = lines.pair() else { break };
        let mut iss = Iss::new(line);
        let position = read_point(&mut iss);
        let [angle, justification, height, width, visibility] = iss.i32s();
        let mut attr = PartAttribute {
            name: name.to_owned(),
            position,
            rotation: f64::from(angle),
            justification,
            height,
            width,
            size: f64::from(height),
            visibility,
            visible: visibility == 0,
            ..PartAttribute::default()
        };
        read_font(&mut iss, &mut attr.font_name);
        part.attributes.push(attr);
    }

    for _ in 0..part.num_displayed_values {
        lines.next_if(is_digit);
        let Some(line) = lines.next() else { break };
        if line.len() > 2
            && let Some((name, value)) = quoted_start(line)
        {
            part.attr_overrides.insert(name.to_owned(), trim_start_blank(value).to_owned());
        }
    }

    for attr in &mut part.attributes {
        if let Some(value) = part.attr_overrides.get(&attr.name) {
            attr.value.clone_from(value);
        }
    }
}

fn parse_simplified_attribute(text: &str) -> PartAttribute {
    let mut attr = PartAttribute::default();
    let mut iss = Iss::new(text);
    iss.word(&mut attr.name);

    let mut rest = trim_start_blank(iss.rest());
    if rest.is_empty() {
        return attr;
    }
    if rest.starts_with('"') {
        if let Some((value, after)) = quoted_start(rest) {
            value.clone_into(&mut attr.value);
            rest = after;
        }
    } else {
        let mut iss = Iss::new(rest);
        iss.word(&mut attr.value);
        let after = iss.rest();
        if !iss.fail() {
            rest = after;
        }
    }

    let mut iss = Iss::new(rest);
    iss.read_f64s([&mut attr.position.x, &mut attr.position.y, &mut attr.rotation, &mut attr.size]);
    if let Some(visible) = iss.try_word() {
        attr.visible = !matches!(visible, "N" | "0" | "H");
    }
    attr
}

fn parse_signal_def(header: &str, lines: &mut Lines) -> SchSignal {
    let mut signal = SchSignal::default();
    let fields = section_marker(header).map_or("", |(_, fields)| fields);
    let mut iss = Iss::new(fields);
    iss.word(&mut signal.name);
    iss.read_i32s([&mut signal.flags1, &mut signal.flags2]);

    if signal.flags2 == 1
        && let Some(line) = lines.next_if(|line| line.contains("\"FUNCTION\"") || line.starts_with("FUNCTION"))
    {
        let after = line.split_once('"').and_then(|(_, quoted)| quoted.split_once('"')).map_or("", |(_, after)| after);
        trim_start_blank(after).clone_into(&mut signal.function);
    }

    while let Some(line) = lines.in_section() {
        let mut wire = WireSegment::default();
        let mut iss = Iss::new(line);
        iss.word(&mut wire.endpoint_a);
        iss.word(&mut wire.endpoint_b);
        iss.read_i32s([&mut wire.vertex_count, &mut wire.flags]);
        if wire.endpoint_a.is_empty() || wire.endpoint_b.is_empty() {
            continue;
        }
        wire.vertices.extend((0..wire.vertex_count).map_while(|_| lines.adjacent()).map(|line| {
            let mut point = Point::default();
            Iss::new(line).read_f64s([&mut point.x, &mut point.y]);
            point
        }));
        if let (Some(&first), Some(&last)) = (wire.vertices.first(), wire.vertices.last()) {
            wire.start = first;
            wire.end = last;
        }
        signal.wires.push(wire);
    }
    signal
}
