// Port of KiCad 10.0.8 eeschema/sch_io/ltspice/ltspice_schematic.cpp: ParseAscFiles, ParseSymbol, MakeDummySymbol and the
// token checks.

use std::collections::BTreeMap;
use std::path::Path;

use crate::io_error::IoError;
use crate::geom::V2;
use crate::import::geda::wx::to_long;

use super::model::*;
use super::schematic::{get_shortest_key, wx_split, LtspiceSchematic};

pub(super) fn integer_check(token: &str, line_number: i32, file_name: &str) -> Result<i32, IoError> {
    match to_long(token) {
        Some(value) => Ok(value as i32),
        None => Err(IoError::new(format!("Expecting integer at line {line_number} in file {file_name}"))),
    }
}

pub(super) fn point_check(token_x: &str, token_y: &str, line_number: i32, file_name: &str) -> Result<V2, IoError> {
    Ok(V2::new(integer_check(token_x, line_number, file_name)?, integer_check(token_y, line_number, file_name)?))
}

pub(super) fn tokens_size_range_check(actual: usize, min: usize, max: usize, line_number: i32, file_name: &str) -> Result<(), IoError> {
    if actual < min {
        Err(IoError::new(format!("Expected data missing on line {line_number} in file {file_name}")))
    } else if actual > max {
        Err(IoError::new(format!("Extra data found on line {line_number} in file {file_name}")))
    } else {
        Ok(())
    }
}

pub(super) fn aggregate_attribute_value(tokens: &mut [String], index: usize) {
    for i in index + 1..tokens.len() {
        let joined = format!(" {}", tokens[i]);
        tokens[index].push_str(&joined);
    }
}

fn remove_carriage_return(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

fn get_line_style(value: i32) -> Result<LineStyle, IoError> {
    match value {
        0 => Ok(LineStyle::Solid),
        1 => Ok(LineStyle::Dash),
        2 => Ok(LineStyle::Dot),
        3 => Ok(LineStyle::DashDot),
        4 => Ok(LineStyle::DashDotDot),
        _ => Err(IoError::new("Expecting 0, 1, 2, 3 or 4")),
    }
}

fn get_line_width(value: &str) -> Result<LineWidth, IoError> {
    match value.to_uppercase().as_str() {
        "NORMAL" => Ok(LineWidth::Normal),
        "WIDE" => Ok(LineWidth::Wide),
        _ => Err(IoError::new("Expecting NORMAL or WIDE")),
    }
}

fn get_polarity(value: &str) -> Result<Polarity, IoError> {
    match value.to_uppercase().as_str() {
        "I" | "IN" => Ok(Polarity::PinInput),
        "O" | "OUT" => Ok(Polarity::Output),
        "B" | "BIDIR" => Ok(Polarity::Bidir),
        _ => Err(IoError::new("Expecting I, O, B, IN, OUT or BIDIR")),
    }
}

fn get_symbol_rotation_or_mirror(value: &str) -> Result<Orientation, IoError> {
    match value.to_uppercase().as_str() {
        "R0" => Ok(Orientation::R0),
        "R90" => Ok(Orientation::R90),
        "R180" => Ok(Orientation::R180),
        "R270" => Ok(Orientation::R270),
        "M0" => Ok(Orientation::M0),
        "M90" => Ok(Orientation::M90),
        "M180" => Ok(Orientation::M180),
        "M270" => Ok(Orientation::M270),
        _ => Err(IoError::new("Expecting R0, R90, R18, R270, M0, M90, M180 or M270")),
    }
}

fn get_text_justification(value: &str) -> Result<Justification, IoError> {
    match value.to_uppercase().as_str() {
        "LEFT" => Ok(Justification::Left),
        "CENTER" => Ok(Justification::Center),
        "RIGHT" => Ok(Justification::Right),
        "VLEFT" => Ok(Justification::VLeft),
        "VRIGHT" => Ok(Justification::VRight),
        "VCENTER" => Ok(Justification::VCenter),
        "BOTTOM" => Ok(Justification::Bottom),
        "TOP" => Ok(Justification::Top),
        "VBOTTOM" => Ok(Justification::VBottom),
        "VTOP" => Ok(Justification::VTop),
        "INVISIBLE" => Ok(Justification::Invisible),
        _ => Err(IoError::new("Expecting LEFT, CENTER, RIGHT, TOP, BOTTOM, VLEFT, VRIGHT, VCENTER, VTOP, VBOTTOM or INVISIBLE")),
    }
}

fn get_pin_justification(value: &str) -> Result<Justification, IoError> {
    match value.to_uppercase().as_str() {
        "BOTTOM" => Ok(Justification::Bottom),
        "NONE" => Ok(Justification::None),
        "LEFT" => Ok(Justification::Left),
        "RIGHT" => Ok(Justification::Right),
        "TOP" => Ok(Justification::Top),
        "VBOTTOM" => Ok(Justification::VBottom),
        "VLEFT" => Ok(Justification::VLeft),
        "VRIGHT" => Ok(Justification::VRight),
        "VCENTER" => Ok(Justification::VCenter),
        "VTOP" => Ok(Justification::VTop),
        _ => Err(IoError::new("Expecting NONE, BOTTOM, TOP, LEFT, RIGHT, VBOTTOM, VTOP, VCENTER, VLEFT or VRIGHT")),
    }
}

fn get_symbol_type(value: &str) -> Result<SymbolType, IoError> {
    match value.to_uppercase().as_str() {
        "CELL" => Ok(SymbolType::Cell),
        "BLOCK" => Ok(SymbolType::Block),
        _ => Err(IoError::new("Expecting CELL or BLOCK")),
    }
}

struct Frame<'a> {
    tokens: &'a [String],
    line: i32,
    file: &'a str,
}

