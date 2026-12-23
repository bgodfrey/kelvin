// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_rules.cpp (PANEL_SETUP_RULES::onScintillaCharAdded) and common/scintilla_tricks.cpp (SCINTILLA_TRICKS::DoAutocomplete and the Ctrl+/ comment toggle).

use rune::TextEdit;

const DISALLOW_TOKENS: [&str; 11] = ["blind_via", "buried_via", "graphic", "hole", "micro_via", "pad", "text", "through_via", "track", "via", "zone"];

const CONSTRAINT_TYPE_TOKENS: [&str; 31] = [
    "annular_width",
    "assertion",
    "clearance",
    "connection_width",
    "courtyard_clearance",
    "diff_pair_gap",
    "diff_pair_uncoupled",
    "disallow",
    "edge_clearance",
    "length",
    "hole_clearance",
    "hole_size",
    "hole_to_hole",
    "min_resolved_spokes",
    "physical_clearance",
    "physical_hole_clearance",
    "silk_clearance",
    "skew",
    "solder_mask_expansion",
    "solder_paste_abs_margin",
    "solder_paste_rel_margin",
    "text_height",
    "text_thickness",
    "thermal_relief_gap",
    "thermal_spoke_width",
    "track_width",
    "track_angle",
    "track_segment_length",
    "via_count",
    "via_diameter",
    "zone_connection",
];

const CONSTRAINT_NAMES: [&str; 33] = [
    "annular_width",
    "assertion",
    "bridged_mask",
    "clearance",
    "connection_width",
    "courtyard_clearance",
    "creepage",
    "diff_pair_gap",
    "diff_pair_uncoupled",
    "disallow",
    "edge_clearance",
    "length",
    "hole_clearance",
    "hole_size",
    "hole_to_hole",
    "min_resolved_spokes",
    "physical_clearance",
    "physical_hole_clearance",
    "silk_clearance",
    "skew",
    "solder_mask_expansion",
    "solder_paste_abs_margin",
    "solder_paste_rel_margin",
    "text_height",
    "text_thickness",
    "thermal_relief_gap",
    "thermal_spoke_width",
    "track_width",
    "track_angle",
    "track_segment_length",
    "via_count",
    "via_diameter",
    "zone_connection",
];

const VALUE_LISTS: [(&str, &[&str]); 12] = [
    ("Type", &["Bitmap", "Dimension", "Footprint", "Graphic", "Group", "Leader", "Pad", "Target", "Text", "Text Box", "Track", "Via", "Zone"]),
    ("Via_Type", &["Through", "Blind", "Buried", "Micro"]),
    ("Pad_Type", &["Through-hole", "SMD", "Edge connector", "NPTH, mechanical"]),
    (
        "Pin_Type",
        &[
            "Input",
            "Output",
            "Bidirectional",
            "Tri-state",
            "Passive",
            "Free",
            "Unspecified",
            "Power input",
            "Power output",
            "Open collector",
            "Open emitter",
            "Unconnected",
        ],
    ),
    (
        "Fabrication_Property",
        &["None", "BGA pad", "Fiducial, global to board", "Fiducial, local to footprint", "Test point pad", "Heatsink pad", "Castellated pad"],
    ),
    ("Shape", &["Segment", "Rectangle", "Arc", "Circle", "Polygon", "Bezier"]),
    ("Pad_Shape", &["Circle", "Rectangle", "Oval", "Trapezoid", "Rounded rectangle", "Chamfered rectangle", "Custom"]),
    ("Pad_Connections", &["Inherited", "None", "Solid", "Thermal reliefs", "Thermal reliefs for PTH"]),
    ("Zone_Connection_Style", &["Inherited", "None", "Solid", "Thermal reliefs"]),
    ("Line_Style", &["Default", "Solid", "Dashed", "Dotted", "Dash-Dot", "Dash-Dot-Dot"]),
    ("Horizontal_Justification", &["Left", "Center", "Right"]),
    ("Vertical_Justification", &["Top", "Center", "Bottom"]),
];

