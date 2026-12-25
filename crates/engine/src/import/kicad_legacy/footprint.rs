// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_legacy/pcb_io_kicad_legacy.cpp (loadFOOTPRINT, loadPAD, loadFP_SHAPE,
// loadMODULE_TEXT, load3D) with the parts of pcbnew/footprint.cpp that move and rotate a footprint's children.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::{Footprint, LibId, Model3d, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::overbar::convert_to_new_overbar_notation;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::trigo::{rotate_point, EdaAngle};

use super::board::{atof, leg_layer2new, leg_mask2new, LegacyBoard};
use super::cline::{from_utf8, str_purge, CLine};
use super::IoError;

const FIRST_LAYER: i32 = 0;
const LAYER_N_BACK: i32 = 0;
const LAYER_N_FRONT: i32 = 15;
const SILKSCREEN_N_BACK: i32 = 20;
const SILKSCREEN_N_FRONT: i32 = 21;
const LAST_NON_COPPER_LAYER: i32 = 28;
const TEXT_IS_REFERENCE: i32 = 0;
const TEXT_IS_VALUE: i32 = 1;

fn kiid_path(text: &str) -> String {
    text.split('/').filter(|step| !step.is_empty()).map(|step| format!("/{}", Kiid::parse(step).unwrap_or_else(Kiid::random))).collect()
}

fn kiid_at(line: &CLine, at: Option<usize>) -> Kiid {
    at.and_then(|at| Kiid::parse(&from_utf8(line.c_str(at)))).unwrap_or_else(Kiid::random)
}

fn set_fp_position(fp: &mut Footprint, pos: V2) {
    let delta = pos - fp.pos;
    fp.pos = pos;
    for field in &mut fp.fields {
        field.text.base.pos = field.text.base.pos + delta;
    }
    for pad in &mut fp.pads {
        pad.pos = pad.pos + delta;
    }
    for drawing in &mut fp.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.base.move_by(delta),
            Drawing::Text(text) => text.base.pos = text.base.pos + delta,
            _ => {}
        }
    }
}

fn set_fp_orientation(fp: &mut Footprint, angle: EdaAngle) {
    let change = angle - fp.orient;
    fp.orient = angle;
    fp.orient.normalize180();
    let centre = fp.pos;
    for field in &mut fp.fields {
        field.text.rotate(centre, change);
    }
    for pad in &mut fp.pads {
        pad.rotate(centre, change);
    }
    for drawing in &mut fp.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.base.rotate(centre, change, ARC_HIGH_DEF),
            Drawing::Text(text) => text.rotate(centre, change),
            _ => {}
        }
    }
}

fn fp_relative(fp: &Footprint, pos: V2) -> V2 {
    rotate_point(pos, fp.orient) + fp.pos
}

enum TextSlot {
    Field(usize),
    Text,
}