impl Frame<'_> {
    fn size(&self, min: usize, max: usize) -> Result<(), IoError> {
        tokens_size_range_check(self.tokens.len(), min, max, self.line, self.file)
    }

    fn int(&self, index: usize) -> Result<i32, IoError> {
        integer_check(&self.tokens[index], self.line, self.file)
    }

    fn point(&self, index: usize) -> Result<V2, IoError> {
        point_check(&self.tokens[index], &self.tokens[index + 1], self.line, self.file)
    }

    fn style(&self, index: usize) -> Result<LineStyle, IoError> {
        let number = if self.tokens.len() == index + 1 { self.int(index)? } else { 0 };
        get_line_style(number)
    }
}

fn parse_line(frame: &Frame) -> Result<Line, IoError> {
    frame.size(6, 7)?;
    Ok(Line {
        line_width: get_line_width(&frame.tokens[1])?,
        start: frame.point(2)?,
        end: frame.point(4)?,
        line_style: frame.style(6)?,
    })
}

fn parse_rectangle(frame: &Frame) -> Result<Rectangle, IoError> {
    frame.size(6, 7)?;
    Ok(Rectangle {
        line_width: get_line_width(&frame.tokens[1])?,
        bot_right: frame.point(2)?,
        top_left: frame.point(4)?,
        line_style: frame.style(6)?,
    })
}

fn parse_circle(frame: &Frame) -> Result<Circle, IoError> {
    frame.size(6, 7)?;
    Ok(Circle {
        line_width: get_line_width(&frame.tokens[1])?,
        bot_right: frame.point(2)?,
        top_left: frame.point(4)?,
        line_style: frame.style(6)?,
    })
}

fn parse_window(frame: &Frame) -> Result<LtWindow, IoError> {
    frame.size(6, 6)?;
    Ok(LtWindow {
        window_number: frame.int(1)?,
        position: frame.point(2)?,
        justification: get_text_justification(&frame.tokens[4])?,
        font_size: frame.int(5)?,
    })
}

