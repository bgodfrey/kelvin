// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the file header, the line reader and the sections
// *PCB*, *PART*, *NET* and *VIA*.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use super::common::{bytes_to_text, parse_int};
use super::parser_decal::{read_finger, read_thermal, set_corner};
use super::parser_types::*;
use super::stream::{stoi, stoi_auto_base, Iss};
use crate::pcb::export::Severity;

pub type PadsLog = Vec<(String, Severity)>;

#[derive(Default)]
pub struct Parser {
    pub parameters: Parameters,
    pub parts: Vec<Part>,
    pub nets: Vec<Net>,
    pub routes: Vec<Route>,
    pub texts: Vec<Text>,
    pub lines: Vec<Line>,
    pub board_outlines: Vec<Polyline>,
    pub pours: Vec<Pour>,
    pub via_defs: BTreeMap<String, ViaDef>,
    pub decals: BTreeMap<String, PartDecal>,
    pub part_types: BTreeMap<String, PartType>,
    pub part_instance_attrs: BTreeMap<String, BTreeMap<String, String>>,
    pub reuse_blocks: BTreeMap<String, ReuseBlock>,
    pub clusters: Vec<Cluster>,
    pub test_points: Vec<TestPoint>,
    pub dimensions: Vec<Dimension>,
    pub design_rules: DesignRules,
    pub net_classes: Vec<NetClassDef>,
    pub diff_pairs: Vec<DiffPairDef>,
    pub keepouts: Vec<Keepout>,
    pub jumper_defs: Vec<JumperDef>,
    pub copper_shapes: Vec<CopperShape>,
    pub graphic_lines: Vec<GraphicLine>,
    pub layer_defs: BTreeMap<i32, LayerInfo>,
    pub file_header: FileHeader,
    pub is_basic_units: bool,
    pub has_font_lines: bool,
    pub log: PadsLog,
    text: Vec<String>,
    next_line: usize,
    pub(super) pushed_line: Option<String>,
}

pub(super) const INT_MIN: i32 = i32::MIN;

fn expand_shortcut_pattern(pattern: &str, log: &mut PadsLog) -> Vec<String> {
    const MAX_EXPANSION: i64 = 10000;
    let unexpanded = || vec![pattern.to_owned()];
    let Some((head, suffix)) = pattern.split_once('}') else { return unexpanded() };
    let Some((prefix, range)) = head.split_once('{') else { return unexpanded() };
    let Some((start, end)) = range.split_once('-') else { return unexpanded() };
    let (start, end) = (parse_int(start, INT_MIN), parse_int(end, INT_MIN));
    if start == INT_MIN || end == INT_MIN {
        return unexpanded();
    }
    if (i64::from(end) - i64::from(start)).abs() > MAX_EXPANSION {
        log.push((format!("PADS Import: shortcut range {{{start}-{end}}} exceeds limit, skipped"), Severity::Warning));
        return unexpanded();
    }
    (start..=end).map(|i| format!("{prefix}{i}{suffix}")).collect()
}

fn expand_shortcut_pin(token: &str) -> Vec<String> {
    let unexpanded = || vec![token.to_owned()];
    let mut names = vec![String::new()];
    let mut rest = token;
    while let Some((literal, after)) = rest.split_once('{') {
        names.iter_mut().for_each(|name| name.push_str(literal));
        let Some((range, after)) = after.split_once('}') else { return unexpanded() };
        rest = after;
        let Some((start, end)) = range.split_once('-') else {
            names.iter_mut().for_each(|name| name.push_str(range));
            continue;
        };
        let (start, end) = (parse_int(start, INT_MIN), parse_int(end, INT_MIN));
        if start == INT_MIN || end == INT_MIN {
            return unexpanded();
        }
        let numbers: Vec<i32> = if start <= end { (start..=end).collect() } else { (end..=start).rev().collect() };
        names = names.iter().flat_map(|name| numbers.iter().map(move |number| format!("{name}{number}"))).collect();
    }
    names.iter_mut().for_each(|name| name.push_str(rest));
    names
}