impl LegacyBoard {
    pub fn load_footprint(&mut self, name: &str) -> Result<Footprint, IoError> {
        let mut fp = Footprint::new();
        if !name.is_empty() {
            fp.fpid = LibId::parse(name);
        }
        while let Some(mut line) = self.read_line() {
            if line.starts_with_ci("D") && b"SCAP\0".contains(&line.at(1)) {
                self.load_fp_shape(&mut fp, &line)?;
            } else if line.testline("$PAD") {
                self.load_pad(&mut fp)?;
            } else if line.starts_with_ci("T") {
                let tnum = line.int_parse(1).0;
                let slot = match tnum {
                    TEXT_IS_REFERENCE => TextSlot::Field(0),
                    TEXT_IS_VALUE => TextSlot::Field(1),
                    _ => TextSlot::Text,
                };
                let mut text = match slot {
                    TextSlot::Field(index) => fp.fields[index].text.clone(),
                    TextSlot::Text => Text::new_in_footprint(fp.pos, fp.layer),
                };
                self.load_module_text(&fp, &mut text, &mut line)?;
                match slot {
                    TextSlot::Field(index) => fp.fields[index].text = text,
                    TextSlot::Text if !text.base.visible => {
                        fp.fields.push(Field { text, id: FieldId::User, ordinal: FieldId::User as i32, name: String::new() })
                    }
                    TextSlot::Text => fp.drawings.push(Drawing::Text(Box::new(text))),
                }
            } else if line.testline("Po") {
                let (pos_x, end) = self.biu_parse(&line, 2)?;
                let (pos_y, end) = self.biu_parse(&line, end)?;
                let (orient, end) = line.int_parse(end);
                let (layer_num, end) = line.int_parse(end);
                let layer = leg_layer2new(self.cu_count, layer_num);
                let (_, end) = line.hex_parse(end);
                let mut save = end;
                let uuid = line.strtok(Some(end), &mut save);
                let flags_at = save + 1;
                let flags = line.strtok(Some(flags_at), &mut save);
                if let Some(at) = flags {
                    if line.at(at) == b'F' {
                        fp.locked = true;
                    }
                    if line.at(at + 1) == b'P' {
                        fp.placed = true;
                    }
                }
                set_fp_position(&mut fp, V2 { x: pos_x, y: pos_y });
                fp.layer = layer;
                set_fp_orientation(&mut fp, EdaAngle(orient as f64 / 10.0));
                fp.uuid = kiid_at(&line, uuid);
            } else if line.testline("Sc") {
                let mut save = 0;
                let uuid = line.strtok(Some(2), &mut save);
                fp.uuid = kiid_at(&line, uuid);
            } else if line.testline("Op") {
                let (_, end) = line.hex_parse(2);
                line.hex_parse(end);
            } else if line.testline("At") {
                let rest = line.c_str(2);
                let contains = |needle: &[u8]| rest.windows(needle.len()).any(|w| w == needle);
                fp.attributes = if contains(b"SMD") {
                    FP_SMD
                } else if contains(b"VIRTUAL") {
                    FP_EXCLUDE_FROM_POS_FILES | FP_EXCLUDE_FROM_BOM
                } else {
                    FP_THROUGH_HOLE | FP_EXCLUDE_FROM_POS_FILES
                };
            } else if line.testline("AR") {
                let mut save = 0;
                if let Some(at) = line.strtok(Some(2), &mut save) {
                    fp.path = kiid_path(&from_utf8(line.c_str(at)));
                }
            } else if line.testline("$SHAPE3D") {
                self.load_3d(&mut fp)?;
            } else if line.testline("Cd") {
                fp.lib_description = from_utf8(str_purge(line.c_str(2)));
            } else if line.testline("Kw") {
                fp.keywords = from_utf8(str_purge(line.c_str(2)));
            } else if line.testline(".SolderPasteRatio") {
                fp.solder_paste_margin_ratio = Some(atof(&line, 17).clamp(-0.5, 0.0));
            } else if line.testline(".SolderPaste") {
                fp.solder_paste_margin = Some(self.biu_parse(&line, 12)?.0);
            } else if line.testline(".SolderMask") {
                fp.solder_mask_margin = Some(self.biu_parse(&line, 11)?.0);
            } else if line.testline(".LocalClearance") {
                fp.clearance = Some(self.biu_parse(&line, 15)?.0);
            } else if line.testline(".ZoneConnection") {
                fp.zone_connection = line.int_parse(15).0;
            } else if line.testline(".ThermalWidth") {
                self.biu_parse(&line, 13)?;
            } else if line.testline(".ThermalGap") {
                self.biu_parse(&line, 11)?;
            } else if line.testline("$EndMODULE") {
                return Ok(fp);
            }
        }
        Err(IoError(format!("Missing '$EndMODULE' for MODULE '{}'.", fp.fpid.item)))
    }