fn too_few(line: i32, file: &str) -> IoError {
    IoError::new(format!("Expected data missing on line {line} in file {file}"))
}

pub(super) fn parse_symbol(symbol_name: &str, asy_content: &str) -> Result<LtSymbol, IoError> {
    let mut symbol = LtSymbol::new(symbol_name);
    let mut line_number = 1;

    for line in wx_split(asy_content, '\n') {
        let line = remove_carriage_return(&line).to_string();
        let mut tokens = wx_split(&line, ' ');
        let element = tokens[0].to_uppercase();
        let file = symbol_name;

        match element.as_str() {
            "LINE" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                symbol.lines.push(parse_line(&frame)?);
            }
            "RECTANGLE" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                symbol.rectangles.push(parse_rectangle(&frame)?);
            }
            "CIRCLE" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                symbol.circles.push(parse_circle(&frame)?);
            }
            "ARC" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(10, 11)?;
                symbol.arcs.push(Arc {
                    line_width: get_line_width(&tokens[1])?,
                    bot_right: frame.point(2)?,
                    top_left: frame.point(4)?,
                    arc_start: frame.point(6)?,
                    arc_end: frame.point(8)?,
                    line_style: frame.style(10)?,
                });
            }
            "WINDOW" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                let mut window = parse_window(&frame)?;
                if window.font_size == 0 {
                    window.font_size = 2;
                }
                symbol.windows.push(window);
            }
            "TEXT" => {
                aggregate_attribute_value(&mut tokens, 5);
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(6, usize::MAX)?;
                symbol.texts.push(Text {
                    offset: frame.point(1)?,
                    justification: get_text_justification(&tokens[3])?,
                    font_size: frame.int(4)?,
                    value: tokens[5].replace("\\n", "\n"),
                });
            }
            "SYMATTR" => {
                aggregate_attribute_value(&mut tokens, 2);
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(3, usize::MAX)?;
                let value = if tokens[2] == "\"\"" { String::new() } else { tokens[2].clone() };
                symbol.sym_attributes.insert(tokens[1].to_uppercase(), value);
            }
            "PIN" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(5, 5)?;
                symbol.pins.push(LtPin {
                    pin_location: frame.point(1)?,
                    pin_justification: get_pin_justification(&tokens[3])?,
                    name_off_set: frame.int(4)?,
                    pin_attribute: BTreeMap::new(),
                });
            }
            "PINATTR" => {
                aggregate_attribute_value(&mut tokens, 2);
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(3, usize::MAX)?;
                let pin = symbol.pins.last_mut().ok_or_else(|| too_few(line_number, file))?;
                pin.pin_attribute.entry(tokens[1].clone()).or_insert_with(|| tokens[2].clone());
            }
            "SYMBOLTYPE" => {
                let frame = Frame { tokens: &tokens, line: line_number, file };
                frame.size(2, 2)?;
                symbol.symbol_type = get_symbol_type(&tokens[1])?;
            }
            _ => {}
        }
        line_number += 1;
    }
    Ok(symbol)
}

pub(super) fn make_dummy_symbol(asc_file_name: &str) -> LtSymbol {
    let mut symbol = LtSymbol::new(asc_file_name);
    symbol.asy_key = asc_file_name.to_lowercase();
    symbol.rectangles.push(Rectangle {
        line_width: LineWidth::Wide,
        line_style: LineStyle::Dash,
        bot_right: V2::new(50, 50),
        top_left: V2::new(-50, -50),
    });
    symbol
}

impl LtspiceSchematic {
    pub(super) fn parse_asc_files(&mut self) -> Result<BTreeMap<String, LtAsc>, IoError> {
        let mut asc_files = BTreeMap::new();
        let contents_by_name: Vec<(String, String)> = self.asc_file_cache.iter().map(|(name, text)| (name.clone(), text.clone())).collect();
        for (file_name, contents) in contents_by_name {
            let asc = self.parse_asc_file(&file_name, &contents)?;
            asc_files.insert(file_name, asc);
        }
        Ok(asc_files)
    }

