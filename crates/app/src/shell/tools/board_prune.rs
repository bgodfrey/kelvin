// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (pruneObscuredSelectionCandidates) and common/lset.cpp (LSET::SeqStackupTop2Bottom).

use std::collections::HashSet;
use std::hash::Hash;

use kelvin_engine::pcb::layer::{
    B_ADHES, B_CRTYD, B_FAB, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER, EDGE_CUTS, F_ADHES, F_CRTYD, F_FAB, F_MASK, F_PASTE, F_SILKS,
    Lset, MARGIN, PcbLayerId, UNDEFINED_LAYER, USER_1,
};

pub struct Entry<K> {
    pub key: K,
    pub layers: Lset,
    pub parent: Option<K>,
    pub keepout: bool,
}

pub fn stackup_top_to_bottom(set: Lset, selected: PcbLayerId) -> Vec<PcbLayerId> {
    let mut seq = set.seq_of(&[EDGE_CUTS, MARGIN, DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER]);
    seq.extend(set.seq().into_iter().filter(|layer| !layer.is_copper() && layer.0 >= USER_1.0));
    seq.extend(set.seq_of(&[F_FAB, F_SILKS, F_PASTE, F_ADHES, F_MASK, F_CRTYD]));
    seq.extend(set.cu_stack());
    seq.extend(set.seq_of(&[B_CRTYD, B_MASK, B_ADHES, B_PASTE, B_SILKS, B_FAB]));
    if selected != UNDEFINED_LAYER
        && let Some(at) = seq.iter().position(|layer| *layer == selected)
    {
        seq.remove(at);
        seq.insert(0, selected);
    }
    seq
}

struct Slice {
    position: usize,
    opacity: f64,
    entry: usize,
    layer: PcbLayerId,
}

pub fn obscured<K: Copy + Eq + Hash>(
    entries: &[Entry<K>],
    enabled: Lset,
    visible: Lset,
    active: PcbLayerId,
    limit: f64,
    alpha: impl Fn(&Entry<K>, PcbLayerId) -> f64,
) -> Vec<K> {
    if entries.len() < 2 {
        return Vec::new();
    }
    let stack = stackup_top_to_bottom(enabled, active);
    let Some(&top) = stack.first() else { return Vec::new() };
    let mut slices: Vec<Slice> = Vec::new();
    for (entry, item) in entries.iter().enumerate() {
        let shown = item.layers.and(enabled).and(visible);
        for (position, &layer) in stack.iter().enumerate().filter(|(_, layer)| shown.contains(**layer)) {
            let opacity = alpha(item, layer);
            if opacity == 0.0 {
                continue;
            }
            slices.push(Slice { position, opacity: if item.keepout { 0.0 } else { opacity }, entry, layer });
        }
    }
    slices.sort_by(|a, b| a.position.cmp(&b.position).then(b.opacity.total_cmp(&a.opacity)));
    let mut seen: HashSet<K> = HashSet::new();
    let mut removed: Vec<K> = Vec::new();
    let mut stackup_opacity = 0.0_f64;
    let mut last_visible = UNDEFINED_LAYER;
    for slice in &slices {
        let item = &entries[slice.entry];
        if last_visible == UNDEFINED_LAYER {
            stackup_opacity = slice.opacity;
            last_visible = slice.layer;
            seen.insert(item.key);
            continue;
        }
        if slice.layer == top {
            seen.insert(item.key);
        } else {
            let ignored = seen.contains(&item.key) || item.parent.is_some_and(|parent| seen.contains(&parent)) || item.keepout;
            if slice.opacity * (1.0 - stackup_opacity) <= limit && !ignored {
                if !removed.contains(&item.key) {
                    removed.push(item.key);
                }
            } else {
                seen.insert(item.key);
            }
        }
        if slice.layer != last_visible {
            stackup_opacity = (stackup_opacity + slice.opacity * (1.0 - stackup_opacity)).min(1.0);
            last_visible = slice.layer;
        }
    }
    let mut left = entries.len();
    removed.retain(|_| {
        left -= 1;
        left >= 1
    });
    removed
}