    fn load_pad(&mut self, fp: &mut Footprint) -> Result<(), IoError> {
        let mut pad = Pad::new(fp.pos, self.board.copper_layer_count);
        while let Some(mut line) = self.read_line() {
            if line.testline("Sh") {
                let start = 3;
                let (number, consumed) = line.read_delimited_text_limited(start, 50);
                let mut pos = start + consumed + 1;
                while line.at(pos) != 0 && super::cline::DELIMS.contains(&line.at(pos)) {
                    pos += 1;
                }
                let padchar = line.at(pos);
                pos += 1;
                let (size_x, end) = self.biu_parse(&line, pos)?;
                let (size_y, end) = self.biu_parse(&line, end)?;
                let (delta_x, end) = self.biu_parse(&line, end)?;
                let (delta_y, end) = self.biu_parse(&line, end)?;
                let (orient, _) = self.deg_parse(&line, end)?;
                let shape = match padchar {
                    b'C' => PadShape::Circle,
                    b'R' => PadShape::Rectangle,
                    b'O' => PadShape::Oval,
                    b'T' => PadShape::Trapezoid,
                    _ => {
                        return Err(IoError(format!(
                            "Unknown padshape '{}=0x{padchar:02x}' on line: {} of footprint: '{}'.",
                            padchar as char,
                            self.reader.line_number(),
                            fp.fpid.item
                        )))
                    }
                };
                pad.number = if self.version == 1 { number.iter().map(|&b| b as char).collect() } else { from_utf8(&number) };
                let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
                props.shape = shape;
                props.size = V2 { x: size_x, y: size_y };
                props.trapezoid_delta_size = V2 { x: delta_x, y: delta_y };
                pad.set_orientation(orient);
            } else if line.testline("Dr") {
                let (mut drill_x, end) = self.biu_parse(&line, 2)?;
                let mut drill_y = drill_x;
                let (offs_x, end) = self.biu_parse(&line, end)?;
                let (offs_y, end) = self.biu_parse(&line, end)?;
                let mut shape = DrillShape::Circle;
                let mut save = end;
                if let Some(at) = line.strtok(Some(end), &mut save) && line.at(at) == b'O' {
                    shape = DrillShape::Oblong;
                    let x = line.strtok(None, &mut save).ok_or_else(|| self.missing_number())?;
                    drill_x = self.biu_parse(&line, x)?.0;
                    let y = line.strtok(None, &mut save).ok_or_else(|| self.missing_number())?;
                    drill_y = self.biu_parse(&line, y)?.0;
                }
                pad.padstack.drill.shape = shape;
                pad.padstack.copper_layer_mut(F_CU).shape.offset = V2 { x: offs_x, y: offs_y };
                pad.padstack.drill.size = V2 { x: drill_x, y: drill_y };
            } else if line.testline("At") {
                let mut save = 0;
                let kind = line.strtok(Some(2), &mut save).map(|at| line.c_str(at).to_vec()).unwrap_or_default();
                let attribute = match kind.as_slice() {
                    b"SMD" => PadAttrib::Smd,
                    b"CONN" => PadAttrib::Conn,
                    b"HOLE" => PadAttrib::Npth,
                    _ => PadAttrib::Pth,
                };
                line.strtok(None, &mut save);
                let mask_at = line.strtok(None, &mut save).ok_or_else(|| self.missing_number())?;
                let mask = line.hex_parse(mask_at).0;
                pad.padstack.layer_set = leg_mask2new(self.cu_count, mask);
                pad.set_attribute(attribute);
            } else if line.testline("Ne") {
                let (net_code, _) = line.int_parse(2);
                let on_copper = pad.padstack.layer_set.and(Lset::all_cu()).any();
                pad.net = self.connected_net(self.get_net_code(net_code), on_copper);
            } else if line.testline("Po") {
                let (x, end) = self.biu_parse(&line, 2)?;
                let (y, _) = self.biu_parse(&line, end)?;
                pad.pos = fp_relative(fp, V2 { x, y });
            } else if line.testline("Le") {
                pad.pad_to_die_length = self.biu_parse(&line, 2)?.0;
            } else if line.testline(".SolderMask") {
                pad.padstack.solder_mask_margin = Some(self.biu_parse(&line, 11)?.0);
            } else if line.testline(".SolderPasteRatio") {
                pad.padstack.solder_paste_margin_ratio = Some(atof(&line, 17));
            } else if line.testline(".SolderPaste") {
                pad.padstack.solder_paste_margin = Some(self.biu_parse(&line, 12)?.0);
            } else if line.testline(".LocalClearance") {
                pad.padstack.copper_layer_mut(F_CU).clearance = Some(self.biu_parse(&line, 15)?.0);
            } else if line.testline(".ZoneConnection") {
                pad.padstack.copper_layer_mut(F_CU).zone_connection = Some(line.int_parse(15).0);
            } else if line.testline(".ThermalWidth") {
                pad.padstack.copper_layer_mut(F_CU).thermal_spoke_width = Some(self.biu_parse(&line, 13)?.0);
            } else if line.testline(".ThermalGap") {
                pad.padstack.copper_layer_mut(F_CU).thermal_gap = Some(self.biu_parse(&line, 11)?.0);
            } else if line.testline("$EndPAD") {
                let size = pad.size(F_CU);
                if size.x > 0 && size.y > 0 {
                    fp.pads.push(pad);
                }
                return Ok(());
            }
        }
        Err(IoError("Missing '$EndPAD'".into()))
    }

