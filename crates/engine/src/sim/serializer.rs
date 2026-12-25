// Port of KiCad 10.0.8 eeschema/sim/sim_model_serializer.cpp with its grammar from sim_model_serializer.h.

use crate::io_error::IoError;
use super::model::{Category, Param, SimModel};
use super::peg::{Matched, Node, Peg};
use super::value::{Notation, ValueType, match_number};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    Param,
    FlagParam,
    QuotedStringContent,
    UnquotedString,
    PinAssignment,
    PinSymbolPinNumber,
    PinName,
    Number,
}

type P<'a> = Peg<'a, Rule>;

fn sep(p: &mut P) -> Matched {
    p.plus(|p| p.space())
}

fn plus_not_sep(p: &mut P, mut each: impl FnMut(&mut P) -> Matched) -> Matched {
    p.plus(|p| p.attempt(|p| Ok(p.not_at(sep)? && each(p)?)))
}

fn pin_assignment(p: &mut P) -> Matched {
    p.node(Rule::PinAssignment, |p| {
        Ok(p.node(Rule::PinSymbolPinNumber, |p| plus_not_sep(p, |p| p.not_one(b"=")))?
            && p.one(b"=")?
            && p.node(Rule::PinName, |p| plus_not_sep(p, |p| p.any()))?)
    })
}

fn pin_sequence_grammar(p: &mut P) -> Matched {
    p.opt(sep)?;
    p.opt(|p| p.list(pin_assignment, sep))?;
    p.opt(sep)?;
    p.must(|p| p.eof(), "expected end of string")
}

