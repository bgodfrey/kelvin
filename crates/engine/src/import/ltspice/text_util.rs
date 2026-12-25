// Port of KiCad 10.0.8 eeschema/sch_io/ltspice/sch_io_ltspice_parser.cpp: the coordinate and text helpers
// (ToKicadCoords, ToKicadFontSize, ToLtSpiceCoords, RotateMirror, setTextJustification, tokenizeQuoted,
// convertLtSpiceTextToNgspice, convertPwlFileToNgspice).

use std::fs;
use std::path::Path;

use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::rotate_point;
use crate::geom::util::rescale;
use crate::geom::V2;
use crate::import::eagle::sch_io_eagle::iu_to_mils;
use crate::import::geda::wx::{is_space, trim_both, Tokenizer};
use crate::sch::common::{HAlign, VAlign};
use crate::sim::spice_value::SpiceValue;

use super::model::{Justification, LtSymbol, Orientation};
use super::schematic::wx_split_plain;
use crate::sch::common::EdaText;
use crate::sch::format::mils_to_iu;

pub fn to_kicad_coords(coordinate: i32) -> i32 {
    mils_to_iu(f64::from(rescale(50, coordinate, 16)))
}

pub fn to_kicad_point(position: V2) -> V2 {
    V2::new(to_kicad_coords(position.x), to_kicad_coords(position.y))
}

pub fn to_kicad_font_size(lt_font_size: i32) -> V2 {
    let mils = match lt_font_size {
        0 => 20,
        1 => 36,
        2 => 42,
        3 => 50,
        4 => 60,
        5 => 72,
        6 => 88,
        7 => 108,
        _ => return to_kicad_font_size(2),
    };
    V2::new(mils_to_iu(f64::from(mils)), mils_to_iu(f64::from(mils)))
}

pub fn to_lt_spice_coords(coordinate: i32) -> i32 {
    iu_to_mils(rescale(16, coordinate, 50))
}

pub fn to_lt_spice_point(position: V2) -> V2 {
    V2::new(to_lt_spice_coords(position.x), to_lt_spice_coords(position.y))
}

pub fn rotate_mirror(symbol: &LtSymbol, point: V2) -> V2 {
    let mut p = point;
    let turn = |p: &mut V2, degrees: f64| rotate_point(p, EdaAngle::degrees(degrees));
    match symbol.symbol_orientation {
        Orientation::R90 => turn(&mut p, -90.0),
        Orientation::R180 => turn(&mut p, -180.0),
        Orientation::R270 => turn(&mut p, -270.0),
        Orientation::M0 => p.x = -p.x,
        Orientation::M90 => {
            p.y = -p.y;
            turn(&mut p, -90.0);
        }
        Orientation::M180 => p.y = -p.y,
        Orientation::M270 => {
            p.y = -p.y;
            turn(&mut p, -270.0);
        }
        Orientation::R0 => {}
    }
    p
}

pub fn set_text_justification(text: &mut EdaText, justification: Justification) {
    use Justification::*;
    match justification {
        Invisible => text.visible = false,
        Left | VLeft => {
            text.h_align = HAlign::Left;
            text.v_align = VAlign::Center;
        }
        Center | VCenter => {
            text.h_align = HAlign::Center;
            text.v_align = VAlign::Center;
        }
        Right | VRight => {
            text.h_align = HAlign::Right;
            text.v_align = VAlign::Center;
        }
        Bottom | VBottom => {
            text.h_align = HAlign::Center;
            text.v_align = VAlign::Bottom;
        }
        Top | VTop => {
            text.h_align = HAlign::Center;
            text.v_align = VAlign::Top;
        }
        None => {}
    }
    match justification {
        Left | Center | Right | Bottom | Top => text.angle = 0.0,
        VLeft | VCenter | VRight | VBottom | VTop => text.angle = 90.0,
        _ => {}
    }
    if wx_split_plain(&text.text, '\n').len() > 1 {
        match justification {
            Left | Center | Right => {
                text.v_align = VAlign::Top;
                text.pos += V2::new(0, -text.size.y / 2);
            }
            VLeft | VCenter | VRight => {
                text.v_align = VAlign::Top;
                text.pos += V2::new(-text.size.y / 2, 0);
            }
            _ => {}
        }
    }
}

