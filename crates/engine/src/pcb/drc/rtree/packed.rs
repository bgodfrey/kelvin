// Port of KiCad 11.0.0-rc1 libs/kimath/include/geometry/rtree/packed_rtree.h and rtree_node.h.

use super::{Inserted, LayerPair, PendingRect};
use crate::geom::rtree::packed::packed_order;

fn rank(entries: &[PendingRect], keep: impl Fn(u32) -> bool, ranks: &mut [usize]) {
    let filtered: Vec<_> = entries.iter().copied().filter(|entry| keep(entry.2)).collect();
    for (position, index) in packed_order(&filtered).into_iter().enumerate() {
        ranks[filtered[index].2 as usize] = position;
    }
}

impl Inserted {
    pub(in crate::pcb::drc) fn packed_order(&self, pairs: &mut Vec<(LayerPair, u32, u32)>, on_board: impl Fn(u32) -> bool) {
        pairs.retain(|&(_, a, _)| on_board(a));
        let mut refs = vec![0; self.rects.iter().map(Vec::len).sum()];
        let mut targets = vec![0; refs.len()];
        let mut ranked = vec![(false, false); self.rects.len()];
        for group in pairs.chunk_by_mut(|a, b| a.0 == b.0) {
            let ((from, to), _, _) = group[0];
            let (a, b) = (from.0 as usize, to.0 as usize);
            if !ranked[a].0 {
                rank(&self.rects[a], &on_board, &mut refs);
                ranked[a].0 = true;
            }
            if !ranked[b].1 {
                rank(&self.rects[b], |_| true, &mut targets);
                ranked[b].1 = true;
            }
            group.sort_unstable_by_key(|&(_, i, j)| (refs[i as usize], targets[j as usize]));
        }
    }
}