    fn missing_number(&self) -> IoError {
        IoError(format!("Missing number in file: '{}'\nline: {}", self.source, self.reader.line_number()))
    }

    fn load_fp_shape(&mut self, fp: &mut Footprint, line: &CLine) -> Result<(), IoError> {
        let kind = match line.at(1) {
            b'S' => ShapeType::Segment,
            b'C' => ShapeType::Circle,
            b'A' => ShapeType::Arc,
            b'P' => ShapeType::Poly,
            other => {
                return Err(IoError(format!(
                    "Unknown PCB_SHAPE type:'{}=0x{other:02x}' on line {} of footprint '{}'.",
                    other as char,
                    self.reader.line_number(),
                    fp.fpid.item
                )))
            }
        };
        let mut dwg = Shape::new(kind);
        let width;
        let mut layer;
        match kind {
            ShapeType::Arc => {
                let (cx, end) = self.biu_parse(line, 2)?;
                let (cy, end) = self.biu_parse(line, end)?;
                let (sx, end) = self.biu_parse(line, end)?;
                let (sy, end) = self.biu_parse(line, end)?;
                let (angle, end) = self.deg_parse(line, end)?;
                let (w, end) = self.biu_parse(line, end)?;
                width = w;
                layer = line.int_parse(end).0;
                dwg.base.arc_center = V2 { x: cx, y: cy };
                dwg.base.start = V2 { x: sx, y: sy };
                dwg.base.set_arc_angle_and_end(angle, true);
            }
            ShapeType::Segment | ShapeType::Circle => {
                let (sx, end) = self.biu_parse(line, 2)?;
                let (sy, end) = self.biu_parse(line, end)?;
                let (ex, end) = self.biu_parse(line, end)?;
                let (ey, end) = self.biu_parse(line, end)?;
                let (w, end) = self.biu_parse(line, end)?;
                width = w;
                layer = line.int_parse(end).0;
                dwg.base.start = V2 { x: sx, y: sy };
                dwg.base.end = V2 { x: ex, y: ey };
            }
            _ => {
                let (sx, end) = self.biu_parse(line, 2)?;
                let (sy, end) = self.biu_parse(line, end)?;
                let (ex, end) = self.biu_parse(line, end)?;
                let (ey, end) = self.biu_parse(line, end)?;
                let (count, end) = line.int_parse(end);
                let (w, end) = self.biu_parse(line, end)?;
                width = w;
                layer = line.int_parse(end).0;
                dwg.base.start = V2 { x: sx, y: sy };
                dwg.base.end = V2 { x: ex, y: ey };
                let mut chain = LineChain { closed: true, ..LineChain::default() };
                for _ in 0..count.max(0) {
                    let point = self.read_line().ok_or_else(|| IoError("S_POLGON point count mismatch.".into()))?;
                    if !point.testline("Dl") {
                        return Err(IoError("Missing Dl point def".into()));
                    }
                    let (x, end) = self.biu_parse(&point, 2)?;
                    let (y, _) = self.biu_parse(&point, end)?;
                    chain.append(V2 { x, y });
                }
                dwg.base.poly = vec![vec![chain]];
            }
        }
        if !(FIRST_LAYER..=LAST_NON_COPPER_LAYER).contains(&layer) {
            layer = SILKSCREEN_N_FRONT;
        }
        dwg.base.stroke = Stroke::new(width, LineStyle::Solid);
        dwg.set_layer(leg_layer2new(self.cu_count, layer));
        dwg.base.rotate(V2::default(), fp.orient, ARC_HIGH_DEF);
        dwg.base.move_by(fp.pos);
        fp.drawings.push(Drawing::Shape(dwg));
        Ok(())
    }

