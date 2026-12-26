// Port of KiCad 11.0.0-rc1 pcbnew/plot_brditems_plotter.cpp (line endings of BRDITEMS_PLOTTER::PlotShape).
use crate::geom::V2D;
use crate::pcb::line_ending::{Body, EndingStyle};
use crate::pcb::shape::EdaShape;
use crate::plot::plotter::PlotData;
use crate::plot::{FillT, PlotFormat};

use super::brditems::BrdItemsPlotter;

impl BrdItemsPlotter<'_> {
    pub(super) fn plot_open_body(&mut self, shape: &EdaShape, thickness: i32, data: PlotData) {
        let max_error = self.board.design.max_error;
        match shape.open_body(thickness, max_error) {
            Some(Body::Segment(start, end)) => self.out.p().thick_segment(start, end, thickness, data),
            Some(Body::Arc { center, start_angle, angle, radius }) => {
                self.out.p().thick_arc(V2D::from(center), start_angle, angle, f64::from(radius), thickness, data)
            }
            Some(Body::Curve(curve)) if self.format == PlotFormat::Svg => {
                let [start, c1, c2, end] = curve.map(V2D::round);
                self.out.p().bezier_curve(start, c1, c2, end, max_error, thickness)
            }
            Some(Body::Curve(curve)) => {
                for pair in EdaShape::curve_polyline(curve, max_error).windows(2) {
                    self.out.p().thick_segment(pair[0], pair[1], thickness, data);
                }
            }
            Some(Body::Polyline(points)) => {
                for pair in points.windows(2) {
                    self.out.p().thick_segment(pair[0], pair[1], thickness, data);
                }
            }
            Some(Body::Nothing) | None => {}
        }
    }

    pub(super) fn plot_line_endings(&mut self, shape: &EdaShape, thickness: i32, data: PlotData) {
        for placed in shape.placed_endings(thickness, self.board.design.max_error) {
            let polygon = placed.ending.polygon(placed.point, placed.tangent, thickness);
            let stroke = placed.ending.stroke_width;
            let (fill, width) = match placed.ending.style {
                EndingStyle::ArrowOpen => (FillT::NoFill, if stroke > 0 { stroke } else { thickness }),
                _ => (FillT::FilledShape, stroke.max(0)),
            };
            self.out.p().plot_poly(&polygon, fill, width, data);
        }
    }
}