    fn lookup_symbol(&self, symbol_name: &str, file_name: &str, line_number: i32) -> Result<(String, LtSymbol), IoError> {
        let key = get_shortest_key(&self.asy_names_map, symbol_name);
        if !self.asy_names_map.contains_key(&key) {
            let full_name = Path::new(file_name).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            return Err(IoError::new(format!("Missing symbol file '{symbol_name}.asy', referenced from '{full_name}' at line {line_number}")));
        }
        let path = &self.asy_names_map[&key];
        let Some(content) = self.asy_file_cache.get(path) else {
            return Err(IoError::new(format!("Unable to read '{path}'")));
        };
        Ok((key, parse_symbol(symbol_name, content)?))
    }

    fn parse_asc_file(&mut self, file_name: &str, contents: &str) -> Result<LtAsc, IoError> {
        let mut asc = LtAsc::default();
        let mut line_number = 1;

        for line in wx_split(contents, '\n') {
            let line = remove_carriage_return(&line).to_string();
            let mut tokens = wx_split(&line, ' ');
            let element = tokens[0].to_uppercase();

            match element.as_str() {
                "SHEET" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(4, 4)?;
                    asc.sheet_number = frame.int(1)?;
                    asc.sheet_size = frame.point(2)?;
                }
                "SYMBOL" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(5, 5)?;
                    let symbol_name = tokens[1].replace('\\', "/");
                    let attempt = (|| -> Result<LtSymbol, IoError> {
                        let (key, mut symbol) = self.lookup_symbol(&symbol_name, file_name, line_number)?;
                        symbol.asy_key = key;
                        symbol.offset = point_check(&tokens[2], &tokens[3], line_number, file_name)?;
                        symbol.symbol_orientation = get_symbol_rotation_or_mirror(&tokens[4])?;
                        Ok(symbol)
                    })();
                    let symbol = match attempt {
                        Ok(symbol) => symbol,
                        Err(error) => {
                            self.reports.push(error.into());
                            let mut symbol = make_dummy_symbol(&symbol_name);
                            symbol.offset = point_check(&tokens[2], &tokens[3], line_number, file_name)?;
                            symbol.symbol_orientation = get_symbol_rotation_or_mirror(&tokens[4])?;
                            symbol
                        }
                    };
                    asc.bounding_box.merge_point(symbol.offset);
                    asc.symbols.push(symbol);
                }
                "WIRE" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(5, 5)?;
                    let wire = Wire { start: frame.point(1)?, end: frame.point(3)? };
                    asc.bounding_box.merge_point(wire.start);
                    asc.bounding_box.merge_point(wire.end);
                    asc.wires.push(wire);
                }
                "FLAG" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(4, 4)?;
                    let flag = Flag { offset: frame.point(1)?, value: tokens[3].clone(), font_size: 2 };
                    asc.bounding_box.merge_point(flag.offset);
                    asc.flags.push(flag);
                }
                "DATAFLAG" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(4, 4)?;
                    let flag = DataFlag { offset: frame.point(1)?, expression: tokens[3].clone(), font_size: 2 };
                    asc.bounding_box.merge_point(flag.offset);
                    asc.data_flags.push(flag);
                }
                "WINDOW" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(6, 6)?;
                    let window_number = frame.int(1)?;
                    let position = frame.point(2)?;
                    let justification = get_text_justification(&tokens[4])?;
                    let font_size = frame.int(5)?;
                    let symbol = asc.symbols.last_mut().ok_or_else(|| too_few(line_number, file_name))?;
                    let index = match symbol.windows.iter().position(|candidate| candidate.window_number == window_number) {
                        Some(index) => index,
                        None => {
                            symbol.windows.push(LtWindow { window_number: 0, font_size: 0, position: V2::ZERO, justification: Justification::None });
                            symbol.windows.len() - 1
                        }
                    };
                    symbol.windows[index] = LtWindow { window_number, position, justification, font_size };
                    let merged = symbol.offset + position;
                    asc.bounding_box.merge_point(merged);
                }
                "SYMATTR" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(3, usize::MAX)?;
                    aggregate_attribute_value(&mut tokens, 2);
                    let value = if tokens[2] == "\"\"" { String::new() } else { tokens[2].clone() };
                    let symbol = asc.symbols.last_mut().ok_or_else(|| too_few(line_number, file_name))?;
                    symbol.sym_attributes.insert(tokens[1].to_uppercase(), value);
                }
                "LINE" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    let line = parse_line(&frame)?;
                    asc.bounding_box.merge_point(line.start);
                    asc.bounding_box.merge_point(line.end);
                    asc.lines.push(line);
                }
                "RECTANGLE" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    let rect = parse_rectangle(&frame)?;
                    asc.bounding_box.merge_point(rect.top_left);
                    asc.bounding_box.merge_point(rect.bot_right);
                    asc.rectangles.push(rect);
                }
                "CIRCLE" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    let circle = parse_circle(&frame)?;
                    asc.bounding_box.merge_point(circle.top_left);
                    asc.bounding_box.merge_point(circle.bot_right);
                    asc.circles.push(circle);
                }
                "ARC" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(10, 11)?;
                    let arc = Arc {
                        line_width: get_line_width(&tokens[1])?,
                        bot_right: frame.point(2)?,
                        top_left: frame.point(4)?,
                        arc_end: frame.point(6)?,
                        arc_start: frame.point(8)?,
                        line_style: frame.style(10)?,
                    };
                    asc.bounding_box.merge_point(arc.top_left);
                    asc.bounding_box.merge_point(arc.bot_right);
                    asc.arcs.push(arc);
                }
                "IOPIN" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(4, 4)?;
                    let iopin = IoPin { location: frame.point(1)?, polarity: get_polarity(&tokens[3])? };
                    asc.bounding_box.merge_point(iopin.location);
                    asc.iopins.push(iopin);
                }
                "TEXT" => {
                    aggregate_attribute_value(&mut tokens, 5);
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(6, usize::MAX)?;
                    let offset = frame.point(1)?;
                    let justification = get_text_justification(&tokens[3])?;
                    let font_size = frame.int(4)?;
                    let value = &tokens[5];
                    let text_value = if let Some(rest) = value.strip_prefix('!') {
                        rest.replace("! ", "\n")
                    } else if let Some(rest) = value.strip_prefix(';') {
                        rest.replace("; ", "\n")
                    } else {
                        value.clone()
                    };
                    asc.bounding_box.merge_point(offset);
                    asc.texts.push(Text { offset, justification, font_size, value: text_value.replace("\\n", "\n") });
                }
                "BUSTAP" => {
                    let frame = Frame { tokens: &tokens, line: line_number, file: file_name };
                    frame.size(5, 5)?;
                    let bustap = BusTap { start: frame.point(1)?, end: frame.point(3)? };
                    asc.bounding_box.merge_point(bustap.start);
                    asc.bounding_box.merge_point(bustap.end);
                    asc.bustap.push(bustap);
                }
                "VERSION" => {
                    let version = tokens.get(1).ok_or_else(|| too_few(line_number, file_name))?;
                    match version.split_once('.') {
                        Some((major, minor)) => {
                            asc.version = integer_check(major, line_number, file_name)?;
                            asc.version_minor = integer_check(minor, line_number, file_name)?;
                        }
                        None => asc.version = integer_check(version, line_number, file_name)?,
                    }
                }
                _ => {}
            }
            line_number += 1;
        }
        Ok(asc)
    }
}
