// Port of KiCad 10.0.8 pcbnew/pcb_io/odbpp/odb_util.cpp.

use crate::geom::V2;
use crate::plot::fmt::write_fixed;

#[derive(Debug, Clone, Copy)]
pub struct Units {
    pub units_str: &'static str,
    pub scale: f64,
    pub symbol_scale: f64,
    pub sigfig: usize,
}

impl Units {
    pub fn double2string(&self, value: f64) -> String {
        let value = if value == 0.0 { 0.0 } else { value };
        let mut text = format!("{value:.prec$}", prec = self.sigfig);
        while text.ends_with("00") {
            text.pop();
        }
        text
    }

    pub fn sym_double2string(&self, value: f64) -> String {
        self.double2string(self.symbol_scale * value)
    }

    pub fn data2string(&self, value: f64) -> String {
        self.double2string(self.scale * value)
    }

    pub fn write_double(&self, out: &mut String, value: f64) {
        let value = if value == 0.0 { 0.0 } else { value };
        let start = out.len();
        write_fixed(out, value, self.sigfig);
        while out[start..].ends_with("00") {
            out.pop();
        }
    }

    pub fn write_data(&self, out: &mut String, value: f64) {
        self.write_double(out, self.scale * value);
    }

    pub fn write_xy(&self, out: &mut String, point: V2) {
        self.write_double(out, self.scale * f64::from(point.x));
        out.push(' ');
        self.write_double(out, -self.scale * f64::from(point.y));
    }

}

pub fn gen_legal_net_name(text: &str) -> String {
    text.bytes().map(|c| if (33..=126).contains(&c) && c != b';' { c as char } else { '_' }).collect()
}

pub fn gen_legal_component_name(text: &str) -> String {
    text.encode_utf16().map(|c| if (33..=126).contains(&c) && c != u16::from(b';') { c as u8 as char } else { '_' }).collect()
}

pub fn gen_legal_entity_name(text: &str) -> String {
    let mut out: String = text
        .bytes()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                c.to_ascii_lowercase() as char
            } else if c.is_ascii_digit() || matches!(c, b'-' | b'_' | b'+' | b'.') {
                c as char
            } else {
                '_'
            }
        })
        .collect();
    out.truncate(64);
    let trimmed = out.trim_start_matches(['.', '-', '+']).trim_end_matches('.');
    trimmed.to_string()
}

pub fn remove_whitespace(text: &str) -> String {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c');
    text.trim_matches(is_space).chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect()
}

pub struct CheckOnce(bool);

impl CheckOnce {
    pub fn new() -> CheckOnce {
        CheckOnce(true)
    }

    pub fn first(&mut self) -> bool {
        std::mem::replace(&mut self.0, false)
    }
}

pub struct TextWriter<'a> {
    out: &'a mut String,
    in_array: bool,
}

impl<'a> TextWriter<'a> {
    pub fn new(out: &'a mut String) -> TextWriter<'a> {
        TextWriter { out, in_array: false }
    }

    pub fn write_equation_line(&mut self, var: &str, value: impl std::fmt::Display) {
        if self.in_array {
            self.out.push_str("    ");
        }
        self.out.push_str(&format!("{var}={value}\n"));
    }

    pub fn begin_array(&mut self, name: &str) {
        assert!(!self.in_array, "already in array");
        self.in_array = true;
        self.out.push_str(&format!("{name} {{\n"));
    }

    pub fn end_array(&mut self) {
        assert!(self.in_array, "not in array");
        self.in_array = false;
        self.out.push_str("}\n\n");
    }
}

struct Tool {
    num: usize,
    tool_type: String,
    type2: String,
    finish_size: String,
    drill_size: String,
}

pub struct DrillTools {
    units: &'static str,
    tools: Vec<Tool>,
}

impl DrillTools {
    pub fn new(units: &'static str) -> DrillTools {
        DrillTools { units, tools: Vec::new() }
    }

    pub fn add_drill_tool(&mut self, units: &Units, tool_type: &str, diameter: i32, type2: &str) {
        let size = units.data2string(f64::from(diameter));
        if self.tools.iter().any(|t| t.tool_type == tool_type && t.type2 == type2 && t.drill_size == size) {
            return;
        }
        let num = self.tools.len() + 1;
        self.tools.push(Tool { num, tool_type: tool_type.into(), type2: type2.into(), finish_size: size.clone(), drill_size: size });
    }

    pub fn generate_file(&self) -> String {
        let mut out = String::new();
        let mut writer = TextWriter::new(&mut out);
        writer.write_equation_line("UNITS", self.units);
        writer.write_equation_line("THICKNESS", "0");
        writer.write_equation_line("USER_PARAMS", "");
        for tool in &self.tools {
            writer.begin_array("TOOLS");
            writer.write_equation_line("NUM", tool.num);
            writer.write_equation_line("TYPE", &tool.tool_type);
            writer.write_equation_line("TYPE2", &tool.type2);
            writer.write_equation_line("MIN_TOL", 0);
            writer.write_equation_line("MAX_TOL", 0);
            writer.write_equation_line("BIT", "");
            writer.write_equation_line("FINISH_SIZE", &tool.finish_size);
            writer.write_equation_line("DRILL_SIZE", &tool.drill_size);
            writer.end_array();
        }
        out
    }
}