    fn load_module_text(&mut self, fp: &Footprint, text: &mut Text, line: &mut CLine) -> Result<(), IoError> {
        let (_, data) = line.int_parse(1);
        let (pos0_x, data) = self.biu_parse(line, data)?;
        let (pos0_y, data) = self.biu_parse(line, data)?;
        let (size0_y, data) = self.biu_parse(line, data)?;
        let (size0_x, data) = self.biu_parse(line, data)?;
        let (orient, data) = self.deg_parse(line, data)?;
        let (thickness, data) = self.biu_parse(line, data)?;
        let (field, consumed) = line.read_delimited_text(data);
        let txt_end = data + consumed;
        let field = field.replace("%V", "${VALUE}").replace("%R", "${REFERENCE}");
        text.base.text = convert_to_new_overbar_notation(&field);
        let mut save = data;
        let mirror = line.strtok(Some(data), &mut save);
        let hide = line.strtok(None, &mut save);
        let tmp = line.strtok(None, &mut save);
        let mut layer_num = tmp.map_or(SILKSCREEN_N_FRONT, |at| line.int_parse(at).0);
        let italic = line.strtok(None, &mut save);
        let hjust = line.strtok(Some(txt_end), &mut save);
        let vjust = line.strtok(None, &mut save);
        text.base.pos = fp_relative(fp, V2 { x: pos0_x, y: pos0_y });
        text.base.set_text_size(V2 { x: size0_x, y: size0_y });
        text.base.set_text_angle(orient);
        text.base.stroke_width = if thickness < 1 { 0 } else { thickness };
        text.base.mirrored = mirror.is_some_and(|at| line.at(at) == b'M');
        text.base.visible = !hide.is_some_and(|at| line.at(at) == b'I');
        text.base.italic = italic.is_some_and(|at| line.at(at) == b'I');
        if let Some(at) = hjust {
            text.base.h_align = match line.c_str(at) {
                b"L" => crate::pcb::text::HAlign::Left,
                b"R" => crate::pcb::text::HAlign::Right,
                _ => crate::pcb::text::HAlign::Center,
            };
        }
        if let Some(at) = vjust {
            text.base.v_align = match line.c_str(at) {
                b"T" => crate::pcb::text::VAlign::Top,
                b"B" => crate::pcb::text::VAlign::Bottom,
                _ => crate::pcb::text::VAlign::Center,
            };
        }
        if layer_num < FIRST_LAYER {
            layer_num = FIRST_LAYER;
        } else if layer_num > LAST_NON_COPPER_LAYER {
            layer_num = LAST_NON_COPPER_LAYER;
        } else if layer_num == LAYER_N_BACK {
            layer_num = SILKSCREEN_N_BACK;
        } else if layer_num == LAYER_N_FRONT || layer_num < LAYER_N_FRONT {
            layer_num = SILKSCREEN_N_FRONT;
        }
        text.layer = leg_layer2new(self.cu_count, layer_num);
        Ok(())
    }

    fn load_3d(&mut self, fp: &mut Footprint) -> Result<(), IoError> {
        let mut model = Model3d { filename: String::new(), offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true };
        let three = |line: &CLine| -> Option<[f64; 3]> {
            let text = from_utf8(line.c_str(2));
            let mut tokens = text.trim().split([' ', '\t']).filter(|t| !t.is_empty());
            let mut value = [0.0; 3];
            for slot in &mut value {
                *slot = tokens.next()?.parse().ok()?;
            }
            Some(value)
        };
        while let Some(line) = self.read_line() {
            if line.testline("Na") {
                model.filename = from_utf8(&line.read_delimited_text_limited(2, 512).0);
            } else if line.testline("Sc") {
                model.scale = three(&line).ok_or_else(|| IoError("Invalid scale values in 3D model".into()))?;
            } else if line.testline("Of") {
                model.offset = three(&line).ok_or_else(|| IoError("Invalid offset values in 3D model".into()))?;
            } else if line.testline("Ro") {
                model.rotation = three(&line).ok_or_else(|| IoError("Invalid rotation values in 3D model".into()))?;
            } else if line.testline("$EndSHAPE3D") {
                fp.models.push(model);
                return Ok(());
            }
        }
        Err(IoError("Missing '$EndSHAPE3D'".into()))
    }
}
