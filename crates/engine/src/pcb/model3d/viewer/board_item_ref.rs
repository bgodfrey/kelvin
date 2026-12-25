// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes2D/object_2d.cpp (OBJECT_2D::GetBoardItem): the board
// item that a 2D layer object belongs to.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardItemRef {
    Footprint(u32),
    Pad { footprint: u32, pad: u32 },
    Field(u32),
    Track(u32),
    Zone(u32),
    Other,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemRuns {
    starts: Vec<(usize, BoardItemRef)>,
}

impl ItemRuns {
    pub fn mark(&mut self, first_object: usize, item: BoardItemRef) {
        self.starts.push((first_object, item));
    }

    pub fn item_at(&self, object: usize) -> Option<BoardItemRef> {
        let after = self.starts.partition_point(|(first, _)| *first <= object);
        after.checked_sub(1).map(|index| self.starts[index].1)
    }
}