fn flag_param(p: &mut P) -> Matched {
    p.node(Rule::FlagParam, |p| {
        for word in ["off", "thermal", "xpart"] {
            if p.attempt(|p| Ok(p.istring(word)? && p.not_at(|p| p.alnum())?))? {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

fn quoted_string(p: &mut P) -> Matched {
    p.attempt(|p| {
        Ok(p.one(b"\"")?
            && p.node(Rule::QuotedStringContent, |p| {
                p.star(|p| {
                    if p.attempt(|p| Ok(p.one(b"\\")? && p.one(b"\"\\")?))? {
                        return Ok(true);
                    }
                    p.not_one(b"\"")
                })
            })?
            && p.one(b"\"")?)
    })
}

fn field_param_value_pair(p: &mut P) -> Matched {
    if p.attempt(flag_param)? {
        return Ok(true);
    }
    if !p.attempt(|p| p.node(Rule::Param, |p| p.identifier()))? {
        return Ok(false);
    }
    p.opt(sep)?;
    p.must(|p| p.one(b"="), "expected '='")?;
    p.opt(sep)?;
    p.must(
        |p| {
            if quoted_string(p)? {
                return Ok(true);
            }
            p.node(Rule::UnquotedString, |p| plus_not_sep(p, |p| p.any()))
        },
        "expected quoted or unquoted string",
    )
}

fn field_param_value_pairs_grammar(p: &mut P) -> Matched {
    p.opt(sep)?;
    p.opt(|p| p.list(field_param_value_pair, sep))?;
    p.opt(sep)?;
    p.must(|p| p.eof(), "expected end of string")
}

fn field_infer_value_grammar(p: &mut P) -> Matched {
    p.opt(sep)?;
    p.must(
        |p| {
            if p.one(b"RCLVI")? {
                return Ok(true);
            }
            let start = p.pos;
            let end = match_number(p.input, start, ValueType::Float, Notation::Si).end;
            p.node(Rule::Number, |p| {
                p.pos = end;
                Ok(true)
            })?;
            Ok(true)
        },
        "expected 'R', 'C', 'L', 'V', 'I' or a number",
    )?;
    p.opt(sep)?;
    p.must(|p| p.eof(), "expected end of string")
}

fn parse<'a>(text: &'a str, source: &'a str, grammar: fn(&mut P) -> Matched) -> Result<Vec<Node<Rule>>, IoError> {
    let mut p = Peg::new(text, source);
    match grammar(&mut p) {
        Ok(_) => Ok(p.into_nodes()),
        Err(error) => Err(IoError::new(error.what())),
    }
}

fn unescape_quoted(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && (bytes[i + 1] == b'"' || bytes[i + 1] == b'\\') {
            i += 1;
        }
        result.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

impl SimModel {
    pub fn generate_device(&self) -> String {
        self.get_device_info().field_value.to_string()
    }

    pub fn generate_device_subtype(&self) -> String {
        self.get_type_info().field_value.to_string()
    }

    pub fn generate_value(&self) -> String {
        let value = &self.get_param_override(0).value;
        if value.is_empty() { self.get_device_info().field_value.to_string() } else { value.clone() }
    }

    pub fn generate_params(&self) -> String {
        let mut result = String::new();
        for i in 0..self.get_param_count() {
            if i == 0 && self.is_stored_in_value() {
                continue;
            }
            let param = self.get_param_override(i);
            if param.value.is_empty() && !(i == 0 && self.has_primary_value() && !self.is_stored_in_value()) {
                continue;
            }
            if self.get_base_model().is_some_and(|base| base.get_param(i).value == param.value) {
                continue;
            }
            if !param.info.enum_values.is_empty() && param.value == param.info.default_value {
                continue;
            }
            let pair = generate_param_value_pair(param);
            if pair.is_empty() {
                continue;
            }
            if !result.is_empty() {
                result.push(' ');
            }
            result.push_str(&pair);
        }
        result
    }

    pub fn generate_enable(&self) -> String {
        if self.is_enabled() { String::new() } else { "0".to_string() }
    }

    pub fn parse_value(&mut self, value: &str) -> Result<(), IoError> {
        let nodes = parse(value, "Value field", field_infer_value_grammar)?;
        for node in &nodes {
            let text = node.text(value);
            if node.is(Rule::Number) && !text.is_empty() {
                self.set_param_value(0, text, Notation::Si);
            }
        }
        self.set_is_stored_in_value(true);
        Ok(())
    }

    pub fn parse_params(&mut self, params: &str) -> Result<bool, IoError> {
        let nodes = parse(params, "Sim.Params field", field_param_value_pairs_grammar)?;
        let mut param_name = String::new();
        let mut is_primary_value_set = false;
        for node in &nodes {
            let text = node.text(params);
            match node.kind {
                Rule::Param => param_name = text.to_string(),
                Rule::QuotedStringContent | Rule::UnquotedString => {
                    let value = if node.kind == Rule::QuotedStringContent { unescape_quoted(text) } else { text.to_string() };
                    self.set_param_value_by_name(&param_name, &value, Notation::Si)?;
                    if self.get_param(0).matches(&param_name) {
                        is_primary_value_set = true;
                    }
                }
                Rule::FlagParam => self.set_param_value_by_name(text, "1", Notation::Si)?,
                _ => {}
            }
        }
        Ok(!self.has_primary_value() || self.has_autofill() || is_primary_value_set)
    }

    pub fn parse_pins(&mut self, pins: &str) -> Result<(), IoError> {
        if pins.is_empty() {
            return Ok(());
        }
        let nodes = parse(pins, "Sim.Pins field", pin_sequence_grammar)?;
        for node in &nodes {
            let symbol_pin_number = node.children[0].text(pins).to_string();
            let model_pin_name = node.children[1].text(pins).to_string();
            self.assign_symbol_pin_number_to_model_pin(&model_pin_name, &symbol_pin_number)?;
        }
        Ok(())
    }

    pub fn parse_enable(&mut self, enable: &str) {
        if let Some(c) = enable.chars().next().map(|c| c.to_ascii_lowercase())
            && (c == 'n' || c == 'f' || c == '0')
        {
            self.set_is_enabled(false);
        }
    }
}

pub fn generate_param_value_pair(param: &Param) -> String {
    let name = param.info.name.strip_suffix('_').unwrap_or(&param.info.name);
    let mut value = param.value.clone();
    if param.info.category == Category::Flags {
        return if value == "1" { name.to_string() } else { String::new() };
    }
    if value.is_empty() || value.contains(' ') || value.contains('"') || value.contains('\\') {
        let mut escaped = String::with_capacity(value.len() + 8);
        for c in value.chars() {
            if c == '\\' || c == '"' {
                escaped.push('\\');
            }
            escaped.push(c);
        }
        value = format!("\"{escaped}\"");
    }
    format!("{name}={value}")
}

