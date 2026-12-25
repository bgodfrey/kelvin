// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the sections *PARTTYPE*, *REUSE*, *CLUSTER*, *JUMPER*,
// *TESTPOINT*, *NETCLASS*, *DIFFPAIR* and the layer definitions.

use super::common::parse_int;
use super::parser::Parser;
use super::parser_types::*;
use super::stream::Iss;

fn is_integer(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit())
}

fn tokenize(line: &str) -> Vec<String> {
    let mut iss = Iss::new(line);
    let mut tokens = Vec::new();
    loop {
        let mut token = String::new();
        iss.word(&mut token);
        if iss.fail() {
            return tokens;
        }
        tokens.push(token);
    }
}

fn parse_pin_elec_type(c: u8) -> PinElecType {
    match c {
        b'S' => PinElecType::Source,
        b'B' => PinElecType::Bidirectional,
        b'C' => PinElecType::OpenCollector,
        b'T' => PinElecType::Tristate,
        b'L' => PinElecType::Load,
        b'Z' => PinElecType::Terminator,
        b'P' => PinElecType::Power,
        b'G' => PinElecType::Ground,
        _ => PinElecType::Undefined,
    }
}

fn strip_one_space(mut text: String) -> String {
    if text.starts_with(' ') {
        text.remove(0);
    }
    text
}

pub(super) fn name_and_value(line: &str) -> (String, String) {
    if let Some(quoted) = line.strip_prefix('"') {
        return quoted.split_once('"').map_or_else(Default::default, |(name, value)| (name.to_string(), strip_one_space(value.to_string())));
    }
    let mut iss = Iss::new(line);
    let name = iss.next_word();
    iss.ws();
    (name, strip_one_space(iss.rest()))
}

fn read_naming(ss: &mut Iss, next_token: &mut String, naming: &mut String, read_next: bool) {
    match next_token.as_str() {
        "PREFIX" | "SUFFIX" | "START" | "INCREMENT" => {
            let mut param = String::new();
            ss.word(&mut param);
            *naming = format!("{next_token} {param}");
            if read_next {
                ss.word(next_token);
            }
        }
        "NEXT" => {
            *naming = next_token.clone();
            if read_next {
                ss.word(next_token);
            }
        }
        _ => {}
    }
}

