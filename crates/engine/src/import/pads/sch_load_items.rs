// Port of KiCad 10.0.8 eeschema/sch_io/pads/sch_io_pads.cpp: LoadSchematicFile after the symbols: the wires, the labels,
// the junctions, the off-page connectors, the texts and the graphic lines.

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::common::{FillType, HAlign, LibId, Stroke, VAlign};
use crate::sch::field::FieldId;
use crate::sch::format::ki_round;
use crate::sch::items::{Junction, Line, LineLayer};
use crate::sch::label::{set_spin_style, Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{Symbol, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::text::Text;
use crate::sch::transform::symbol_set_orientation;

use super::super::common::sch_screen::append_symbol;
use super::common::pads_line_style_to_kicad;
use super::pcb_io_pads::from_utf8;
use super::sch_load::{opc_power_style, Loader};
use super::sch_schematic_builder::{compute_label_orientation, PadsSchSchematicBuilder};
use super::sch_symbol_power::build_kicad_power_symbol;
use super::sch_types::{GraphicType, SchSignal, SymbolGraphic, TextItem};

const PADS_SCH_TEXT_HEIGHT_SCALE: f64 = 0.50;
const PADS_SCH_TEXT_WIDTH_SCALE: f64 = 0.46;

use crate::ctext::mils;

fn create_sch_text(text: &TextItem, pos: V2) -> Text {
    let mut sch_text = Text::new(Kiid::random());
    sch_text.text.text = from_utf8(&text.content);
    sch_text.text.pos = pos;

    if text.height > 0 {
        let scaled_size = mils(text.height);
        let char_height = (f64::from(scaled_size) * PADS_SCH_TEXT_HEIGHT_SCALE) as i32;
        let char_width = (f64::from(scaled_size) * PADS_SCH_TEXT_WIDTH_SCALE) as i32;
        sch_text.text.set_text_size(V2::new(char_width, char_height), true);
    }
    if text.width_factor > 0 {
        sch_text.text.thickness = mils(text.width_factor);
    }

    let just_val = text.justification;
    let (v_group, h_code) = if just_val >= 8 {
        (2, just_val - 8)
    } else if just_val >= 2 {
        (1, just_val - 2)
    } else {
        (0, just_val)
    };
    sch_text.text.h_align = match h_code {
        1 => HAlign::Right,
        4 => HAlign::Center,
        _ => HAlign::Left,
    };
    sch_text.text.v_align = match v_group {
        1 => VAlign::Top,
        2 => VAlign::Center,
        _ => VAlign::Bottom,
    };
    if text.rotation != 0 {
        sch_text.text.angle = f64::from(text.rotation) * 90.0;
    }
    sch_text
}

fn compute_power_orientation(loader: &Loader, opc_id: &str, signals: &[SchSignal], opc_pos: V2, pin_up: bool) -> i32 {
    let opc_ref = format!("@@@O{opc_id}");
    let mut adj_pos = opc_pos;
    let mut found = false;

    'signals: for signal in signals {
        for wire in &signal.wires {
            if wire.vertices.len() < 2 {
                continue;
            }
            if wire.endpoint_a == opc_ref {
                let vertex = wire.vertices[1];
                adj_pos = loader.kicad_point(vertex.x, vertex.y);
                found = true;
                break 'signals;
            }
            if wire.endpoint_b == opc_ref {
                let last = wire.vertices.len() - 1;
                let vertex = wire.vertices[last - 1];
                adj_pos = loader.kicad_point(vertex.x, vertex.y);
                found = true;
                break 'signals;
            }
        }
    }

    if !found {
        return SYM_ORIENT_0;
    }

    let dx = adj_pos.x - opc_pos.x;
    let dy = adj_pos.y - opc_pos.y;
    if dx.abs() >= dy.abs() {
        if dx > 0 {
            if pin_up { SYM_ORIENT_90 } else { SYM_ORIENT_270 }
        } else if pin_up {
            SYM_ORIENT_270
        } else {
            SYM_ORIENT_90
        }
    } else if dy > 0 {
        if pin_up { SYM_ORIENT_0 } else { SYM_ORIENT_180 }
    } else if pin_up {
        SYM_ORIENT_180
    } else {
        SYM_ORIENT_0
    }
}

impl Loader<'_> {
    fn connector_label(&self, reference: &str, vertex: V2, adjacent: V2) -> Label {
        let mut label = Label::new(LabelKind::Local);
        label.text.text = from_utf8(reference);
        label.text.pos = vertex;
        let label_size = mils(50);
        label.text.set_text_size(V2::new(label_size, label_size), true);
        set_spin_style(&mut label.text, compute_label_orientation(vertex, adjacent), false);
        label
    }

    pub(super) fn place_wires_and_connectors(
        &mut self,
        sch_builder: &PadsSchSchematicBuilder,
        connector_base_refs: &BTreeSet<String>,
        sheet_nums: &[i32],
    ) {
        let parser = self.parser;

        let mut power_signal_names: BTreeSet<String> = BTreeSet::new();
        for opc in &parser.off_page_connectors {
            if opc.signal_name.is_empty() {
                continue;
            }
            if !opc_power_style(parser, opc).is_empty() {
                power_signal_names.insert(opc.signal_name.clone());
            }
        }

        let mut signal_opc_ids: BTreeSet<String> = BTreeSet::new();
        for opc in &parser.off_page_connectors {
            if opc.signal_name.is_empty() || power_signal_names.contains(&opc.signal_name) {
                continue;
            }
            signal_opc_ids.insert(format!("@@@O{}", opc.id));
        }

        let mut pwr_index = 1;

        for &sheet_num in sheet_nums {
            let screen_index = self.contexts[&sheet_num].screen;
            let ctx_path = self.contexts[&sheet_num].path.clone();
            let sheet_signals = parser.get_signals_on_sheet(sheet_num);

            let mut items: Vec<SchItem> = Vec::new();

            for signal in &sheet_signals {
                for wire in &signal.wires {
                    if wire.vertices.len() < 2 {
                        continue;
                    }
                    for [from, to] in wire.vertices.array_windows() {
                        let start = self.kicad_point(from.x, from.y);
                        let end = self.kicad_point(to.x, to.y);
                        if start == end {
                            continue;
                        }
                        items.push(SchItem::Line(Line { endings: Default::default(),
                            layer: LineLayer::Wire,
                            start,
                            end,
                            stroke: Stroke::new(0, crate::sch::common::LineStyle::Default),
                            uuid: Kiid::random(),
                        }));
                    }
                }
            }

            for signal in &sheet_signals {
                for wire in &signal.wires {
                    if wire.vertices.len() < 2 {
                        continue;
                    }
                    if let Some(dot_pos) = wire.endpoint_a.find('.').filter(|_| !wire.endpoint_a.contains("@@@")) {
                        if connector_base_refs.contains(&wire.endpoint_a[..dot_pos]) {
                            let first = wire.vertices[0];
                            let adjacent = wire.vertices[1];
                            let label = self.connector_label(
                                &wire.endpoint_a,
                                self.kicad_point(first.x, first.y),
                                self.kicad_point(adjacent.x, adjacent.y),
                            );
                            items.push(SchItem::Label(label));
                        }
                    }
                    if let Some(dot_pos) = wire.endpoint_b.find('.').filter(|_| !wire.endpoint_b.contains("@@@")) {
                        if connector_base_refs.contains(&wire.endpoint_b[..dot_pos]) {
                            let last = wire.vertices.len() - 1;
                            let end = wire.vertices[last];
                            let adjacent = wire.vertices[last - 1];
                            let label = self.connector_label(
                                &wire.endpoint_b,
                                self.kicad_point(end.x, end.y),
                                self.kicad_point(adjacent.x, adjacent.y),
                            );
                            items.push(SchItem::Label(label));
                        }
                    }
                }
            }

            for dot in &parser.tied_dots {
                if dot.sheet_number != sheet_num {
                    continue;
                }
                items.push(SchItem::Junction(Junction {
                    position: self.kicad_point(dot.position.x, dot.position.y),
                    diameter: 0,
                    color: crate::sch::common::Color::UNSPECIFIED,
                    uuid: Kiid::random(),
                }));
            }

            sch_builder.create_net_labels(&sheet_signals, &mut items, &signal_opc_ids, &power_signal_names);

            self.screens[screen_index].screen.items.extend(items);

            for opc in &parser.off_page_connectors {
                if opc.source_sheet != sheet_num || opc.signal_name.is_empty() {
                    continue;
                }
                let power_style = opc_power_style(parser, opc);
                if power_style.is_empty() {
                    continue;
                }

                let pos = self.kicad_point(opc.position.x, opc.position.y);
                let power_symbol = build_kicad_power_symbol(&power_style);
                let mut symbol = Symbol::new();
                symbol.lib_id = LibId { lib_nickname: "power".to_string(), item_name: from_utf8(&power_style) };
                symbol.update_pins(Some(&power_symbol));
                symbol.move_by(pos);
                symbol.unit = 1;

                let pin_up = power_style == "VCC" || power_style == "PWR_TRIANGLE";
                let orient = compute_power_orientation(self, &opc.id.to_string(), &sheet_signals, pos, pin_up);
                symbol_set_orientation(&mut symbol, orient);

                let mut net_name = from_utf8(&opc.signal_name);
                if let Some(rest) = net_name.strip_prefix('/') {
                    net_name = format!("~{{{rest}}}");
                }
                let value = symbol.field_mut(FieldId::Value);
                value.set_text(&net_name);
                value.text.visible = true;

                set_ref(&mut symbol, &ctx_path, &format!("#PWR{pwr_index:04}"), false);
                pwr_index += 1;
                symbol.field_mut(FieldId::Reference).text.visible = false;

                append_symbol(&mut self.screens[screen_index].screen, symbol, power_symbol);
            }
        }
    }

    fn screen_for_sheet(&self, sheet_number: i32) -> usize {
        match self.contexts.get(&sheet_number) {
            Some(ctx) => ctx.screen,
            None => self.contexts.values().next().expect("a sheet exists").screen,
        }
    }

    pub(super) fn place_texts_and_lines(&mut self) {
        let parser = self.parser;
        if self.contexts.is_empty() {
            return;
        }

        for text_item in &parser.text_items {
            if text_item.content.is_empty() {
                continue;
            }
            let screen = self.screen_for_sheet(text_item.sheet_number);
            let pos = self.kicad_point(text_item.position.x, text_item.position.y);
            self.screens[screen].screen.items.push(SchItem::Text(create_sch_text(text_item, pos)));
        }

        for lines_item in &parser.lines_items {
            if lines_item.name == parser.parameters.border_template {
                continue;
            }
            let screen = self.screen_for_sheet(lines_item.sheet_number);
            let (ox, oy) = (lines_item.origin.x, lines_item.origin.y);

            for prim in &lines_item.primitives {
                let items = self.primitive_items(prim, ox, oy);
                self.screens[screen].screen.items.extend(items);
            }

            for text_item in &lines_item.texts {
                if text_item.content.is_empty() {
                    continue;
                }
                let pos = self.kicad_point(ox + text_item.position.x, oy + text_item.position.y);
                self.screens[screen].screen.items.push(SchItem::Text(create_sch_text(text_item, pos)));
            }
        }
    }

    fn primitive_items(&self, prim: &SymbolGraphic, ox: f64, oy: f64) -> Vec<SchItem> {
        let stroke_width = if prim.line_width > 0.0 { mils(ki_round(prim.line_width)) } else { 0 };
        let line_style = pads_line_style_to_kicad(prim.line_style);
        let stroke = || Stroke::new(stroke_width, line_style);
        let mut items = Vec::new();

        if prim.graphic_type == GraphicType::Circle {
            let center = self.kicad_point(ox + prim.center.x, oy + prim.center.y);
            let radius = mils(ki_round(prim.radius));
            let mut circle = Shape::new(ShapeKind::Circle, Kiid::random());
            circle.start = center;
            circle.end = V2::new(center.x + radius, center.y);
            circle.stroke = stroke();
            if prim.filled {
                circle.fill.kind = FillType::Outline;
            }
            items.push(SchItem::Shape(circle));
        } else if prim.graphic_type == GraphicType::Rectangle && prim.points.len() == 2 {
            let pos = self.kicad_point(ox + prim.points[0].coord.x, oy + prim.points[0].coord.y);
            let end = self.kicad_point(ox + prim.points[1].coord.x, oy + prim.points[1].coord.y);
            let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::random());
            rect.start = pos;
            rect.end = end;
            rect.stroke = stroke();
            if prim.filled {
                rect.fill.kind = FillType::Outline;
            }
            items.push(SchItem::Shape(rect));
        } else if prim.points.len() >= 2 {
            for p in 0..prim.points.len() - 1 {
                let start = self.kicad_point(ox + prim.points[p].coord.x, oy + prim.points[p].coord.y);
                let end = self.kicad_point(ox + prim.points[p + 1].coord.x, oy + prim.points[p + 1].coord.y);
                if start == end {
                    continue;
                }

                if let Some(arc_data) = prim.points[p].arc {
                    let cx = (arc_data.bbox_x1 + arc_data.bbox_x2) / 2.0;
                    let cy = (arc_data.bbox_y1 + arc_data.bbox_y2) / 2.0;
                    let center = self.kicad_point(ox + cx, oy + cy);

                    let sx = f64::from(start.x - center.x);
                    let sy = f64::from(start.y - center.y);
                    let ex = f64::from(end.x - center.x);
                    let ey = f64::from(end.y - center.y);
                    let radius = (sx * sx + sy * sy).sqrt();

                    let mx = sx + ex;
                    let my = sy + ey;
                    let mlen = (mx * mx + my * my).sqrt();

                    let mut mid_pt = if mlen > 0.001 {
                        V2::new(center.x + (radius * mx / mlen) as i32, center.y + (radius * my / mlen) as i32)
                    } else {
                        V2::new(
                            center.x + (-sy * radius / radius.max(1.0)) as i32,
                            center.y + (sx * radius / radius.max(1.0)) as i32,
                        )
                    };
                    if arc_data.angle < 0.0 {
                        mid_pt = V2::new(2 * center.x - mid_pt.x, 2 * center.y - mid_pt.y);
                    }

                    let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
                    arc.set_arc_geometry(start, mid_pt, end);
                    arc.stroke = stroke();
                    if prim.filled {
                        arc.fill.kind = FillType::Outline;
                    }
                    items.push(SchItem::Shape(arc));
                } else {
                    items.push(SchItem::Line(Line { endings: Default::default(), layer: LineLayer::Notes, start, end, stroke: stroke(), uuid: Kiid::random() }));
                }
            }
        }
        items
    }
}
