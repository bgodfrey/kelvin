// Port of KiCad 10.0.8 pcbnew/footprint.cpp (SetOrientation, Rotate) with the Rotate methods of pcbnew/pcb_shape.cpp,
// pcbnew/pcb_text.cpp (and KeepUpright), pcbnew/pad.cpp, pcbnew/zone.cpp and pcbnew/pcb_point.h.

use super::footprint::Footprint;
use super::item::Drawing;
use super::text::EdaText;
use super::trigo::{rotate_point_about, EdaAngle, ANGLE_180};

pub fn set_footprint_orientation(footprint: &mut Footprint, angle: EdaAngle, max_error: i32) -> bool {
    let change = angle - footprint.orient;
    if change.degrees() != 0.0 && footprint.drawings.iter().any(|d| !matches!(d, Drawing::Shape(_) | Drawing::Text(_) | Drawing::Dimension(_))) {
        return false;
    }
    footprint.orient = angle;
    footprint.orient.normalize180();
    let centre = footprint.pos;
    for field in &mut footprint.fields {
        field.text.rotate(centre, change);
    }
    for pad in &mut footprint.pads {
        pad.rotate(centre, change);
    }
    for zone in &mut footprint.zones {
        for chain in &mut zone.outline {
            chain.rotate(change, centre);
        }
        for fill in zone.fills.values_mut() {
            for chain in &mut fill.outlines {
                chain.rotate(change, centre);
            }
        }
    }
    for drawing in &mut footprint.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.base.rotate(centre, change, max_error),
            Drawing::Text(text) => text.rotate(centre, change),
            Drawing::Dimension(dimension) => dimension.rotate(centre, change),
            _ => {}
        }
    }
    for point in &mut footprint.points {
        point.pos = rotate_point_about(point.pos, centre, change);
    }
    true
}

fn keep_upright(text: &mut EdaText) {
    if !text.keep_upright {
        return;
    }
    let angle = text.angle.normalized();
    if angle >= ANGLE_180 {
        text.h_align = text.h_align.flipped();
        text.v_align = text.v_align.flipped();
        text.set_text_angle((angle + ANGLE_180).normalized());
    }
}

pub fn rotate_footprint(footprint: &mut Footprint, angle: EdaAngle, max_error: i32) -> bool {
    if angle.degrees() == 0.0 {
        return true;
    }
    if !set_footprint_orientation(footprint, footprint.orient + angle, max_error) {
        return false;
    }
    for field in &mut footprint.fields {
        keep_upright(&mut field.text.base);
    }
    for drawing in &mut footprint.drawings {
        if let Drawing::Text(text) = drawing {
            keep_upright(&mut text.base);
        }
    }
    true
}
