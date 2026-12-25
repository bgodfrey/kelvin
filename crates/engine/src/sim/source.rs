// Port of KiCad 10.0.8 eeschema/sim/sim_model_source.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo};
use super::types::{DeviceType, Type};
use super::value::{self, ValueType};

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn rewrite_brace_expression(brace: &str) -> String {
    let s = brace.as_bytes();
    let mut result = String::new();
    let mut pos = 0;
    while pos < s.len() {
        let c = s[pos];
        let prev_is_word = pos > 0 && is_word_char(s[pos - 1]);
        let digit_start = c.is_ascii_digit();
        let dot_digit_start = c == b'.' && pos + 1 < s.len() && s[pos + 1].is_ascii_digit();
        if prev_is_word || (!digit_start && !dot_digit_start) {
            let len = utf8_len(c);
            result.push_str(&brace[pos..pos + len]);
            pos += len;
            continue;
        }
        let num_start = pos;
        while pos < s.len() && s[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos < s.len() && s[pos] == b'.' {
            pos += 1;
            while pos < s.len() && s[pos].is_ascii_digit() {
                pos += 1;
            }
        }
        if pos < s.len() && (s[pos] == b'e' || s[pos] == b'E') {
            let exp_start = pos;
            pos += 1;
            if pos < s.len() && (s[pos] == b'+' || s[pos] == b'-') {
                pos += 1;
            }
            let exp_digits = pos;
            while pos < s.len() && s[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos == exp_digits {
                pos = exp_start;
            }
        }
        if pos < s.len() && b"afpnumkKMGTPE".contains(&s[pos]) && (pos + 1 >= s.len() || !s[pos + 1].is_ascii_alphabetic()) {
            pos += 1;
        }
        result.push_str(&value::to_spice(&brace[num_start..pos]));
    }
    result
}

fn utf8_len(first: u8) -> usize {
    match first {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

fn format_pwl_values(input: &str) -> String {
    let s = input.as_bytes();
    let is_space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let mut result = String::new();
    let mut pos = 0;
    while pos < s.len() {
        while pos < s.len() && is_space(s[pos]) {
            pos += 1;
        }
        if pos >= s.len() {
            break;
        }
        let start = pos;
        let mut depth = 0;
        while pos < s.len() && (depth > 0 || !is_space(s[pos])) {
            if s[pos] == b'{' {
                depth += 1;
            } else if s[pos] == b'}' && depth > 0 {
                depth -= 1;
            }
            pos += 1;
        }
        let token = &input[start..pos];
        if token.starts_with('{') {
            result.push_str(&rewrite_brace_expression(token));
        } else {
            result.push_str(&value::to_spice(token));
        }
        result.push(' ');
    }
    result
}

fn param_value_string(generator: &SpiceGenerator, name: &str, default: &str) -> String {
    let result = generator.model.find_param(name).map_or(String::new(), |p| value::to_spice(&p.value));
    if result.is_empty() { default.to_string() } else { result }
}

pub fn item_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    use Type::*;
    let model = generator.model;
    let mut item = item.clone();
    let ac = model.find_param("ac").map_or(String::new(), |p| value::to_spice(&p.value));
    let dc = model.find_param("dc").map_or(String::new(), |p| value::to_spice(&p.value));
    let mut empty_line = true;
    item.model_name.clear();
    if !dc.is_empty() {
        empty_line = false;
        item.model_name.push_str(&format!("DC {dc} "));
    }
    let model_type = model.get_type();
    let function_name = model.get_spice_info().function_name;
    let value = |name: &str, default: &str| param_value_string(generator, name, default) + " ";
    if !function_name.is_empty() && model_type != V && model_type != I {
        let mut args = String::new();
        match model_type {
            VPwl | IPwl => args = format_pwl_values(&model.get_param(0).value),
            VWhitenoise | IWhitenoise => {
                args += &value("rms", "0");
                args += &value("dt", "0");
                args += "0 0 0 0 0 ";
            }
            VPinknoise | IPinknoise => {
                args += "0 ";
                args += &value("dt", "0");
                args += &value("slope", "0");
                args += &value("rms", "0");
                args += "0 0 0 ";
            }
            VBurstnoise | IBurstnoise => {
                args += "0 0 0 0 ";
                args += &value("ampl", "0");
                args += &value("tcapt", "0");
                args += &value("temit", "0");
            }
            VRanduniform | IRanduniform => {
                args += "1 ";
                args += &value("ts", "0");
                args += &value("td", "0");
                args += &value("range", "1");
                args += &value("offset", "0");
            }
            VRandgaussian | IRandgaussian => {
                args += "2 ";
                args += &value("ts", "0");
                args += &value("td", "0");
                args += &value("stddev", "1");
                args += &value("mean", "0");
            }
            VRandexp | IRandexp => {
                args += "3 ";
                args += &value("ts", "0");
                args += &value("td", "0");
                args += &value("mean", "1");
                args += &value("offset", "0");
            }
            VRandpoisson | IRandpoisson => {
                args += "4 ";
                args += &value("ts", "0");
                args += &value("td", "0");
                args += &value("lambda", "1");
                args += &value("offset", "0");
            }
            _ => {
                for ii in 0..model.get_param_count() {
                    let param = model.get_param(ii);
                    if !ac.is_empty() && (param.matches("ac") || param.matches("ph")) {
                        continue;
                    }
                    let arg = value::to_spice(&param.value);
                    if !arg.is_empty() {
                        args.push_str(&arg);
                        args.push(' ');
                    }
                }
                if matches!(model_type, VPulse | IPulse) {
                    let is_set = |name: &str| model.find_param(name).is_some_and(|p| !value::to_spice(&p.value).is_empty());
                    if !is_set("per") && !is_set("np") {
                        args.push_str("0 1 ");
                    }
                }
            }
        }
        empty_line = false;
        item.model_name.push_str(&format!("{function_name}( {args}) "));
    } else {
        match model_type {
            VVcl | IVcl => {
                item.model_name.push_str(&format!("{} ", param_value_string(generator, "gain", "1.0")));
                empty_line = false;
            }
            VCcl | ICcl => {
                item.model_name.push_str(&format!(
                    "{} {} ",
                    param_value_string(generator, "control", "V?"),
                    param_value_string(generator, "gain", "1.0")
                ));
                empty_line = false;
            }
            _ => {}
        }
    }
    if !ac.is_empty() {
        let ph = model.find_param("ph").map_or(String::new(), |p| value::to_spice(&p.value));
        empty_line = false;
        item.model_name.push_str(&format!("AC {ac} {ph} "));
    }
    let portnum = model.find_param("portnum").map_or(String::new(), |p| value::to_spice(&p.value));
    if !portnum.is_empty() {
        item.model_name.push_str(&format!("portnum {portnum} "));
        let z0 = model.find_param("z0").map_or(String::new(), |p| value::to_spice(&p.value));
        if !z0.is_empty() {
            item.model_name.push_str(&format!("z0 {z0} "));
        }
    }
    if empty_line {
        item.model_name = value::to_spice(&model.get_param(0).value);
    }
    generator.base_item_line(&item)
}

pub fn tuner_command(generator: &SpiceGenerator, item: &SpiceItem, value: f64) -> String {
    match generator.model.get_type() {
        Type::V | Type::I => format!("alter @{}={}", generator.item_name(item), value::format_g(value)),
        _ => String::new(),
    }
}

pub fn pin_names(device_type: DeviceType) -> Vec<&'static str> {
    match device_type {
        DeviceType::E | DeviceType::G => vec!["+", "-", "C+", "C-"],
        _ => vec!["+", "-"],
    }
}

struct Infos(Vec<ParamInfo>);

impl Infos {
    fn add(&mut self, name: &'static str, value_type: ValueType, unit: &'static str, default: &'static str, description: &'static str) {
        self.0.push(ParamInfo {
            name: name.into(),
            value_type,
            unit: unit.into(),
            category: Category::Principal,
            default_value: default.into(),
            description: description.into(),
            ..ParamInfo::default()
        });
    }

    fn float(&mut self, name: &'static str, unit: &'static str, default: &'static str, description: &'static str) {
        self.add(name, ValueType::Float, unit, default, description);
    }

    fn finish(mut self, unit: &'static str) -> Vec<Arc<ParamInfo>> {
        for (name, info_unit, description) in [("ac", unit, "AC magnitude"), ("ph", "°", "AC phase")] {
            self.0.push(ParamInfo {
                name: name.into(),
                unit: info_unit.into(),
                category: Category::Ac,
                default_value: "0".into(),
                description: description.into(),
                ..ParamInfo::default()
            });
        }
        if unit == "V" {
            for (name, value_type, info_unit, description) in
                [("portnum", ValueType::Int, "", "Port number"), ("z0", ValueType::Float, "Ohm", "Internal impedance")]
            {
                self.0.push(ParamInfo {
                    name: name.into(),
                    value_type,
                    unit: info_unit.into(),
                    category: Category::SParam,
                    description: description.into(),
                    ..ParamInfo::default()
                });
            }
        }
        self.0.into_iter().map(Arc::new).collect()
    }
}

fn controlled(gain_unit: &'static str, current_controlled: bool) -> Vec<Arc<ParamInfo>> {
    let mut infos = vec![ParamInfo { name: "gain".into(), id: 1, unit: gain_unit.into(), description: "Gain".into(), ..ParamInfo::default() }];
    if current_controlled {
        infos.push(ParamInfo {
            name: "control".into(),
            id: 2,
            value_type: ValueType::String,
            description: "Controlling voltage source".into(),
            ..ParamInfo::default()
        });
    }
    infos.into_iter().map(Arc::new).collect()
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    use Type::*;
    let unit = match type_device(model_type) {
        DeviceType::I => "A",
        _ => "V",
    };
    let mut p = Infos(Vec::new());
    match model_type {
        V | I => p.float("dc", unit, "0", "DC value"),
        VSin | ISin => {
            p.float("dc", unit, "", "DC offset");
            p.float("ampl", unit, "", "Amplitude");
            p.float("f", "Hz", "1/tstop", "Frequency");
            p.float("td", "s", "0", "Delay");
            p.float("theta", "1/s", "0", "Damping factor");
            p.float("phase", "°", "0", "Phase");
        }
        VPulse | IPulse => {
            p.float("y1", unit, "", "Initial value");
            p.float("y2", unit, "", "Pulsed value");
            p.float("td", "s", "0", "Delay");
            p.float("tr", "s", "tstep", "Rise time");
            p.float("tf", "s", "tstep", "Fall time");
            p.float("tw", "s", "tstop", "Pulse width");
            p.float("per", "s", "tstop", "Period");
            p.add("np", ValueType::Int, "", "", "Number of pulses");
        }
        VExp | IExp => {
            p.float("y1", unit, "", "Initial value");
            p.float("y2", unit, "", "Pulsed value");
            p.float("td1", "s", "0", "Rise delay time");
            p.float("tau1", "s", "tstep", "Rise time constant");
            p.float("td2", "s", "td1+tstep", "Fall delay time");
            p.float("tau2", "s", "tstep", "Fall time constant");
        }
        VAm | IAm => {
            p.float("vo", unit, "", "Overall offset");
            p.float("vmo", unit, "", "Modulation signal offset");
            p.float("vma", unit, "", "Modulation signal amplitude");
            p.float("fm", "Hz", "5/tstop", "Modulation signal frequency");
            p.float("fc", "Hz", "500/tstop", "Carrier signal frequency");
            p.float("td", "s", "0", "Overall delay");
            p.float("phasem", "°", "0", "Modulation signal phase");
            p.float("phasec", "°", "0", "Carrier signal phase");
        }
        VSffm | ISffm => {
            p.float("vo", unit, "", "DC offset");
            p.float("va", unit, "", "Amplitude");
            p.float("fm", "Hz", "5/tstop", "Modulating frequency");
            p.float("mdi", "", "", "Modulation index");
            p.float("fc", "Hz", "500/tstop", "Carrier frequency");
            p.float("phasem", "°", "0", "Modulating signal phase");
            p.float("phasec", "°", "0", "Carrier signal phase");
        }
        VVcl => return controlled("", false),
        VCcl => return controlled("ohm", true),
        IVcl => return controlled("S", false),
        ICcl => return controlled("", true),
        VPwl | IPwl => {
            let (units, description) = if unit == "V" { ("s,V", "Time-voltage points") } else { ("s,A", "Time-current points") };
            p.add("pwl", ValueType::String, units, "", description);
        }
        VWhitenoise | IWhitenoise => {
            p.float("rms", unit, "0", "White noise RMS amplitude");
            p.float("dt", "s", "0", "Time step");
        }
        VPinknoise | IPinknoise => {
            p.float("rms", "", "0", "1/f noise RMS amplitude");
            p.float("slope", "", "1", "1/f noise exponent");
            p.float("dt", "s", "0", "Time step");
        }
        VBurstnoise | IBurstnoise => {
            p.float("ampl", unit, "0", "Burst noise amplitude");
            p.float("tcapt", "s", "0", "Burst noise trap capture time");
            p.float("temit", "s", "0", "Burst noise trap emission time");
        }
        VRanduniform | IRanduniform => {
            p.float("ts", "s", "", "Individual voltage duration");
            p.float("td", "s", "0", "Delay");
            p.float("range", unit, "1", "Range");
            p.float("offset", unit, "0", "Offset");
        }
        VRandgaussian | IRandgaussian => {
            p.float("ts", "s", "", "Individual voltage duration");
            p.float("td", "s", "0", "Delay");
            p.float("stddev", unit, "1", "Standard deviation");
            p.float("mean", unit, "0", "Mean");
        }
        VRandexp | IRandexp => {
            p.float("ts", "s", "", "Individual voltage duration");
            p.float("td", "s", "0", "Delay");
            p.float("mean", unit, "1", "Mean");
            p.float("offset", unit, "0", "Offset");
        }
        VRandpoisson | IRandpoisson => {
            p.float("ts", "s", "", "Individual voltage duration");
            p.float("td", "s", "0", "Delay");
            p.float("lambda", unit, "1", "Lambda");
            p.float("offset", unit, "0", "Offset");
        }
        _ => return Vec::new(),
    }
    p.finish(unit)
}

fn type_device(model_type: Type) -> DeviceType {
    super::types::type_info(model_type).device_type
}