#[derive(Debug, Default, Clone)]
pub struct Names {
    pub net_classes: Vec<String>,
    pub net_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub start: usize,
    pub items: Vec<String>,
    pub selected: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    OpenQuote,
    List(List),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    None,
    Str,
    SexprOpen,
    SexprToken,
    SexprString,
    StructRef,
}

fn is_disallow_token(token: &str) -> bool {
    DISALLOW_TOKENS.contains(&token)
}

fn is_constraint_type_token(token: &str) -> bool {
    CONSTRAINT_TYPE_TOKENS.contains(&token)
}

fn compares(last: &str, name: &str) -> bool {
    let Some(rest) = last.strip_prefix(name) else { return false };
    let rest = rest.trim_start();
    let Some(rest) = rest.strip_prefix(['!', '=']) else { return false };
    rest.strip_prefix('=').is_some_and(|rest| rest.trim_start().is_empty())
}

fn rule_start(text: &str, caret: usize) -> usize {
    let line_of_caret = text[..caret].matches('\n').count();
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    (1..=line_of_caret).rev().map(|line| starts[line]).find(|&start| text[start..].starts_with("(rule ")).unwrap_or(0)
}

fn list_of(partial: &str, caret: usize, tokens: Vec<String>) -> Outcome {
    let filter = partial.to_lowercase();
    let mut matched: Vec<String> = tokens.into_iter().filter(|token| !token.is_empty() && token.to_lowercase().contains(&filter)).collect();
    if matched.is_empty() {
        return Outcome::Nothing;
    }
    matched.sort_by_key(|token| token.to_lowercase());
    let selected = matched.iter().position(|token| token.to_lowercase().starts_with(&filter)).unwrap_or(0);
    Outcome::List(List { start: caret - partial.len(), items: matched, selected })
}

fn strings(tokens: &[&str]) -> Vec<String> {
    tokens.iter().map(|token| (*token).to_owned()).collect()
}

