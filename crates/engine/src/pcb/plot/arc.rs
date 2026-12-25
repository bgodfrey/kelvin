// Port of KiCad 10.0.8 pcbnew/pcb_track.cpp (PCB_ARC::GetPosition, GetRadius, GetAngle, GetArcAngleStart,
// IsDegenerated).

use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::calc_arc_center;
use crate::geom::{V2, V2D};

pub struct PcbArc {
    pub start: V2,
    pub mid: V2,
    pub end: V2,
}

impl PcbArc {
    pub fn center(&self) -> V2 {
        calc_arc_center(self.start, self.mid, self.end)
    }

    pub fn radius(&self) -> f64 {
        let center = self.center();
        (self.start - center).to_v2d().euclidean_norm().min(f64::from(i32::MAX) / 2.0)
    }

    pub fn angle(&self) -> EdaAngle {
        let center = self.center().to_v2d();
        let rel = |p: V2| -> V2D { p.to_v2d() - center };
        let angle1 = EdaAngle::from_vector_d(rel(self.mid)) - EdaAngle::from_vector_d(rel(self.start));
        let angle2 = EdaAngle::from_vector_d(rel(self.end)) - EdaAngle::from_vector_d(rel(self.mid));
        angle1.normalized180() + angle2.normalized180()
    }

    pub fn arc_angle_start(&self) -> EdaAngle {
        let pos = self.center().to_v2d();
        EdaAngle::from_vector_d(self.start.to_v2d() - pos).normalized()
    }

    pub fn is_degenerated(&self, threshold: i32) -> bool {
        if self.radius() >= f64::from(i32::MAX) / 2.0 {
            return true;
        }
        (self.mid - self.start).euclidean_norm() < threshold && (self.mid - self.end).euclidean_norm() < threshold
    }
}