impl Parser {
    pub fn new() -> Parser {
        Parser::default()
    }

    pub fn parse(&mut self, bytes: &[u8]) -> Result<(), IoError> {
        self.text = bytes_to_text(bytes).split('\n').map(str::to_string).collect();
        if self.text.last().is_some_and(String::is_empty) {
            self.text.pop();
        }
        self.next_line = 0;
        self.pushed_line = None;
        let Some(line) = self.read_line() else { return Err(IoError::new("Empty file")) };

        self.is_basic_units = false;
        self.file_header.file_type = PadsFileType::Pcb;
        if line.len() > 2 && line.starts_with('*') && line.ends_with('*') {
            let header = &line[1..line.len() - 1];
            self.file_header.product = header.to_string();
            if header.contains("LIBRARY-LINE-ITEMS") || header.contains("LIBRARY-LINE") {
                self.file_header.file_type = PadsFileType::LibLine;
            } else if header.contains("LIBRARY-SCH-DECALS") {
                self.file_header.file_type = PadsFileType::LibSchDecal;
            } else if header.contains("LIBRARY-PCB-DECALS") || header.contains("LIBRARY-DECALS") {
                self.file_header.file_type = PadsFileType::LibPcbDecal;
            } else if header.contains("LIBRARY-PART-TYPES") {
                self.file_header.file_type = PadsFileType::LibPartType;
            }
            if let Some(v_pos) = header.rfind("-V") {
                self.file_header.version = header[v_pos + 1..].to_string();
            }
            self.parameters.units = UnitType::Mils;
        } else if line.len() > 2 && line.starts_with('!') {
            let close_pos = line[1..].find('!').map_or(line.len(), |at| at + 1);
            let header = &line[1..close_pos];
            let parts: Vec<&str> = header.split('-').collect();
            let (named, options) = match parts[..] {
                [_, product, version, units, ref options @ ..] => (Some((product, version, Some(units))), options),
                [product, version, ref units @ ..] => (Some((product, version, units.first().copied())), &[][..]),
                _ => (None, &[][..]),
            };
            if let Some((product, version, units)) = named {
                product.clone_into(&mut self.file_header.product);
                version.clone_into(&mut self.file_header.version);
                units.unwrap_or_default().clone_into(&mut self.file_header.units);
            }
            let mut options = options.iter().copied();
            options.next().unwrap_or_default().clone_into(&mut self.file_header.mode);
            options.next().unwrap_or_default().clone_into(&mut self.file_header.encoding);
            match self.file_header.units.as_str() {
                "BASIC" => self.is_basic_units = true,
                "MILS" | "MIL" => self.parameters.units = UnitType::Mils,
                "MM" | "METRIC" => self.parameters.units = UnitType::Metric,
                "INCH" | "INCHES" => self.parameters.units = UnitType::Inches,
                _ => {}
            }
        } else if line.contains("BASIC") {
            self.is_basic_units = true;
        }

        let major_version = self.parse_major_version();
        self.has_font_lines = major_version == 0 || major_version >= 9;

        while let Some(line) = self.read_line() {
            if line.is_empty() {
                continue;
            }
            if line.starts_with("*PCB*") {
                self.parse_section_pcb();
            } else if line.starts_with("*PART*") {
                self.parse_section_parts();
            } else if line.starts_with("*NET*") {
                self.parse_section_nets();
            } else if line.starts_with("*ROUTE*") {
                self.parse_section_routes();
            } else if line.starts_with("*TEXT*") {
                self.parse_section_text();
            } else if line.starts_with("*BOARD*") {
                self.parse_section_board();
            } else if line.starts_with("*LINES*") {
                self.parse_section_lines();
            } else if line.starts_with("*VIA*") {
                self.parse_section_via();
            } else if line.starts_with("*POUR*") {
                self.parse_section_pour();
            } else if line.starts_with("*PARTDECAL*") {
                self.parse_section_partdecal();
            } else if line.starts_with("*PARTTYPE*") {
                self.parse_section_parttype();
            } else if line.starts_with("*REUSE*") {
                self.parse_section_reuse();
            } else if line.starts_with("*CLUSTER*") {
                self.parse_section_cluster();
            } else if line.starts_with("*JUMPER*") {
                self.parse_section_jumper();
            } else if line.starts_with("*TESTPOINT*") {
                self.parse_section_testpoint();
            } else if line.starts_with("*NETCLASS*") || line.starts_with("*NETDEF*") {
                self.parse_section_netclass();
            } else if line.starts_with("*DIFFPAIR*") || line.starts_with("*DIFFPAIRS*") {
                self.parse_section_diffpair();
            } else if line.starts_with("LAYER MILS") || line.starts_with("LAYER METRIC") {
                self.parse_section_layerdefs();
            } else if line.starts_with("*MISC*") {
                self.parse_section_misc();
            }
        }
        Ok(())
    }

