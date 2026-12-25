// Port of KiCad 10.0.8 common/origin_transforms.cpp and pcbnew/pcb_origin_transforms.cpp (ToDisplayAbs, ToDisplayRel), and PCB_BASE_FRAME::GetUserOrigin (pcbnew/pcb_base_frame.cpp): the origin and the axis directions that the board editor shows.

use kelvin_engine::geom::V2;
use kelvin_engine::properties::CoordType;

use super::{State, View};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OriginTransforms {
    pub origin: V2,
    pub invert_x: bool,
    pub invert_y: bool,
}

fn to_display_abs(value: f64, origin: i32, invert: bool) -> f64 {
    let shifted = value - f64::from(origin);
    if invert && shifted != 0.0 { -shifted } else { shifted }
}

fn to_display_rel(value: f64, invert: bool) -> f64 {
    if invert && value != 0.0 { -value } else { value }
}

impl OriginTransforms {
    pub fn to_display_abs(&self, internal: [f64; 2]) -> [f64; 2] {
        [to_display_abs(internal[0], self.origin.x, self.invert_x), to_display_abs(internal[1], self.origin.y, self.invert_y)]
    }

    pub fn to_display_rel(&self, internal: [f64; 2]) -> [f64; 2] {
        [to_display_rel(internal[0], self.invert_x), to_display_rel(internal[1], self.invert_y)]
    }
}

fn from_display_abs(value: f64, origin: i32, invert: bool) -> f64 {
    let flipped = if invert && value != 0.0 { -value } else { value };
    flipped + f64::from(origin)
}

impl OriginTransforms {
    pub fn to_display(&self, value: f64, coord: CoordType) -> f64 {
        match coord {
            CoordType::AbsX => to_display_abs(value, self.origin.x, self.invert_x),
            CoordType::AbsY => to_display_abs(value, self.origin.y, self.invert_y),
            CoordType::RelX => to_display_rel(value, self.invert_x),
            CoordType::RelY => to_display_rel(value, self.invert_y),
            CoordType::NotACoord => value,
        }
    }

    pub fn from_display(&self, value: f64, coord: CoordType) -> f64 {
        match coord {
            CoordType::AbsX => from_display_abs(value, self.origin.x, self.invert_x),
            CoordType::AbsY => from_display_abs(value, self.origin.y, self.invert_y),
            CoordType::RelX => to_display_rel(value, self.invert_x),
            CoordType::RelY => to_display_rel(value, self.invert_y),
            CoordType::NotACoord => value,
        }
    }
}

impl State {
    pub(super) fn display_origin_name(&self) -> Option<&'static str> {
        matches!(self.ui.view, View::Board | View::Footprint).then_some(match self.ui.pcbnew.pcb_display_origin_mode {
            1 => "Drill/place",
            2 => "Grid",
            _ => "Page",
        })
    }

    pub fn display_origin_transforms(&self) -> OriginTransforms {
        match self.ui.view {
            View::Board => self.board_origin_transforms(),
            View::Footprint => {
                let design = self.footprint_editor.board.as_ref().map(|board| &board.design);
                let origin = match (self.ui.pcbnew.pcb_display_origin_mode, design) {
                    (1, Some(design)) => design.aux_origin,
                    (2, Some(design)) => design.grid_origin,
                    _ => V2::ZERO,
                };
                OriginTransforms { origin, invert_x: self.ui.footprint_editor.origin_invert_x_axis, invert_y: self.ui.footprint_editor.origin_invert_y_axis }
            }
            _ => OriginTransforms { origin: V2::ZERO, invert_x: false, invert_y: false },
        }
    }

    pub fn board_origin_transforms(&self) -> OriginTransforms {
        let settings = &self.ui.pcbnew;
        let design = self.board().map(|board| &board.design);
        let origin = match (settings.pcb_display_origin_mode, design) {
            (1, Some(design)) => design.aux_origin,
            (2, Some(design)) => design.grid_origin,
            _ => V2::ZERO,
        };
        OriginTransforms { origin, invert_x: settings.pcb_display_origin_invert_x_axis, invert_y: settings.pcb_display_origin_invert_y_axis }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

#[test]
    fn display_origin_transforms_and_their_round_trip() {
        let cases: &[(&str, [f64; 2], [f64; 2])] = &[
            ("the_display_origin_shifts_and_the_inverted_axis_flips_the_absolute_and_relative_values", [1500.0, 2600.0], [-500.0, 600.0]),
            ("the_display_origin_shifts_and_the_inverted_axis_flips_the_absolute_and_relative_values", [1000.0, 2000.0], [0.0, 0.0]),
        ];
        let transforms = OriginTransforms { origin: V2::new(1000, 2000), invert_x: true, invert_y: false };
        for (label, input, expected) in cases {
            assert_eq!(transforms.to_display_abs(*input), *expected, "{label}");
        }
        let label = "the_display_origin_shifts_and_the_inverted_axis_flips_the_absolute_and_relative_values";
        assert_eq!(transforms.to_display_rel([300.0, 400.0]), [-300.0, 400.0], "{label}");
        let label = "a_displayed_coordinate_converts_back_to_the_internal_one_for_every_coordinate_type";
        let transforms = OriginTransforms { origin: V2::new(1000, 2000), invert_x: true, invert_y: true };
        for coord in [CoordType::AbsX, CoordType::AbsY, CoordType::RelX, CoordType::RelY, CoordType::NotACoord] {
            for internal in [0.0, 1000.0, 2000.0, 2600.0, -750.0] {
                assert_eq!(transforms.from_display(transforms.to_display(internal, coord), coord), internal, "{label} {coord:?} {internal}");
            }
        }
        assert_eq!(transforms.to_display(1500.0, CoordType::AbsX), -500.0, "{label}");
        assert_eq!(transforms.to_display(2600.0, CoordType::AbsY), -600.0, "{label}");
        assert_eq!(transforms.from_display(-500.0, CoordType::AbsX), 1500.0, "{label}");
        assert_eq!(transforms.to_display(5.0, CoordType::NotACoord), 5.0, "{label}");
    }

}
