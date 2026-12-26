// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (loadFigures, loadTexts,
// loadDocumentationSymbols, loadShapeVertices, loadFigure, getKiCadSchText, applyTransform).

use crate::io_error::IoError;
use crate::geom::eda_angle::{EdaAngle, ANGLE_0};
use crate::geom::trigo::rotate_point_around;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{LineStyle, Stroke};
use crate::sch::items::{Line, LineLayer};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text as SchText;

use super::archive::Result;
use super::archive_items::{Figure, Text};
use super::archive_parser::{Vertex, VertexType};
use super::sch_load::SchLoad;
use super::sch_loader_symdef::TextKind;

#[derive(Clone, Copy)]
struct Placement {
    move_vector: V2,
    rotation: EdaAngle,
    scaling_factor: f64,
    transform_centre: V2,
    mirror_invert: bool,
}

const IDENTITY: Placement =
    Placement { move_vector: V2::ZERO, rotation: ANGLE_0, scaling_factor: 1.0, transform_centre: V2::ZERO, mirror_invert: false };

impl SchLoad<'_> {
    pub(super) fn load_figures(&mut self) -> Result<()> {
        let figures: Vec<Figure> = self.l.a.schematic.figures.values().cloned().collect();
        for fig in &figures {
            self.load_figure(fig, &fig.layer_id, IDENTITY)?;
        }
        Ok(())
    }

    pub(super) fn load_texts(&mut self) -> Result<()> {
        let texts: Vec<Text> = self.l.a.schematic.texts.values().cloned().collect();
        for txt in &texts {
            let ki_txt = self.get_kicad_sch_text(txt);
            self.load_item_onto_kicad_sheet(&txt.layer_id, SchItem::Text(ki_txt))?;
        }
        Ok(())
    }

    pub(super) fn load_documentation_symbols(&mut self) -> Result<()> {
        let doc_syms: Vec<_> = self.l.a.schematic.documentation_symbols.values().cloned().collect();
        for doc_sym in doc_syms {
            let Some(doc_sym_def) = self.l.a.library.symbol_definitions.get(&doc_sym.symdef_id).cloned() else {
                self.log.error(&format!(
                    "Documentation Symbol '{}' refers to symbol definition ID '{}' which does not exist in the library. The symbol was not loaded.",
                    doc_sym.id, doc_sym.symdef_id
                ));
                continue;
            };
            let centre_of_transform = self.l.get_kicad_point(doc_sym_def.base.origin.v2());
            let placement = Placement {
                move_vector: self.l.get_kicad_point(doc_sym.origin.v2()) - centre_of_transform,
                rotation: self.l.get_angle(doc_sym.orient_angle),
                scaling_factor: doc_sym.scale_ratio_numerator as f64 / doc_sym.scale_ratio_denominator as f64,
                transform_centre: centre_of_transform,
                mirror_invert: doc_sym.mirror,
            };
            for fig in doc_sym_def.base.figures.values() {
                self.load_figure(fig, &doc_sym.layer_id, placement)?;
            }
            for txt in doc_sym_def.base.texts.values() {
                let mut txt = txt.clone();
                txt.mirror = if txt.mirror { !placement.mirror_invert } else { placement.mirror_invert };
                txt.orient_angle = doc_sym.orient_angle - txt.orient_angle;
                let mut ki_txt = self.get_kicad_sch_text(&txt);
                let new_position = apply_transform(ki_txt.text.pos, placement);
                let scale = placement.scaling_factor;
                let new_txt_width = ki_round(f64::from(ki_txt.text.size.x) * scale);
                let new_txt_height = ki_round(f64::from(ki_txt.text.size.y) * scale);
                let new_txt_thickness = ki_round(f64::from(ki_txt.text.thickness) * scale);
                ki_txt.text.pos = new_position;
                ki_txt.text.set_text_size(V2::new(new_txt_width, new_txt_height), true);
                ki_txt.text.thickness = new_txt_thickness;
                self.load_item_onto_kicad_sheet(&doc_sym.layer_id, SchItem::Text(ki_txt))?;
            }
        }
        Ok(())
    }

    fn load_figure(&mut self, figure: &Figure, cadstar_sheet_id_override: &str, placement: Placement) -> Result<()> {
        self.load_shape_vertices(&figure.shape.vertices, &figure.line_code_id, cadstar_sheet_id_override, placement)?;
        for cutout in &figure.shape.cutouts {
            self.load_shape_vertices(&cutout.vertices, &figure.line_code_id, cadstar_sheet_id_override, placement)?;
        }
        Ok(())
    }

    fn load_shape_vertices(&mut self, vertices: &[Vertex], line_code_id: &str, cadstar_sheet_id: &str, placement: Placement) -> Result<()> {
        let line_width = ki_round(f64::from(self.l.get_line_thickness(line_code_id)) * placement.scaling_factor);
        let line_style = self.l.get_line_style(line_code_id);
        let mut prev = vertices.first().ok_or_else(|| IoError::new("invalid vector subscript"))?;
        for cur in &vertices[1..] {
            let point_transform = |v: V2| apply_transform(self.l.get_kicad_point(v), placement);
            let transformed_start_point = point_transform(prev.end.v2());
            let transformed_end_point = point_transform(cur.end.v2());
            let item = if cur.type_ == VertexType::Point {
                SchItem::Line(Line { endings: Default::default(),
                    layer: LineLayer::Notes,
                    start: transformed_start_point,
                    end: transformed_end_point,
                    stroke: Stroke::new(line_width, line_style),
                    uuid: Kiid::random(),
                })
            } else {
                let temp_arc = cur.build_arc(transformed_start_point, &point_transform);
                let mut arc_shape = Shape::new(ShapeKind::Arc, Kiid::random());
                arc_shape.stroke = Stroke::new(line_width, LineStyle::Default);
                arc_shape.set_arc_geometry(temp_arc.p0(), temp_arc.arc_mid(), temp_arc.p1());
                SchItem::Shape(arc_shape)
            };
            self.load_item_onto_kicad_sheet(cadstar_sheet_id, item)?;
            prev = cur;
        }
        Ok(())
    }

    fn get_kicad_sch_text(&self, cadstar_text_element: &Text) -> SchText {
        let mut ki_txt = SchText::new(Kiid::random());
        ki_txt.text.pos = self.l.get_kicad_point(cadstar_text_element.position.v2());
        ki_txt.text.text = cadstar_text_element.text.clone();
        self.l.apply_text_settings(
            &mut ki_txt.text,
            TextKind::Text,
            &cadstar_text_element.text_code_id,
            cadstar_text_element.alignment,
            cadstar_text_element.orient_angle,
            cadstar_text_element.mirror,
        );
        ki_txt
    }
}

fn apply_transform(point: V2, placement: Placement) -> V2 {
    let mut ret_val = point;
    let centre = placement.transform_centre;
    if placement.scaling_factor != 1.0 {
        ret_val -= centre;
        ret_val.x = ki_round(f64::from(ret_val.x) * placement.scaling_factor);
        ret_val.y = ki_round(f64::from(ret_val.y) * placement.scaling_factor);
        ret_val += centre;
    }
    if placement.mirror_invert {
        ret_val.x = 2 * centre.x - ret_val.x;
    }
    if !placement.rotation.is_zero() {
        rotate_point_around(&mut ret_val, centre, placement.rotation);
    }
    if placement.move_vector != V2::ZERO {
        ret_val += placement.move_vector;
    }
    ret_val
}