pub fn tokenize_quoted(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut in_quotes = false;
    for ch in text.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        }
        if !in_quotes && is_space(ch) {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(ch);
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

pub fn convert_lt_spice_text_to_ngspice(text: &str) -> String {
    const MODIFIERS: [&str; 5] = ["UIC", "STEADY", "NODISCARD", "STARTUP", "STEP"];
    let mut out_lines = Vec::new();
    for line in wx_split_plain(text, '\n') {
        let tok = wx_split_plain(&line, ' ');
        let mut line = line;
        if tok[0].eq_ignore_ascii_case(".tran") {
            let mut args: Vec<&str> = Vec::new();
            let mut modifiers: Vec<&str> = Vec::new();
            for token in &tok[1..] {
                if token.is_empty() {
                    continue;
                }
                if modifiers.is_empty() && !MODIFIERS.contains(&token.as_str()) {
                    args.push(token);
                } else {
                    modifiers.push(token);
                }
            }
            if !args.is_empty() {
                let has_tstep = args.len() >= 2;
                let mut tstep_str = if has_tstep { args[0].to_string() } else { String::new() };
                let tstop_str = if has_tstep { args[1] } else { args[0] };
                let tstart_str = args.get(2).copied().unwrap_or("");
                let dtmax_str = args.get(3).copied().unwrap_or("");
                let tstep = SpiceValue::parse(&tstep_str).to_double();
                let tstop = SpiceValue::parse(tstop_str).to_double();
                let tstart = SpiceValue::parse(tstart_str).to_double();
                if tstep == 0.0 {
                    tstep_str = SpiceValue::new((tstop - tstart) / 10000.0, 0).to_spice_string();
                }
                line = format!(".tran {tstep_str} {tstop_str}");
                if !tstart_str.is_empty() {
                    line.push(' ');
                    line.push_str(tstart_str);
                }
                if !dtmax_str.is_empty() {
                    line.push(' ');
                    line.push_str(dtmax_str);
                }
                for modifier in &modifiers {
                    line.push(' ');
                    line.push_str(modifier);
                }
            }
        }
        out_lines.push(line);
    }
    out_lines.join("\n")
}

fn format_g9(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    const PRECISION: i32 = 9;
    let scientific = format!("{:.*e}", (PRECISION - 1) as usize, value);
    let (mantissa, exponent) = scientific.split_once('e').expect("scientific notation has an exponent");
    let exponent: i32 = exponent.parse().expect("exponent is an integer");
    let strip = |text: &str| -> String {
        if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() }
    };
    if (-4..PRECISION).contains(&exponent) {
        strip(&format!("{:.*}", (PRECISION - 1 - exponent) as usize, value))
    } else {
        format!("{}e{}{:02}", strip(mantissa), if exponent < 0 { '-' } else { '+' }, exponent.abs())
    }
}

pub fn convert_pwl_file_to_ngspice(source: &Path, dest: &Path) -> bool {
    let Ok(bytes) = fs::read(source) else { return false };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut out = String::new();
    let mut prev_absolute_time = 0.0;
    for raw in text.split_terminator('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let line = trim_both(raw);
        if let Some(rest) = line.strip_prefix('*').or_else(|| line.strip_prefix(';')) {
            out.push('#');
            out.push_str(rest);
            out.push('\n');
            continue;
        }
        let mut tokenizer = Tokenizer::with_delimiters(line, " \t");
        let mut tokens = Vec::new();
        while tokenizer.has_more_tokens() {
            tokens.push(tokenizer.next_token());
        }
        if tokens.len() < 2 {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let (time_token, value_token) = (&tokens[0], &tokens[1]);
        let (is_relative, time_rest) = match time_token.strip_prefix('+') {
            Some(rest) => (true, rest),
            None => (false, time_token.as_str()),
        };
        if time_rest.is_empty() {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let time_value_seconds = SpiceValue::parse(time_rest).to_double();
        let absolute_time = if is_relative { prev_absolute_time + time_value_seconds } else { time_value_seconds };
        let relative_time = absolute_time - prev_absolute_time;
        prev_absolute_time = absolute_time;
        let relative_time_str = if relative_time != 0.0 {
            let exp10 = relative_time.abs().log10().floor() as i32;
            let eng_exp = exp10 - ((exp10 % 3 + 3) % 3);
            let mantissa = relative_time / 10f64.powi(eng_exp);
            format!("{}e{eng_exp}", format_g9(mantissa))
        } else {
            "0".to_string()
        };
        out.push_str(&relative_time_str);
        out.push('\t');
        out.push_str(value_token);
        out.push('\n');
    }
    fs::write(dest, out).is_ok()
}
