// Port of KiCad 10.0.8 common/jobs/job.h (JOB_PARAM_LSEQ) and pcbnew/pcbnew_jobs_handler.cpp (convertLayerArg).

use std::collections::BTreeMap;

use crate::pcb::board::Board;
use crate::pcb::layer::*;

use super::params::LayerRef;

impl LayerRef {
    pub fn layer(&self) -> Option<PcbLayerId> {
        match self {
            LayerRef::Name(name) => PcbLayerId::name_to_layer(name),
            LayerRef::Id(id) => Some(PcbLayerId(*id as i32)).filter(|layer| *layer != UNDEFINED_LAYER),
        }
    }
}

pub fn all_layers_mask() -> Lset {
    let mut set = Lset::all_cu();
    for layer in (1..PCB_LAYER_ID_COUNT).step_by(2) {
        set.set(PcbLayerId(layer));
    }
    set
}

pub fn convert_layer_arg(text: &str, board: Option<&Board>) -> (Vec<PcbLayerId>, Vec<String>) {
    let all = all_layers_mask();
    let mut user_masks: BTreeMap<String, Lset> = BTreeMap::new();
    let mut masks: BTreeMap<String, Lset> = BTreeMap::new();
    let mut gui_masks: BTreeMap<String, Lset> = BTreeMap::new();
    for layer in all.seq() {
        if let Some(board) = board {
            user_masks.insert(board.layer_name(layer), Lset::of(&[layer]));
        }
        masks.insert(layer.name(), Lset::of(&[layer]));
        gui_masks.insert(layer.standard_name(), Lset::of(&[layer]));
    }
    masks.insert("*".to_string(), all);
    masks.insert("*.Cu".to_string(), Lset::all_cu());
    masks.insert("*In.Cu".to_string(), Lset::internal_cu());
    masks.insert("F&B.Cu".to_string(), Lset::of(&[F_CU, B_CU]));
    masks.insert("*.Adhes".to_string(), Lset::of(&[B_ADHES, F_ADHES]));
    masks.insert("*.Paste".to_string(), Lset::of(&[B_PASTE, F_PASTE]));
    masks.insert("*.Mask".to_string(), Lset::of(&[B_MASK, F_MASK]));
    masks.insert("*.SilkS".to_string(), Lset::of(&[B_SILKS, F_SILKS]));
    masks.insert("*.Fab".to_string(), Lset::of(&[B_FAB, F_FAB]));
    masks.insert("*.CrtYd".to_string(), Lset::of(&[B_CRTYD, F_CRTYD]));
    gui_masks.insert("*.Adhesive".to_string(), Lset::of(&[B_ADHES, F_ADHES]));
    gui_masks.insert("*.Silkscreen".to_string(), Lset::of(&[B_SILKS, F_SILKS]));
    gui_masks.insert("*.Courtyard".to_string(), Lset::of(&[B_CRTYD, F_CRTYD]));

    let mut layers = Vec::new();
    let mut invalid = Vec::new();
    if text.is_empty() {
        return (layers, invalid);
    }
    let mut tokens: Vec<&str> = text.split(',').collect();
    if tokens.len() > 1 && tokens.last() == Some(&"") {
        tokens.pop();
    }
    for token in tokens {
        let token = token.trim_matches(|c: char| c.is_ascii_whitespace());
        match user_masks.get(token).or_else(|| masks.get(token)).or_else(|| gui_masks.get(token)) {
            Some(set) => layers.extend(set.seq()),
            None => invalid.push(token.to_string()),
        }
    }
    (layers, invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_groups_resolve_in_layer_order() {
        let (layers, invalid) = convert_layer_arg("F.Cu, *.Mask,B.Silkscreen,Nope", None);
        assert_eq!(layers, vec![F_CU, F_MASK, B_MASK, B_SILKS]);
        assert_eq!(invalid, vec!["Nope".to_string()]);
    }

    #[test]
    fn a_job_layer_is_a_name_or_an_id() {
        let layers = [LayerRef::Name("B.Cu".into()), LayerRef::Id(0), LayerRef::Id(-1), LayerRef::Name("X".into())].map(|reference| reference.layer());
        assert_eq!(layers, [Some(B_CU), Some(F_CU), None, None]);
    }
}
