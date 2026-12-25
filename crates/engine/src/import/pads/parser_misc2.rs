// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pads_parser.cpp: the section *MISC*, the design rule sentinels and
// `GetLayerInfos`.

use super::parser::Parser;
use super::parser_misc::name_and_value;
use super::parser_types::*;
use super::stream::Iss;

impl Parser {
    pub(super) fn parse_section_misc(&mut self) {
        let mut brace_depth = 0;
        let mut in_dif_pair = false;
        let mut in_net_class_data = false;
        let mut in_net_class = false;
        let mut in_rule_set = false;
        let mut in_rule_set_for = false;
        let mut in_clearance_rule = false;
        let mut net_class_data_depth = -1;
        let mut net_class_depth = -1;
        let mut rule_set_depth = -1;
        let mut clearance_rule_depth = -1;
        let mut found_default_rules = false;
        let mut is_default_rule_set = false;
        let mut rule_set_net_class = String::new();
        let mut current_diff_pair = DiffPairDef::default();
        let mut current_net_class = NetClassDef::default();

        while let Some(mut line) = self.read_line() {
            if line.is_empty() {
                continue;
            }

            if line.starts_with('*') && brace_depth == 0 {
                self.push_back_line(line);
                break;
            }

            for c in line.bytes() {
                if c == b'{' {
                    brace_depth += 1;
                } else if c == b'}' {
                    brace_depth -= 1;

                    if brace_depth == 0 && in_dif_pair {
                        if !current_diff_pair.name.is_empty() {
                            self.diff_pairs.push(current_diff_pair.clone());
                        }
                        in_dif_pair = false;
                        current_diff_pair = DiffPairDef::default();
                    }

                    if in_net_class && brace_depth <= net_class_depth {
                        if !current_net_class.name.is_empty() {
                            self.net_classes.push(current_net_class.clone());
                        }
                        in_net_class = false;
                        current_net_class = NetClassDef::default();
                    }

                    if in_net_class_data && brace_depth <= net_class_data_depth {
                        in_net_class_data = false;
                    }

                    if in_clearance_rule && brace_depth < clearance_rule_depth {
                        in_clearance_rule = false;

                        if is_default_rule_set {
                            if self.design_rules.default_clearance == f64::MAX {
                                self.design_rules.default_clearance = DesignRules::default().default_clearance;
                            }

                            self.design_rules.min_clearance = self.design_rules.default_clearance;

                            if self.design_rules.copper_edge_clearance == f64::MAX {
                                self.design_rules.copper_edge_clearance = self.design_rules.default_clearance;
                            }

                            found_default_rules = true;
                        }
                    }

                    if in_rule_set_for && brace_depth < rule_set_depth + 1 {
                        in_rule_set_for = false;
                    }

                    if in_rule_set && brace_depth < rule_set_depth {
                        in_rule_set = false;
                        is_default_rule_set = false;
                        rule_set_net_class.clear();
                    }
                }
            }

            let mut iss = Iss::new(&line);
            let mut token = String::new();
            iss.word(&mut token);

            if token == "LAYER" {
                let mut second_token = String::new();
                iss.word(&mut second_token);

                if second_token == "DATA" {
                    self.parse_section_layerdefs();
                    continue;
                }
            }

            if token == "NET_CLASS" {
                let mut second_token = String::new();
                iss.word(&mut second_token);

                if second_token == "DATA" {
                    in_net_class_data = true;
                    net_class_data_depth = brace_depth;
                } else if in_net_class_data && !second_token.is_empty() {
                    if in_net_class && !current_net_class.name.is_empty() {
                        self.net_classes.push(current_net_class.clone());
                    }
                    current_net_class = NetClassDef { name: second_token, ..NetClassDef::default() };
                    in_net_class = true;
                    net_class_depth = brace_depth;
                } else if in_rule_set_for && !second_token.is_empty() {
                    rule_set_net_class = second_token;
                }
            } else if in_net_class && token == "NET" {
                let mut net_name = String::new();
                iss.word(&mut net_name);

                if !net_name.is_empty() {
                    current_net_class.net_names.push(net_name);
                }
            } else if token == "RULE_SET" {
                let mut rule_num = String::new();
                iss.word(&mut rule_num);

                in_rule_set = true;
                rule_set_depth = brace_depth;
                rule_set_net_class.clear();
                is_default_rule_set = rule_num == "(1)" && !found_default_rules;
            } else if in_rule_set && !in_clearance_rule && token == "FOR" {
                in_rule_set_for = true;
            } else if in_rule_set && token == "CLEARANCE_RULE" {
                in_clearance_rule = true;
                clearance_rule_depth = brace_depth;

                if is_default_rule_set {
                    self.design_rules.default_clearance = f64::MAX;
                    self.design_rules.copper_edge_clearance = f64::MAX;
                }
            } else if in_clearance_rule {
                let mut val = 0.0;
                iss.f64(&mut val);

                if !iss.fail() && val > 0.0 {
                    if is_default_rule_set {
                        let rules = &mut self.design_rules;
                        if token == "MIN_TRACK_WIDTH" {
                            rules.min_track_width = val;
                        } else if token == "REC_TRACK_WIDTH" {
                            rules.default_track_width = val;
                        } else if token == "DRILL_TO_DRILL" {
                            rules.hole_to_hole = val;
                        } else if matches!(token.as_str(), "OUTLINE_TO_TRACK" | "OUTLINE_TO_VIA" | "OUTLINE_TO_PAD" | "OUTLINE_TO_COPPER" | "OUTLINE_TO_SMD") {
                            rules.copper_edge_clearance = rules.copper_edge_clearance.min(val);
                        } else if token.starts_with("SAME_NET_")
                            || token == "BODY_TO_BODY"
                            || token == "MAX_TRACK_WIDTH"
                            || token.starts_with("TEXT_TO_")
                            || token.starts_with("COPPER_TO_")
                        {
                        } else if token == "TRACK_TO_TRACK"
                            || token.starts_with("VIA_TO_")
                            || token.starts_with("PAD_TO_")
                            || token.starts_with("SMD_TO_")
                            || token.starts_with("DRILL_TO_")
                        {
                            rules.default_clearance = rules.default_clearance.min(val);
                        }
                    } else if !rule_set_net_class.is_empty() && let Some(nc) = self.net_classes.iter_mut().find(|nc| nc.name == rule_set_net_class) {
                        if token == "REC_TRACK_WIDTH" {
                            nc.track_width = val;
                        } else if token == "TRACK_TO_TRACK" {
                            nc.clearance = val;
                        }
                    }
                }
            } else if token == "DIF_PAIR" {
                if in_dif_pair && !current_diff_pair.name.is_empty() {
                    self.diff_pairs.push(current_diff_pair.clone());
                }

                current_diff_pair = DiffPairDef::default();
                iss.word(&mut current_diff_pair.name);
                in_dif_pair = true;
            } else if in_dif_pair {
                if token == "NET" {
                    let mut net_name = String::new();
                    iss.word(&mut net_name);

                    if current_diff_pair.positive_net.is_empty() {
                        current_diff_pair.positive_net = net_name;
                    } else if current_diff_pair.negative_net.is_empty() {
                        current_diff_pair.negative_net = net_name;
                    }
                } else if token == "GAP" {
                    iss.f64(&mut current_diff_pair.gap);
                } else if token == "WIDTH" {
                    iss.f64(&mut current_diff_pair.width);
                } else if token == "ASSOCIATED" {
                    let (mut keyword, mut net_name) = (String::new(), String::new());
                    iss.word(&mut keyword);
                    iss.word(&mut net_name);

                    if keyword == "NET" {
                        if current_diff_pair.positive_net.is_empty() {
                            current_diff_pair.positive_net = net_name;
                        } else if current_diff_pair.negative_net.is_empty() {
                            current_diff_pair.negative_net = net_name;
                        }
                    }
                }
            }

            if token == "PART" && !in_dif_pair && !in_net_class {
                let mut part_name = String::new();
                iss.word(&mut part_name);

                if !part_name.is_empty() {
                    let saved_depth = brace_depth;
                    self.part_instance_attrs.entry(part_name.clone()).or_default();

                    while let Some(attr_line) = self.read_line() {
                        line = attr_line;
                        if line.is_empty() {
                            continue;
                        }
                        if line.starts_with('}') {
                            break;
                        }
                        if line.starts_with('{') {
                            continue;
                        }
                        if line.starts_with('*') {
                            self.push_back_line(line);
                            self.clamp_design_rule_sentinels();
                            return;
                        }

                        let (attr_name, attr_value) = name_and_value(&line);

                        if !attr_name.is_empty() && !attr_value.is_empty() {
                            self.part_instance_attrs.get_mut(&part_name).expect("inserted above").insert(attr_name, attr_value);
                        }
                    }

                    brace_depth = saved_depth;
                }

                continue;
            }
        }

        self.clamp_design_rule_sentinels();
    }

