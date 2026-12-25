// Port of KiCad 10.0.8 pcbnew/footprint.cpp FOOTPRINT::ApplyDefaultSettings with the StyleFromSettings of pcbnew/pcb_text.cpp, pcb_textbox.cpp, pcb_shape.cpp, pcb_dimension.cpp and pcb_barcode.cpp.

use serde_json::Value;

use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::text::EdaText;
use crate::project::Project;

use super::pcb_dimension::measurement_defaults;
use super::pcb_draw::line_thickness;
use super::pcb_text::{is_back_layer, text_defaults};
use super::setup::STYLE_FLAGS;

#[derive(Clone, Copy, Default)]
pub(super) struct StyleFlags {
    pub fields: bool,
    pub text: bool,
    pub shapes: bool,
    pub dimensions: bool,
    pub barcodes: bool,
}

pub(super) fn style_flags(project: Option<&Project>) -> StyleFlags {
    let read = |index: usize| {
        let key = format!("board.design_settings.defaults.{}", STYLE_FLAGS[index].1);
        project.and_then(|project| project.file.get(&key)).and_then(Value::as_bool).unwrap_or(false)
    };
    StyleFlags { fields: read(0), text: read(1), shapes: read(2), dimensions: read(3), barcodes: read(4) }
}

pub(super) fn style_text(base: &mut EdaText, layer: PcbLayerId, board: &Board, project: Option<&Project>) {
    let defaults = text_defaults(project, layer);
    base.size = defaults.size;
    base.stroke_width = defaults.thickness;
    base.italic = defaults.italic;
    base.keep_upright = defaults.upright;
    base.mirrored = is_back_layer(board, layer);
}

pub(super) fn apply_default_settings(footprint: &mut Footprint, board: &Board, project: Option<&Project>, flags: StyleFlags) {
    if flags.fields {
        for field in &mut footprint.fields {
            style_text(&mut field.text.base, field.text.layer, board, project);
        }
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Text(text) if flags.text => {
                style_text(&mut text.base, text.layer, board, project);
            }
            Drawing::TextBox(text_box) if flags.text => {
                let layer = text_box.layer;
                text_box.shape.stroke.width = line_thickness(project, layer);
                style_text(&mut text_box.text, layer, board, project);
            }
            Drawing::Shape(shape) if flags.shapes && !shape.layer.is_copper() => {
                shape.base.stroke.width = line_thickness(project, shape.layer);
            }
            Drawing::Dimension(dimension) if flags.dimensions => {
                let layer = dimension.text.layer;
                style_text(&mut dimension.text.base, layer, board, project);
                dimension.line_thickness = line_thickness(project, layer);
                measurement_defaults(project).apply(dimension);
                dimension.update();
            }
            Drawing::Barcode(barcode) if flags.barcodes => {
                barcode.text_size = text_defaults(project, barcode.layer).size.y;
            }
            _ => {}
        }
    }
}