pub fn complete(text: &str, caret: usize, names: &Names) -> Outcome {
    let caret = caret.min(text.len());
    let start = rule_start(text, caret);
    let mut owned: Vec<String> = Vec::new();
    let mut partial = String::new();
    let mut last = String::new();
    let mut constraint_type = String::new();
    let mut context = Context::None;
    let mut expr_context = Context::None;

    let mut chars = text[start..caret].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if context == Context::Str {
            if c == '"' {
                context = Context::None;
            } else if expr_context == Context::Str {
                if c == '\'' {
                    expr_context = Context::None;
                } else {
                    partial.push(c);
                }
            } else if c == '\'' {
                last = std::mem::take(&mut partial);
                expr_context = Context::Str;
            } else if c == '.' {
                partial.clear();
                expr_context = Context::StructRef;
            } else {
                partial.push(c);
            }
        } else if c == '"' {
            last = std::mem::take(&mut partial);
            context = Context::Str;
        } else if c == '(' {
            if context == Context::SexprOpen && !partial.is_empty() {
                owned.push(partial.clone());
            }
            partial.clear();
            context = Context::SexprOpen;
        } else if c == ')' {
            while owned.last().is_some_and(|top| matches!(top.as_str(), "assertion" | "disallow" | "min_resolved_spokes" | "zone_connection") || is_disallow_token(top)) {
                owned.pop();
            }
            if let Some(top) = owned.last() {
                if partial == "within_diff_pairs" {
                    partial.clear();
                } else {
                    if top == "constraint" {
                        constraint_type.clear();
                    }
                    owned.pop();
                }
            }
            context = Context::None;
        } else if c == ' ' {
            if context == Context::SexprOpen && !partial.is_empty() {
                owned.push(partial.clone());
                context = match partial.as_str() {
                    "constraint" | "layer" | "severity" => Context::SexprToken,
                    "rule" | "condition" => Context::SexprString,
                    _ => Context::None,
                };
                partial.clear();
                continue;
            } else if partial == "disallow" || is_disallow_token(&partial) || partial == "min_resolved_spokes" || partial == "zone_connection" {
                owned.push(partial.clone());
                partial.clear();
                context = Context::SexprToken;
                continue;
            } else if partial == "assertion" {
                owned.push(partial.clone());
                partial.clear();
                context = Context::SexprString;
                continue;
            } else if is_constraint_type_token(&partial) {
                constraint_type = partial.clone();
            }
            context = Context::None;
        } else {
            partial.push(c);
        }
    }
    let top = owned.last().map(String::as_str);

    let tokens: Vec<String> = match context {
        Context::SexprOpen => match top {
            None => strings(&["rule", "version"]),
            Some("rule") => strings(&["condition", "constraint", "layer", "severity"]),
            Some("constraint") if constraint_type == "skew" => strings(&["max", "min", "opt", "within_diff_pairs"]),
            Some("constraint") => strings(&["max", "min", "opt"]),
            _ => Vec::new(),
        },
        Context::SexprToken => match top {
            Some("constraint") => strings(&CONSTRAINT_NAMES),
            Some(top) if top == "disallow" || is_disallow_token(top) => {
                strings(&["blind_via", "buried_via", "footprint", "graphic", "hole", "micro_via", "pad", "text", "through_via", "track", "via", "zone"])
            }
            Some("zone_connection") => strings(&["none", "solid", "thermal_reliefs"]),
            Some("min_resolved_spokes") => strings(&["0", "1", "2", "3", "4"]),
            Some("layer") => strings(&["inner", "outer", "\"x\""]),
            Some("severity") => strings(&["warning", "error", "ignore", "exclusion"]),
            _ => Vec::new(),
        },
        Context::SexprString if matches!(top, Some("condition" | "assertion")) => return Outcome::OpenQuote,
        Context::Str if matches!(top, Some("condition" | "assertion")) => match expr_context {
            Context::StructRef => {
                let mut tokens: Vec<String> = kelvin_engine::properties::rules_editor_names().into_iter().collect();
                tokens.extend(kelvin_engine::pcb::expr::functions::SIGNATURES.iter().filter(|signature| !signature.contains("DEPRECATED")).map(|signature| (*signature).to_owned()));
                tokens
            }
            Context::Str if compares(&last, "NetClass") => names.net_classes.clone(),
            Context::Str if compares(&last, "NetName") => names.net_names.clone(),
            Context::Str => VALUE_LISTS.iter().find(|(name, _)| compares(&last, name)).map(|(_, values)| strings(values)).unwrap_or_default(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    if tokens.is_empty() { Outcome::Nothing } else { list_of(&partial, caret, tokens) }
}

fn first_non_whitespace(line: &str) -> char {
    line.chars().find(|c| !matches!(c, ' ' | '\t')).unwrap_or('\r')
}

pub fn toggle_comment(edit: &mut TextEdit) {
    let (from, to) = edit.range();
    let first = edit.line_of_byte(from);
    let last = edit.line_of_byte(to);
    let block_start = edit.line_range(first).start;
    let block_end = (edit.line_range(last).end + 1).min(edit.text.len());
    let comment = first_non_whitespace(&edit.text[edit.line_range(first)]) != '#';
    let mut changed = String::new();
    for line in edit.text[block_start..block_end].split_inclusive('\n') {
        if comment {
            changed.push('#');
            changed.push_str(line);
        } else if first_non_whitespace(line) == '#' {
            let at = line.find('#').unwrap_or(0);
            changed.push_str(&line[..at]);
            changed.push_str(&line[at + 1..]);
        } else {
            changed.push_str(line);
        }
    }
    edit.set_selection(block_start, block_end);
    edit.insert(&changed);
    edit.set_selection(block_start, block_start + changed.len());
}

pub fn accept(edit: &mut TextEdit, list: &List) {
    let caret = edit.range().1;
    edit.set_selection(list.start, caret);
    edit.insert(&list.items[list.selected]);
}