impl Parser {
    pub(super) fn parse_section_parttype(&mut self) {
        let mut current_part_type: Option<String> = None;
        let mut current_gate: Option<usize> = None;
        let mut pending_gates = 0;
        let mut pending_gate_pins = 0;
        let mut pending_sig_pins = 0;
        let mut pending_unused_pins = 0;

        while let Some(mut line) = self.read_data_line() {
            if line.starts_with('{') && current_part_type.is_some() {
                while let Some(attr_line) = self.read_line() {
                    line = attr_line;
                    if line.starts_with('}') {
                        break;
                    }
                    if line.starts_with('*') {
                        self.push_back_line(line);
                        return;
                    }
                    let (attr_name, attr_value) = name_and_value(&line);
                    if !attr_name.is_empty() && !attr_value.is_empty() {
                        let key = current_part_type.as_ref().expect("checked above");
                        self.part_types.get_mut(key).expect("the part type exists").attributes.insert(attr_name, attr_value);
                    }
                }
                continue;
            }

            if line.starts_with('{') || line.starts_with('}') {
                continue;
            }

            let tokens = tokenize(&line);
            if tokens.is_empty() {
                continue;
            }

            if pending_gate_pins > 0 {
                for token in &tokens {
                    if pending_gate_pins == 0 {
                        break;
                    }
                    pending_gate_pins -= 1;
                    let parts: Vec<&str> = token.split('.').collect();
                    if parts.len() < 3 {
                        continue;
                    }
                    let is_numeric_second = is_integer(parts[1]);
                    if current_gate.is_some() && parts[2].len() == 1 && !is_numeric_second {
                        let mut gpin = GatePin { pin_number: parts[0].to_string(), swap_type: parse_int(parts[1], 0), ..GatePin::default() };
                        if !parts[2].is_empty() {
                            gpin.elec_type = parse_pin_elec_type(parts[2].as_bytes()[0]);
                        }
                        if parts.len() >= 4 {
                            gpin.func_name = parts[3].to_string();
                        }
                        let key = current_part_type.as_ref().expect("a gate belongs to a part type");
                        let part_type = self.part_types.get_mut(key).expect("the part type exists");
                        part_type.gates[current_gate.expect("checked above")].pins.push(gpin);
                    } else if is_numeric_second {
                        let pad_idx = parse_int(parts[1], -1);
                        if pad_idx >= 0 {
                            let key = current_part_type.as_ref().expect("a pin map belongs to a part type");
                            self.part_types.get_mut(key).expect("the part type exists").pin_pad_map.insert(parts[0].to_string(), pad_idx);
                        }
                    }
                }
                continue;
            }

            if pending_gates == 0 && pending_sig_pins == 0 && pending_unused_pins > 0 {
                pending_unused_pins -= pending_unused_pins.min(tokens.len() as i32);
                continue;
            }

            if current_part_type.is_some() && tokens.len() >= 3 && tokens[0] == "G" && is_integer(&tokens[1]) && is_integer(&tokens[2]) {
                let gate = GateDef { gate_swap_type: parse_int(&tokens[1], 0), ..GateDef::default() };
                let key = current_part_type.as_ref().expect("checked above");
                let part_type = self.part_types.get_mut(key).expect("the part type exists");
                part_type.gates.push(gate);
                current_gate = Some(part_type.gates.len() - 1);
                pending_gate_pins = parse_int(&tokens[2], 0);
                if pending_gates > 0 {
                    pending_gates -= 1;
                }
                continue;
            }

            if let Some(key) = current_part_type.as_ref().filter(|_| tokens[0] == "SIGPIN") {
                let mut sss = Iss::new(&line);
                let mut keyword = String::new();
                let mut sigpin = SigPin::default();
                sss.word(&mut keyword);
                sss.word(&mut sigpin.pin_number);
                sss.f64(&mut sigpin.width);
                sss.word(&mut sigpin.signal_name);
                if !sigpin.pin_number.is_empty() {
                    self.part_types.get_mut(key).expect("the part type exists").signal_pins.push(sigpin);
                }
                if pending_sig_pins > 0 {
                    pending_sig_pins -= 1;
                }
                continue;
            }

            let mut pt = PartType { name: tokens[0].clone(), ..PartType::default() };
            if tokens.len() > 1 {
                pt.decal_name = tokens[1].clone();
            }
            self.part_types.insert(pt.name.clone(), pt.clone());
            current_part_type = Some(pt.name);
            current_gate = None;
            pending_gates = 0;
            pending_gate_pins = 0;
            pending_sig_pins = 0;
            pending_unused_pins = 0;

            for ii in 2..tokens.len() {
                if !is_integer(&tokens[ii]) {
                    continue;
                }
                pending_gates = parse_int(&tokens[ii], 0);
                if ii + 1 < tokens.len() && is_integer(&tokens[ii + 1]) {
                    pending_sig_pins = parse_int(&tokens[ii + 1], 0);
                }
                if ii + 2 < tokens.len() && is_integer(&tokens[ii + 2]) {
                    pending_unused_pins = parse_int(&tokens[ii + 2], 0);
                }
                break;
            }
        }
    }

