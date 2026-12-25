use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Slot {
    pub(super) code: u32,
    pub(super) start: u32,
}

impl Slot {
    pub(super) const EMPTY: Slot = Slot { code: 0, start: 0 };

    pub(super) fn of(LayerId(layer): LayerId, prims: &Range<u32>, tris: &Range<u32>) -> Slot {
        match (prims.len(), tris.len()) {
            (0, 0) => Slot { code: layer, start: 0 },
            (1, 0) => Slot { code: layer | ONE_PRIM, start: prims.start },
            (0, 1) => Slot { code: layer | ONE_TRI, start: tris.start },
            _ => Slot { code: layer | LISTED, start: 0 },
        }
    }

    pub(super) fn layer(self) -> LayerId {
        LayerId(self.code & !FORM)
    }

    pub(super) fn listed(self) -> bool {
        self.code & FORM == LISTED
    }
}

#[derive(Clone, Copy)]
pub(super) struct EmphasisByte {
    pub(super) word: u32,
    pub(super) shift: u32,
}

impl EmphasisByte {
    pub(super) fn of(id: u32) -> EmphasisByte {
        EmphasisByte { word: id / 4, shift: (id % 4) * 8 }
    }

    pub(super) fn read(self, words: &[u32]) -> u32 {
        words.get(self.word as usize).map_or(0, |word| self.extract(*word))
    }

    pub(super) fn extract(self, word: u32) -> u32 {
        (word >> self.shift) & 0xFF
    }

    pub(super) fn replaced(self, word: u32, code: u32) -> u32 {
        (word & !(0xFF << self.shift)) | (code << self.shift)
    }
}
