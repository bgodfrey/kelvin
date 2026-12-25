use crate::geom::V2;
use crate::pcb::footprint::Footprint;
use crate::pcb::trigo::{EdaAngle, rotate_point};

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    origin: V2,
    angle: EdaAngle,
}

impl Frame {
    pub(crate) fn of(footprint: &Footprint) -> Frame {
        Frame { origin: footprint.pos, angle: footprint.orient }
    }

    pub(crate) fn whole_board() -> Frame {
        Frame { origin: V2::default(), angle: EdaAngle::default() }
    }

    pub(crate) fn local(&self, at: V2) -> V2 {
        rotate_point(at - self.origin, -self.angle)
    }

    pub(crate) fn board(&self, at: V2) -> V2 {
        rotate_point(at, self.angle) + self.origin
    }
}