    pub(super) fn parse_section_reuse(&mut self) {
        let mut current_block: Option<String> = None;
        while let Some(line) = self.read_data_line() {
            let mut ss = Iss::new(&line);
            let mut keyword = String::new();
            ss.word(&mut keyword);

            if keyword == "TYPE" {
                let typename_val = strip_one_space(ss.rest());
                let block = ReuseBlock { name: typename_val.clone(), ..ReuseBlock::default() };
                self.reuse_blocks.insert(typename_val.clone(), block);
                current_block = Some(typename_val);
                continue;
            }
            let Some(key) = current_block.clone() else { continue };
            match keyword.as_str() {
                "TIMESTAMP" => {
                    let mut timestamp = 0;
                    ss.i32(&mut timestamp);
                    self.reuse_blocks.get_mut(&key).expect("the block exists").timestamp = timestamp as i64;
                }
                "PART_NAMING" => {
                    self.reuse_blocks.get_mut(&key).expect("the block exists").part_naming = strip_one_space(ss.rest());
                }
                "PART" => {
                    let part_name = strip_one_space(ss.rest());
                    self.reuse_blocks.get_mut(&key).expect("the block exists").part_names.push(part_name);
                }
                "NET_NAMING" => {
                    self.reuse_blocks.get_mut(&key).expect("the block exists").net_naming = strip_one_space(ss.rest());
                }
                "NET" => {
                    let mut merge_flag = 0;
                    ss.i32(&mut merge_flag);
                    let netname = strip_one_space(ss.rest());
                    self.reuse_blocks.get_mut(&key).expect("the block exists").nets.push(ReuseNet { merge: merge_flag == 1, name: netname });
                }
                "REUSE" => {
                    let mut instance = ReuseInstance::default();
                    ss.word(&mut instance.instance_name);
                    let mut next_token = String::new();
                    ss.word(&mut next_token);
                    read_naming(&mut ss, &mut next_token, &mut instance.part_naming, true);
                    read_naming(&mut ss, &mut next_token, &mut instance.net_naming, false);
                    let mut glued_str = String::new();
                    ss.f64(&mut instance.location.x);
                    ss.f64(&mut instance.location.y);
                    ss.f64(&mut instance.rotation);
                    ss.word(&mut glued_str);
                    instance.glued = matches!(glued_str.as_str(), "Y" | "YES" | "1");
                    self.reuse_blocks.get_mut(&key).expect("the block exists").instances.push(instance);
                }
                _ => {}
            }
        }
    }

    pub(super) fn parse_section_cluster(&mut self) {
        let mut current_cluster: Option<usize> = None;
        while let Some(line) = self.read_data_line() {
            let mut ss = Iss::new(&line);
            let mut first_token = String::new();
            ss.word(&mut first_token);
            if first_token.is_empty() {
                continue;
            }
            if first_token.bytes().all(|byte| byte.is_ascii_digit()) {
                let mut cluster = Cluster { id: parse_int(&first_token, 0), ..Cluster::default() };
                let mut name = String::new();
                ss.word(&mut name);
                cluster.name = if !ss.fail() { name } else { format!("Cluster_{first_token}") };
                self.clusters.push(cluster);
                current_cluster = Some(self.clusters.len() - 1);
            } else if let Some(index) = current_cluster {
                let cluster = &mut self.clusters[index];
                if first_token.contains('.') {
                    cluster.segment_refs.push(first_token);
                } else {
                    cluster.net_names.push(first_token);
                }
                loop {
                    let mut item = String::new();
                    ss.word(&mut item);
                    if ss.fail() {
                        break;
                    }
                    if item.contains('.') {
                        cluster.segment_refs.push(item);
                    } else {
                        cluster.net_names.push(item);
                    }
                }
            }
        }
    }

