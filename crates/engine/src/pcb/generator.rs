// Port of KiCad 10.0.8 pcbnew/generators/pcb_tuning_pattern.cpp (GetProperties, SetProperties) and pcbnew/router/pns_meander.cpp (MEANDER_SETTINGS), with parseGENERATOR from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_GENERATOR* ) of pcb_io_kicad_sexpr.cpp.

use std::collections::{BTreeMap, HashMap};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{Lset, PcbLayerId, F_CU};
use super::lexer::{Lexer, Result, Tok};
use super::out::{quote, xy, Out};
use super::parser::Parser;
use super::polyline::LineChain;
use super::sort::stable_sort_by_less;
use super::units::{format_g, ki_round, mm_to_iu, IU_PER_MM};

pub const LENGTH_UNCONSTRAINED: i64 = 1_000_000 * 1_000_000;
pub const DEFAULT_LENGTH_TOLERANCE: i64 = 100_000;
pub const DELAY_UNCONSTRAINED: i64 = 1_000_000 * 1_000_000;
pub const DEFAULT_DELAY_TOLERANCE: i64 = 100_000;
pub const SKEW_UNCONSTRAINED: i32 = i32::MAX;

#[derive(Debug, Clone, PartialEq)]
pub struct Generator {
    pub uuid: Kiid,
    pub locked: bool,
    pub layer: PcbLayerId,
    pub name: String,
    pub members: Vec<Kiid>,
    pub update_order: i32,
    pub pattern: TuningPattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningMode {
    Single,
    DiffPair,
    DiffPairSkew,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeanderSide {
    Default,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningStatus {
    TooLong,
    TooShort,
    Tuned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinOptMax<T> {
    pub min: T,
    pub opt: T,
    pub max: T,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TuningPattern {
    pub origin: V2,
    pub end: V2,
    pub tuning_mode: TuningMode,
    pub initial_side: MeanderSide,
    pub status: TuningStatus,
    pub is_time_domain: bool,
    pub corner_radius_percent: i32,
    pub single_sided: bool,
    pub rounded: bool,
    pub max_amplitude: i32,
    pub min_amplitude: i32,
    pub spacing: i32,
    pub target_length: MinOptMax<i64>,
    pub target_delay: MinOptMax<i64>,
    pub target_skew: MinOptMax<i32>,
    pub target_skew_delay: MinOptMax<i32>,
    pub track_width: i32,
    pub diff_pair_gap: i32,
    pub tuning_length: i64,
    pub last_net_name: String,
    pub override_custom_rules: bool,
    pub base_line: Option<LineChain>,
    pub base_line_coupled: Option<LineChain>,
}

pub fn target(opt: i64, unconstrained: i64, tolerance: i64) -> MinOptMax<i64> {
    if opt == unconstrained {
        MinOptMax { min: 0, opt, max: opt }
    } else {
        MinOptMax { min: opt - tolerance, opt, max: opt + tolerance }
    }
}

pub fn skew_target(opt: i32) -> MinOptMax<i32> {
    if opt == SKEW_UNCONSTRAINED {
        MinOptMax { min: 0, opt, max: opt }
    } else {
        let tolerance = DEFAULT_LENGTH_TOLERANCE as i32;
        MinOptMax { min: opt.wrapping_sub(tolerance), opt, max: opt.wrapping_add(tolerance) }
    }
}

impl Default for TuningPattern {
    fn default() -> TuningPattern {
        TuningPattern {
            origin: V2::default(),
            end: V2 { x: mm_to_iu(10.0), y: 0 },
            tuning_mode: TuningMode::Single,
            initial_side: MeanderSide::Left,
            status: TuningStatus::Tuned,
            is_time_domain: false,
            corner_radius_percent: 80,
            single_sided: false,
            rounded: true,
            max_amplitude: 1_000_000,
            min_amplitude: 200_000,
            spacing: 600_000,
            target_length: target(LENGTH_UNCONSTRAINED, LENGTH_UNCONSTRAINED, DEFAULT_LENGTH_TOLERANCE),
            target_delay: target(DELAY_UNCONSTRAINED, DELAY_UNCONSTRAINED, DEFAULT_DELAY_TOLERANCE),
            target_skew: skew_target(0),
            target_skew_delay: skew_target(0),
            track_width: 0,
            diff_pair_gap: 0,
            tuning_length: 0,
            last_net_name: String::new(),
            override_custom_rules: false,
            base_line: None,
            base_line_coupled: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Property {
    Bool(bool),
    Number(f64),
    Text(String),
    Point(V2),
    Chain(LineChain),
}

struct Properties(BTreeMap<String, Property>);

impl Properties {
    fn text(&self, key: &str) -> Option<&str> {
        match self.0.get(key) {
            Some(Property::Text(value)) => Some(value),
            _ => None,
        }
    }

    fn bool_to(&self, key: &str, var: &mut bool) {
        if let Some(Property::Bool(value)) = self.0.get(key) {
            *var = *value;
        }
    }

    fn point_to(&self, key: &str, var: &mut V2) {
        if let Some(Property::Point(value)) = self.0.get(key) {
            *var = *value;
        }
    }

    fn chain(&self, key: &str) -> Option<LineChain> {
        match self.0.get(key) {
            Some(Property::Chain(value)) => Some(value.clone()),
            _ => None,
        }
    }

    fn iu(&self, key: &str) -> Option<f64> {
        match self.0.get(key) {
            Some(Property::Number(value)) => Some(value * IU_PER_MM),
            _ => None,
        }
    }

    fn iu_to_i32(&self, key: &str, var: &mut i32) -> bool {
        self.iu(key).map(|value| *var = value as i32).is_some()
    }

    fn iu_to_i64(&self, key: &str, var: &mut i64) -> bool {
        self.iu(key).map(|value| *var = value as i64).is_some()
    }
}

impl TuningPattern {
    fn from_properties(props: &Properties) -> TuningPattern {
        let mut pattern = TuningPattern::default();
        props.point_to("origin", &mut pattern.origin);
        pattern.tuning_mode = match props.text("tuning_mode").unwrap_or("") {
            "diff_pair" => TuningMode::DiffPair,
            "diff_pair_skew" => TuningMode::DiffPairSkew,
            _ => TuningMode::Single,
        };
        pattern.initial_side = match props.text("initial_side").unwrap_or("") {
            "left" => MeanderSide::Left,
            "right" => MeanderSide::Right,
            _ => MeanderSide::Default,
        };
        pattern.status = match props.text("last_status").unwrap_or("") {
            "too_long" => TuningStatus::TooLong,
            "too_short" => TuningStatus::TooShort,
            _ => TuningStatus::Tuned,
        };
        props.bool_to("is_time_domain", &mut pattern.is_time_domain);
        props.point_to("end", &mut pattern.end);
        if let Some(Property::Number(value)) = props.0.get("corner_radius_percent") {
            pattern.corner_radius_percent = ki_round(*value);
        }
        props.bool_to("single_sided", &mut pattern.single_sided);
        let mut rounded = false;
        props.bool_to("rounded", &mut rounded);
        pattern.rounded = rounded;

        let mut val: i64 = 0;
        props.iu_to_i64("target_length", &mut val);
        pattern.target_length = target(val, LENGTH_UNCONSTRAINED, DEFAULT_LENGTH_TOLERANCE);
        if props.iu_to_i64("target_length_min", &mut val) {
            pattern.target_length.min = val;
        }
        if props.iu_to_i64("target_length_max", &mut val) {
            pattern.target_length.max = val;
        }
        props.iu_to_i64("target_delay", &mut val);
        pattern.target_delay = target(val, DELAY_UNCONSTRAINED, DEFAULT_DELAY_TOLERANCE);
        if props.iu_to_i64("target_delay_min", &mut val) {
            pattern.target_delay.min = val;
        }
        if props.iu_to_i64("target_delay_max", &mut val) {
            pattern.target_delay.max = val;
        }

        let mut int_val: i32 = 0;
        props.iu_to_i32("target_skew", &mut int_val);
        pattern.target_skew = skew_target(int_val);
        if props.iu_to_i32("target_skew_min", &mut int_val) {
            pattern.target_skew.min = int_val;
        }
        if props.iu_to_i32("target_skew_max", &mut int_val) {
            pattern.target_skew.max = int_val;
        }

        props.iu_to_i32("max_amplitude", &mut pattern.max_amplitude);
        props.iu_to_i32("min_amplitude", &mut pattern.min_amplitude);
        props.iu_to_i32("min_spacing", &mut pattern.spacing);
        props.iu_to_i32("last_track_width", &mut pattern.track_width);
        props.iu_to_i32("last_diff_pair_gap", &mut pattern.diff_pair_gap);
        props.iu_to_i64("last_tuning_length", &mut pattern.tuning_length);
        props.bool_to("override_custom_rules", &mut pattern.override_custom_rules);
        if let Some(name) = props.text("last_netname") {
            pattern.last_net_name = name.to_string();
        }
        pattern.base_line = props.chain("base_line").or(pattern.base_line);
        pattern.base_line_coupled = props.chain("base_line_coupled").or(pattern.base_line_coupled);
        pattern
    }

    fn properties(&self) -> Vec<(&'static str, Property)> {
        let mm = |value: f64| Property::Number(value / IU_PER_MM);
        let text = |value: &str| Property::Text(value.to_string());
        let mut props = vec![
            ("origin", Property::Point(self.origin)),
            (
                "tuning_mode",
                text(match self.tuning_mode {
                    TuningMode::Single => "single",
                    TuningMode::DiffPair => "diff_pair",
                    TuningMode::DiffPairSkew => "diff_pair_skew",
                }),
            ),
            (
                "initial_side",
                text(match self.initial_side {
                    MeanderSide::Default => "default",
                    MeanderSide::Left => "left",
                    MeanderSide::Right => "right",
                }),
            ),
            (
                "last_status",
                text(match self.status {
                    TuningStatus::TooLong => "too_long",
                    TuningStatus::TooShort => "too_short",
                    TuningStatus::Tuned => "tuned",
                }),
            ),
            ("is_time_domain", Property::Bool(self.is_time_domain)),
            ("end", Property::Point(self.end)),
            ("corner_radius_percent", Property::Number(f64::from(self.corner_radius_percent))),
            ("single_sided", Property::Bool(self.single_sided)),
            ("rounded", Property::Bool(self.rounded)),
            ("max_amplitude", mm(f64::from(self.max_amplitude))),
            ("min_amplitude", mm(f64::from(self.min_amplitude))),
            ("min_spacing", mm(f64::from(self.spacing))),
            ("target_length_min", mm(self.target_length.min as f64)),
            ("target_length", mm(self.target_length.opt as f64)),
            ("target_length_max", mm(self.target_length.max as f64)),
            ("target_delay_min", mm(self.target_delay.min as f64)),
            ("target_delay", mm(self.target_delay.opt as f64)),
            ("target_delay_max", mm(self.target_delay.max as f64)),
            ("target_skew_min", mm(f64::from(self.target_skew.min))),
            ("target_skew", mm(f64::from(self.target_skew.opt))),
            ("target_skew_max", mm(f64::from(self.target_skew.max))),
            ("last_track_width", mm(f64::from(self.track_width))),
            ("last_diff_pair_gap", mm(f64::from(self.diff_pair_gap))),
            ("last_tuning_length", mm(self.tuning_length as f64)),
            ("last_netname", text(&self.last_net_name)),
            ("override_custom_rules", Property::Bool(self.override_custom_rules)),
        ];
        if let Some(chain) = &self.base_line {
            props.push(("base_line", Property::Chain(chain.clone())));
        }
        if let Some(chain) = &self.base_line_coupled {
            props.push(("base_line_coupled", Property::Chain(chain.clone())));
        }
        props.sort_by(|a, b| a.0.cmp(b.0));
        props
    }
}

impl Generator {
    pub fn layer_set(&self, items: &HashMap<Kiid, Lset>) -> Lset {
        self.members.iter().filter_map(|member| items.get(member)).fold(Lset::of(&[self.layer]), |set, layers| set.or(*layers))
    }
}

impl Parser<'_> {
    pub fn parse_generator(&mut self) -> Result<Option<Generator>> {
        self.need_left()?;
        self.next()?;
        if !self.is("uuid") && !self.is("id") {
            return Err(self.lx.expecting("uuid"));
        }
        let uuid = self.parse_uuid()?;
        let (mut generator_type, mut locked, mut layer, mut members) = (String::new(), false, F_CU, Vec::new());
        let mut props = BTreeMap::new();
        while self.next_list()? {
            let key = self.text();
            match key.as_str() {
                "type" => {
                    self.need_symbol()?;
                    generator_type = self.text();
                    self.need_right()?;
                }
                "name" => {
                    self.need_symbol()?;
                    self.need_right()?;
                }
                "locked" => {
                    self.next()?;
                    locked = self.is("yes");
                    self.need_right()?;
                }
                "layer" => layer = self.closing(Self::parse_board_item_layer)?,
                "members" => {
                    while self.next()? != Tok::Right {
                        members.push(self.cur_str_to_kiid());
                    }
                }
                _ => {
                    let value = self.parse_generator_property()?;
                    props.entry(key).or_insert(value);
                }
            }
        }
        if generator_type == "tuning_pattern" && members.is_empty() {
            return Ok(None);
        }
        if generator_type != "tuning_pattern" {
            return Err(self.lx.error(format!("Cannot create generated object of type '{generator_type}'")));
        }
        let pattern = TuningPattern::from_properties(&Properties(props));
        Ok(Some(Generator { uuid, locked, layer, name: "Tuning Pattern".to_string(), members, update_order: 0, pattern }))
    }

    fn need_symbol(&mut self) -> Result<()> {
        if !Lexer::is_symbol(self.next()?) {
            return Err(self.lx.expecting("a symbol"));
        }
        Ok(())
    }

    fn parse_generator_property(&mut self) -> Result<Property> {
        let tok = self.next()?;
        let value = match tok {
            Tok::String => Property::Text(self.text()),
            Tok::Number => Property::Number(self.lx.parse_double_cur()?),
            Tok::Left => {
                self.need_symbol()?;
                if self.is("xy") {
                    let point = self.closing(Self::parse_xy_values)?;
                    Property::Point(point)
                } else if self.is("pts") {
                    let mut chain = LineChain::default();
                    while self.next()? != Tok::Right {
                        self.parse_outline_points(&mut chain)?;
                    }
                    Property::Chain(chain)
                } else {
                    return Err(self.lx.expecting("xy or pts"));
                }
            }
            _ if self.is("yes") => Property::Bool(true),
            _ if self.is("no") => Property::Bool(false),
            _ => return Err(self.lx.expecting("a number, symbol, string or (")),
        };
        self.need_right()?;
        Ok(value)
    }
}

fn ptr_cmp_generators(a: &(&Generator, Lset), b: &(&Generator, Lset)) -> bool {
    if a.1 != b.1 {
        return a.1.seq().lt(b.1.seq());
    }
    a.0.uuid < b.0.uuid
}

impl Out<'_> {
    pub fn format_generators(&mut self, generators: &[Generator], items: &HashMap<Kiid, Lset>) {
        let mut sorted: Vec<(&Generator, Lset)> = generators.iter().map(|g| (g, g.layer_set(items))).collect();
        stable_sort_by_less(&mut sorted, &ptr_cmp_generators);
        for (generator, _) in sorted {
            self.format_generator(generator);
        }
    }

    fn format_generator(&mut self, generator: &Generator) {
        if generator.members.is_empty() {
            return;
        }
        self.print("(generated");
        self.format_uuid(&generator.uuid);
        self.print(&format!("(type tuning_pattern) (name {}) (layer {})", quote(&generator.name), quote(&generator.layer.name())));
        if generator.locked || self.group_locked.contains(&generator.uuid) {
            self.format_bool("locked", true);
        }
        for (key, value) in generator.pattern.properties() {
            match value {
                Property::Number(number) => self.print(&format!("({key} {})", format_g(number, 10))),
                Property::Bool(flag) => self.format_bool(key, flag),
                Property::Point(point) => self.print(&format!("({key} (xy {}))", xy(point))),
                Property::Chain(chain) => {
                    self.print(&format!("({key} "));
                    self.format_poly_pts(&chain, None);
                    self.print(")");
                }
                Property::Text(text) => self.print(&format!("({key} {})", quote(&text))),
            }
        }
        let mut ids: Vec<String> = generator.members.iter().map(Kiid::to_string).collect();
        ids.sort();
        self.print("(members");
        for id in &ids {
            self.print(&format!(" {}", quote(id)));
        }
        self.print("))");
    }
}