    pub(super) fn clamp_design_rule_sentinels(&mut self) {
        let defaults = DesignRules::default();

        if self.design_rules.default_clearance == f64::MAX {
            self.design_rules.default_clearance = defaults.default_clearance;
        }

        if self.design_rules.copper_edge_clearance == f64::MAX {
            self.design_rules.copper_edge_clearance = defaults.copper_edge_clearance;
        }
    }

    pub fn get_layer_infos(&self) -> Vec<LayerInfo> {
        let mut layers = Vec::new();

        let mut layer_count = self.parameters.layer_count;

        if layer_count < 1 {
            layer_count = 2;
        }

        let is_copper_layer = |num: i32| num >= 1 && num <= layer_count;

        for i in 1..=layer_count {
            if let Some(parsed) = self.layer_defs.get(&i) {
                layers.push(parsed.clone());
            } else {
                let name = if i == 1 {
                    "Top".to_string()
                } else if i == layer_count {
                    "Bottom".to_string()
                } else {
                    format!("Inner {}", i - 1)
                };
                layers.push(LayerInfo { number: i, name, layer_type: PadsLayerFunction::Routing, is_copper: true, required: true, ..LayerInfo::default() });
            }
        }

        for (num, layer_def) in &self.layer_defs {
            if !is_copper_layer(*num) {
                layers.push(layer_def.clone());
            }
        }

        if self.layer_defs.is_empty() {
            let fallback = |number: i32, name: &str, layer_type: PadsLayerFunction| LayerInfo {
                number,
                name: name.to_string(),
                layer_type,
                is_copper: false,
                required: false,
                ..LayerInfo::default()
            };
            layers.push(fallback(21, "Assembly Top", PadsLayerFunction::Assembly));
            layers.push(fallback(22, "Assembly Bottom", PadsLayerFunction::Assembly));
            layers.push(fallback(25, "Solder Mask Top", PadsLayerFunction::SolderMask));
            layers.push(fallback(26, "Silkscreen Top", PadsLayerFunction::SilkScreen));
            layers.push(fallback(27, "Silkscreen Bottom", PadsLayerFunction::SilkScreen));
            layers.push(fallback(28, "Solder Mask Bottom", PadsLayerFunction::SolderMask));
            layers.push(fallback(29, "Paste Top", PadsLayerFunction::PasteMask));
            layers.push(fallback(30, "Paste Bottom", PadsLayerFunction::PasteMask));
        }

        layers
    }
}