    pub(super) fn parse_section_jumper(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut ss = Iss::new(&line);
            let (mut name, mut flags) = (String::new(), String::new());
            let (mut minlen, mut maxlen, mut lenincr) = (0.0, 0.0, 0.0);
            let mut lcount = 0;
            let (mut padstack, mut end_padstack) = (String::new(), String::new());
            ss.word(&mut name);
            ss.word(&mut flags);
            ss.f64(&mut minlen);
            ss.f64(&mut maxlen);
            ss.f64(&mut lenincr);
            ss.i32(&mut lcount);
            ss.word(&mut padstack);
            if ss.fail() {
                continue;
            }
            ss.word(&mut end_padstack);

            let mut jumper = JumperDef { name, min_length: minlen, max_length: maxlen, length_increment: lenincr, padstack, end_padstack, ..JumperDef::default() };
            for c in flags.bytes() {
                match c {
                    b'V' => jumper.via_enabled = true,
                    b'N' => jumper.via_enabled = false,
                    b'W' => jumper.wirebond = true,
                    b'D' => jumper.display_silk = true,
                    b'G' => jumper.glued = true,
                    _ => {}
                }
            }

            for _ in 0..lcount {
                let Some(line) = self.read_line() else { break };
                let mut attr = Attribute::parse(&line, &["M", "1"]);
                if self.has_font_lines {
                    let Some(font_line) = self.read_line() else { break };
                    attr.font_info = font_line;
                }
                jumper.labels.push(attr);
            }
            self.jumper_defs.push(jumper);
        }
    }

    pub(super) fn parse_section_testpoint(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut ss = Iss::new(&line);
            let mut point_type = String::new();
            ss.word(&mut point_type);
            if point_type.is_empty() {
                continue;
            }
            let mut tp = TestPoint { point_type, ..TestPoint::default() };
            ss.f64(&mut tp.x);
            ss.f64(&mut tp.y);
            ss.i32(&mut tp.side);
            ss.word(&mut tp.net_name);
            ss.word(&mut tp.symbol_name);
            if !tp.net_name.is_empty() {
                self.test_points.push(tp);
            }
        }
    }

    pub(super) fn parse_section_netclass(&mut self) {
        let mut current_class = NetClassDef::default();
        let mut in_class = false;
        while let Some(line) = self.read_line() {
            if line.starts_with('*') {
                if in_class && !current_class.name.is_empty() {
                    self.net_classes.push(current_class.clone());
                }
                self.push_back_line(line);
                break;
            }
            let mut ss = Iss::new(&line);
            let mut token = String::new();
            ss.word(&mut token);
            if token.is_empty() {
                continue;
            }
            if token == "CLASS" || token == "NETCLASS" {
                if in_class && !current_class.name.is_empty() {
                    self.net_classes.push(current_class.clone());
                }
                current_class = NetClassDef::default();
                ss.word(&mut current_class.name);
                in_class = true;
            } else if token == "CLEARANCE" && in_class {
                ss.f64(&mut current_class.clearance);
            } else if token == "TRACKWIDTH" && in_class {
                ss.f64(&mut current_class.track_width);
            } else if token == "VIASIZE" && in_class {
                ss.f64(&mut current_class.via_size);
            } else if token == "VIADRILL" && in_class {
                ss.f64(&mut current_class.via_drill);
            } else if token == "DIFFPAIRGAP" && in_class {
                ss.f64(&mut current_class.diff_pair_gap);
            } else if token == "DIFFPAIRWIDTH" && in_class {
                ss.f64(&mut current_class.diff_pair_width);
            } else if token == "NET" && in_class {
                let mut net_name = String::new();
                ss.word(&mut net_name);
                if !net_name.is_empty() {
                    current_class.net_names.push(net_name);
                }
            } else if !token.starts_with('#') && (!in_class || current_class.name.is_empty()) {
                if in_class && !current_class.name.is_empty() {
                    self.net_classes.push(current_class.clone());
                }
                current_class = NetClassDef { name: token, ..NetClassDef::default() };
                in_class = true;
            }
        }
        if in_class && !current_class.name.is_empty() {
            self.net_classes.push(current_class);
        }
    }

    pub(super) fn parse_section_diffpair(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut ss = Iss::new(&line);
            let mut token = String::new();
            ss.word(&mut token);
            if token.is_empty() {
                continue;
            }
            if token == "DIFFPAIR" || token == "PAIR" {
                let mut dp = DiffPairDef::default();
                ss.word(&mut dp.name);
                let (mut pos_net, mut neg_net) = (String::new(), String::new());
                ss.word(&mut pos_net);
                ss.word(&mut neg_net);
                if !pos_net.is_empty() {
                    dp.positive_net = pos_net;
                }
                if !neg_net.is_empty() {
                    dp.negative_net = neg_net;
                }
                let (mut gap, mut width) = (0.0, 0.0);
                ss.f64(&mut gap);
                if !ss.fail() {
                    dp.gap = gap;
                }
                ss.f64(&mut width);
                if !ss.fail() {
                    dp.width = width;
                }
                if !dp.name.is_empty() {
                    self.diff_pairs.push(dp);
                }
            } else if let Some(last) = self.diff_pairs.last_mut() {
                match token.as_str() {
                    "POS" => ss.word(&mut last.positive_net),
                    "NEG" => ss.word(&mut last.negative_net),
                    "GAP" => ss.f64(&mut last.gap),
                    "WIDTH" | "TRACKWIDTH" => ss.f64(&mut last.width),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn parse_section_layerdefs(&mut self) {
        let mut brace_depth = 0;
        let mut current_layer_num = -1;
        let mut current_layer = LayerInfo::default();
        let mut in_layer_block = false;

        let parse_layer_type = |type_str: &str| match type_str {
            "ROUTING" => PadsLayerFunction::Routing,
            "PLANE" => PadsLayerFunction::Plane,
            "MIXED" => PadsLayerFunction::Mixed,
            "UNASSIGNED" => PadsLayerFunction::Unassigned,
            "SOLDER_MASK" => PadsLayerFunction::SolderMask,
            "PASTE_MASK" => PadsLayerFunction::PasteMask,
            "SILK_SCREEN" => PadsLayerFunction::SilkScreen,
            "ASSEMBLY" => PadsLayerFunction::Assembly,
            "DOCUMENTATION" => PadsLayerFunction::Documentation,
            "DRILL" => PadsLayerFunction::Drill,
            _ => PadsLayerFunction::Unknown,
        };

        while let Some(line) = self.read_line() {
            if line.is_empty() {
                continue;
            }
            if line.starts_with('*') {
                self.push_back_line(line);
                break;
            }
            let mut iss = Iss::new(&line);
            let mut token = String::new();
            iss.word(&mut token);

            if token == "{" {
                brace_depth += 1;
                continue;
            }
            if token == "}" {
                brace_depth -= 1;
                if in_layer_block && brace_depth == 1 {
                    if current_layer_num >= 0 {
                        current_layer.number = current_layer_num;
                        current_layer.is_copper = matches!(current_layer.layer_type, PadsLayerFunction::Routing | PadsLayerFunction::Plane | PadsLayerFunction::Mixed);
                        current_layer.required = current_layer.is_copper;
                        self.layer_defs.insert(current_layer_num, current_layer.clone());
                    }
                    in_layer_block = false;
                    current_layer_num = -1;
                }
                if brace_depth <= 0 {
                    break;
                }
                continue;
            }

            if token == "LAYER" {
                let mut layer_num = -1;
                iss.i32(&mut layer_num);
                if !iss.fail() && layer_num >= 0 {
                    current_layer_num = layer_num;
                    current_layer = LayerInfo { number: layer_num, layer_type: PadsLayerFunction::Unknown, ..LayerInfo::default() };
                    in_layer_block = true;
                }
            } else if token == "LAYER_NAME" && in_layer_block {
                iss.ws();
                current_layer.name = iss.rest();
            } else if token == "LAYER_TYPE" && in_layer_block {
                let mut type_str = String::new();
                iss.word(&mut type_str);
                current_layer.layer_type = parse_layer_type(&type_str);
            } else if token == "LAYER_THICKNESS" && in_layer_block {
                iss.f64(&mut current_layer.layer_thickness);
            } else if token == "COPPER_THICKNESS" && in_layer_block {
                iss.f64(&mut current_layer.copper_thickness);
            } else if token == "DIELECTRIC" && in_layer_block {
                iss.f64(&mut current_layer.dielectric_constant);
            }
        }
    }
}