    pub(super) fn read_line(&mut self) -> Option<String> {
        if let Some(line) = self.pushed_line.take() {
            return Some(line);
        }
        while self.next_line < self.text.len() {
            let line = self.text[self.next_line].trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n')).to_string();
            self.next_line += 1;
            if line.is_empty() || line.starts_with("*REMARK*") {
                continue;
            }
            return Some(line);
        }
        None
    }

    pub(super) fn read_data_line(&mut self) -> Option<String> {
        let line = self.read_line()?;
        if line.starts_with('*') {
            self.push_back_line(line);
            return None;
        }
        Some(line)
    }

    pub(super) fn push_back_line(&mut self, line: String) {
        self.pushed_line = Some(line);
    }

    fn parse_major_version(&self) -> i32 {
        let version = &self.file_header.version;
        let start = usize::from(version.starts_with(['V', 'v']));
        let major = match version[start..].find('.') {
            Some(dot) => &version[start..start + dot],
            None => &version[start..],
        };
        stoi(major).map_or(0, |(value, _)| value)
    }

    fn parse_section_pcb(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            match iss.next_word() {
                "UNITS" => match iss.next_word() {
                    "0" => self.parameters.units = UnitType::Mils,
                    "1" => self.parameters.units = UnitType::Metric,
                    "2" => self.parameters.units = UnitType::Inches,
                    _ => {}
                },
                "USERGRID" => iss.f64(&mut self.parameters.user_grid),
                "MAXIMUMLAYER" => {
                    self.parameters.layer_count_text = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
                    iss.i32(&mut self.parameters.layer_count);
                }
                "ORIGIN" => {
                    iss.f64(&mut self.parameters.origin.x);
                    iss.f64(&mut self.parameters.origin.y);
                }
                "THERLINEWID" => iss.f64(&mut self.parameters.thermal_line_width),
                "THERSMDWID" => iss.f64(&mut self.parameters.thermal_smd_width),
                "THERFLAGS" => {
                    let flags = iss.next_word();
                    self.parameters.thermal_flags = stoi_auto_base(flags).map_or(0, |(value, _)| value);
                }
                "DRLOVERSIZE" => iss.f64(&mut self.parameters.drill_oversize),
                "VIAPSHVIA" => iss.word(&mut self.parameters.default_signal_via),
                "STMINCLEAR" => iss.f64(&mut self.parameters.thermal_min_clearance),
                "STMINSPOKES" => iss.i32(&mut self.parameters.thermal_min_spokes),
                "MINCLEAR" => iss.f64(&mut self.design_rules.min_clearance),
                "DEFAULTCLEAR" => iss.f64(&mut self.design_rules.default_clearance),
                "MINTRACKWID" => iss.f64(&mut self.design_rules.min_track_width),
                "DEFAULTTRACKWID" => iss.f64(&mut self.design_rules.default_track_width),
                "MINVIASIZE" => iss.f64(&mut self.design_rules.min_via_size),
                "DEFAULTVIASIZE" => iss.f64(&mut self.design_rules.default_via_size),
                "MINVIADRILL" => iss.f64(&mut self.design_rules.min_via_drill),
                "DEFAULTVIADRILL" => iss.f64(&mut self.design_rules.default_via_drill),
                "HOLEHOLE" => iss.f64(&mut self.design_rules.hole_to_hole),
                "SILKCLEAR" => iss.f64(&mut self.design_rules.silk_clearance),
                "MASKCLEAR" => iss.f64(&mut self.design_rules.mask_clearance),
                _ => {}
            }
        }
    }

    fn parse_section_parts(&mut self) {
        while let Some(line) = self.read_data_line() {
            if line.starts_with('}') || line.starts_with('{') {
                continue;
            }

            let mut iss = Iss::new(&line);
            let mut part = Part::default();
            let mut name_token = String::new();
            let mut parttype_string = String::new();
            iss.word(&mut name_token);
            iss.word(&mut parttype_string);
            iss.f64(&mut part.location.x);
            iss.f64(&mut part.location.y);
            iss.f64(&mut part.rotation);
            if iss.fail() {
                continue;
            }

            let expanded_names = expand_shortcut_pattern(&name_token, &mut self.log);
            let is_shortcut = expanded_names.len() > 1;
            part.name = expanded_names[0].clone();

            if let Some(at_pos) = parttype_string.find('@') {
                part.part_type = parttype_string[..at_pos].to_string();
                part.decal = parttype_string[at_pos + 1..].to_string();
                part.explicit_decal = true;
            } else {
                let mut decals = parttype_string.split(':').map(str::to_owned);
                part.decal = decals.next().unwrap_or_default();
                part.alternate_decals.extend(decals);
            }

            let tokens: Vec<&str> = std::iter::from_fn(|| iss.try_word()).collect();
            part.glued |= tokens.contains(&"G");
            part.bottom_layer |= tokens.iter().any(|&token| token == "M");
            if let Some(alt) = tokens.get(2).map(|token| parse_int(token, -1)).filter(|&alt| alt >= 0) {
                part.alt_decal_index = alt;
            }
            let labels = tokens.last().map_or(0, |token| stoi(token).filter(|&(_, end)| end == token.len()).map_or(0, |(value, _)| value));

            if let Some(next) = self.read_line() {
                if next.starts_with(".REUSE.") {
                    let mut riss = Iss::new(&next);
                    riss.next_word();
                    riss.word(&mut part.reuse_instance);
                    riss.word(&mut part.reuse_part);
                } else {
                    self.push_back_line(next);
                }
            }

            for _ in 0..labels {
                let Some(line) = self.read_line() else { break };
                let mut attr = Attribute::parse(&line, &["M"]);
                if self.has_font_lines {
                    let Some(font_line) = self.read_line() else { break };
                    attr.font_info = font_line;
                }
                let Some(name_line) = self.read_line() else { break };
                attr.name = name_line;
                part.attributes.push(attr);
            }

            self.parts.push(part.clone());
            if is_shortcut {
                for name in &expanded_names[1..] {
                    let mut additional_part = part.clone();
                    additional_part.name = name.clone();
                    self.parts.push(additional_part);
                }
            }
        }
    }

    fn parse_section_nets(&mut self) {
        let first_net = self.nets.len();
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let mut token = iss.next_word();
            if token == "SIGNAL" {
                self.nets.push(Net { name: iss.next_word().to_owned(), ..Net::default() });
                let Some(first) = iss.try_word() else { continue };
                token = first;
            }
            let Some(net) = self.nets[first_net..].last_mut() else { continue };
            loop {
                if token == ".REUSE." {
                    let instance = iss.next_word();
                    if let Some(signal) = iss.try_word()
                        && let Some(pin) = net.pins.last_mut()
                    {
                        instance.clone_into(&mut pin.reuse_instance);
                        signal.clone_into(&mut pin.reuse_signal);
                    }
                } else {
                    net.pins.extend(expand_shortcut_pin(token).iter().filter_map(|pin| pin.split_once('.')).map(|(ref_des, pin_name)| NetPin {
                        ref_des: ref_des.to_owned(),
                        pin_name: pin_name.to_owned(),
                        ..NetPin::default()
                    }));
                }
                let Some(next) = iss.try_word() else { break };
                token = next;
            }
        }
    }

    fn parse_section_via(&mut self) {
        while let Some(line) = self.read_data_line() {
            let mut iss = Iss::new(&line);
            let mut name = String::new();
            let mut drill = 0.0;
            let mut stacklines = 0;
            iss.word(&mut name);
            iss.f64(&mut drill);
            iss.i32(&mut stacklines);
            if iss.fail() {
                continue;
            }

            let mut def = ViaDef { name: name.clone(), drill, ..ViaDef::default() };
            let (mut drill_start_val, mut drill_end_val) = (0, 0);
            iss.i32(&mut drill_start_val);
            iss.i32(&mut drill_end_val);
            if !iss.fail() {
                def.drill_start = drill_start_val;
                def.drill_end = drill_end_val;
            }

            let mut min_layer = i32::MAX;
            let mut max_layer = i32::MIN;
            for _ in 0..stacklines {
                let Some(line) = self.read_line() else { break };
                let mut iss2 = Iss::new(&line);
                let mut level = 0;
                let mut size = 0.0;
                let mut shape = String::new();
                iss2.i32(&mut level);
                iss2.f64(&mut size);
                iss2.word(&mut shape);
                if iss2.fail() {
                    continue;
                }
                let mut layer_data = PadStackLayer { layer: level, shape: shape.clone(), size_a: size, plated: true, ..PadStackLayer::default() };
                match shape.as_str() {
                    "R" | "S" => {
                        let mut corner = 0.0;
                        if shape == "S" {
                            iss2.f64(&mut corner);
                            if !iss2.fail() {
                                set_corner(&mut layer_data, corner);
                            }
                        }
                    }
                    "RA" | "SA" => {}
                    "A" => {
                        let mut intd = 0.0;
                        iss2.f64(&mut intd);
                        if !iss2.fail() {
                            layer_data.inner_diameter = intd;
                        }
                    }
                    "OF" | "RF" => {
                        read_finger(&mut iss2, &mut layer_data);
                    }
                    "RT" | "ST" => {
                        read_thermal(&mut iss2, &mut layer_data);
                    }
                    "O" | "OC" => {}
                    "RC" => {
                        if read_finger(&mut iss2, &mut layer_data) {
                            let mut corner = 0.0;
                            iss2.f64(&mut corner);
                            if !iss2.fail() {
                                set_corner(&mut layer_data, corner);
                            }
                        }
                    }
                    _ => {}
                }
                def.stack.push(layer_data);

                let effective_layer = match level {
                    -2 => 1,
                    -1 => self.parameters.layer_count,
                    _ => level,
                };
                if effective_layer >= 1 && effective_layer <= self.parameters.layer_count {
                    if size > def.size {
                        def.size = size;
                    }
                    min_layer = min_layer.min(effective_layer);
                    max_layer = max_layer.max(effective_layer);
                }
                if level == 25 {
                    def.has_mask_front = true;
                } else if level == 28 {
                    def.has_mask_back = true;
                }
            }

            if min_layer <= max_layer {
                def.start_layer = min_layer;
                def.end_layer = max_layer;
                let layer_count = self.parameters.layer_count;
                let starts_at_surface = min_layer == 1 || max_layer == layer_count;
                let ends_at_surface = max_layer == layer_count || min_layer == 1;
                let is_full_span = min_layer == 1 && max_layer == layer_count;
                let span = max_layer - min_layer;
                def.via_type = if is_full_span {
                    ViaType::Through
                } else if span == 1 && (min_layer == 1 || max_layer == layer_count) {
                    ViaType::Microvia
                } else if starts_at_surface || ends_at_surface {
                    ViaType::Blind
                } else {
                    ViaType::Buried
                };
            }
            self.via_defs.insert(name, def);
        }

        if self.parameters.default_signal_via.is_empty() && let Some(first) = self.via_defs.keys().next() {
            self.parameters.default_signal_via = first.clone();
        }
    }
}
