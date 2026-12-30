use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde_json::Value;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::Violation;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::pcb::units::mm_to_iu;

use super::super::CommandError;
use super::super::args::Args;

const LASER_SHARE: u32 = 30;
const DRILLED_SHARE: u32 = 60;
const KEYS: [&str; 4] = ["layers", "diameter_mm", "drill_mm", "micro"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::core) struct Blind {
    pub(in crate::core) low: usize,
    pub(in crate::core) high: usize,
    pub(in crate::core) diameter: i32,
    pub(in crate::core) drill: i32,
    laser: bool,
}

impl Blind {
    pub(in crate::core) fn through(layers: usize, diameter: i32, drill: i32) -> Blind {
        Blind { low: 0, high: layers - 1, diameter, drill, laser: false }
    }

    pub(super) fn holds(&self, layer: usize) -> bool {
        self.layers().contains(&layer)
    }

    pub(in crate::core) fn layers(&self) -> RangeInclusive<usize> {
        self.low..=self.high
    }

    pub(super) fn meets(&self, other: &Blind) -> RangeInclusive<usize> {
        self.low.max(other.low)..=self.high.min(other.high)
    }

    pub(super) fn follows(&self, before: usize, layer: usize) -> bool {
        if layer > before { self.low == layer } else { self.high == layer }
    }

    pub(super) fn ends(&self, before: usize, layer: usize) -> bool {
        if layer > before { self.high == layer } else { self.low == layer }
    }

    pub(super) fn price(&self, through: u32) -> u32 {
        through / 100 * if self.laser { LASER_SHARE } else { DRILLED_SHARE }
    }

    pub(super) fn cheapest(all: &[Blind], through: u32) -> u32 {
        all.iter().map(|blind| blind.price(through)).fold(through, u32::min)
    }

    pub(in crate::core) fn via(&self, layers: &[PcbLayerId], at: V2, net: i32) -> Via {
        let via_type = match (self.low == 0, self.high + 1 == layers.len()) {
            _ if self.laser => ViaType::Micro,
            (true, true) => ViaType::Through,
            (false, false) => ViaType::Buried,
            _ => ViaType::Blind,
        };
        let mut via = Via { pos: at, net, via_type, ..Via::new() };
        via.padstack.copper_layer_mut(crate::pcb::layer::F_CU).shape.size = V2::new(self.diameter, self.diameter);
        via.padstack.drill.start = layers[self.low];
        via.padstack.drill.end = layers[self.high];
        via.padstack.drill.size = V2::new(self.drill, self.drill);
        via.padstack.drill.is_filled = self.laser.then_some(true);
        via
    }

    fn given(entry: &Value, layers: &[PcbLayerId], board: &Board) -> Result<Blind, String> {
        let fields = entry.as_object().ok_or("each entry is an object")?;
        if let Some(key) = fields.keys().find(|key| !KEYS.contains(&key.as_str())) {
            return Err(format!("unknown key {key:?}: use layers, diameter_mm, drill_mm and micro"));
        }
        let ends: Vec<usize> = fields.get("layers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
            .map(|name| layers.iter().position(|&layer| board.layer_name(layer) == name).ok_or_else(|| format!("{name:?} is not a copper layer of the board")))
            .collect::<Result<_, _>>()?;
        let &[a, b] = ends.as_slice() else { return Err("layers names the two outermost layers of the via, such as [\"F.Cu\",\"In1.Cu\"]".into()) };
        let (low, high) = (a.min(b), a.max(b));
        if low == high || (low == 0 && high + 1 == layers.len()) {
            return Err("the two layers must differ and not be the two outer ones: through vias are tried in any case".into());
        }
        let size = |key: &str| fields.get(key).and_then(Value::as_f64).filter(|&size| size > 0.0 && size < 10.0).map(mm_to_iu).ok_or_else(|| format!("{key} is a positive number of millimetres"));
        let (diameter, drill) = (size("diameter_mm")?, size("drill_mm")?);
        if drill >= diameter {
            return Err("drill_mm must be less than diameter_mm".into());
        }
        let laser = match fields.get("micro") {
            None => high == low + 1,
            Some(micro) => micro.as_bool().ok_or("micro is true or false")?,
        };
        Ok(Blind { low, high, diameter, drill, laser })
    }

    pub(in crate::core) fn read(board: &Board, args: &Args) -> Result<Vec<Blind>, CommandError> {
        let layers = board.enabled_layers.cu_stack();
        let Some(given) = args.opt_json("via_kinds") else {
            return Ok(if crate::backplane::compatible() { Blind::used(board, &layers) } else { Vec::new() });
        };
        let refused = |why: String| CommandError::argument("via_kinds", why);
        let entries = given.as_array().ok_or_else(|| refused("give a list of via kinds".into()))?;
        let mut kinds: Vec<Blind> = entries.iter().map(|entry| Blind::given(entry, &layers, board)).collect::<Result<_, _>>().map_err(refused)?;
        kinds.sort_unstable();
        kinds.dedup();
        Ok(kinds)
    }

    fn used(board: &Board, layers: &[PcbLayerId]) -> Vec<Blind> {
        let mut counts: BTreeMap<(usize, usize), BTreeMap<Blind, usize>> = BTreeMap::new();
        for via in board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Via(via) if via.via_type != ViaType::Through => Some(via),
            _ => None,
        }) {
            let ends = [via.padstack.drill.start, via.padstack.drill.end].map(|end| layers.iter().position(|&layer| layer == end));
            let [Some(a), Some(b)] = ends else { continue };
            let (low, high) = (a.min(b), a.max(b));
            let blind = Blind { low, high, diameter: via.padstack.copper_layer(layers[low]).shape.size.x, drill: via.padstack.drill.size.x, laser: via.via_type == ViaType::Micro };
            if low < high && (low > 0 || high + 1 < layers.len()) {
                *counts.entry((low, high)).or_default().entry(blind).or_default() += 1;
            }
        }
        counts.into_values().filter_map(|sizes| sizes.into_iter().max_by_key(|(_, count)| *count).map(|(blind, _)| blind)).collect()
    }
}

pub(in crate::core) fn stands_on(board: &Board, violation: &Violation) -> bool {
    if violation.code != DrcCode::DrilledHolesColocated {
        return false;
    }
    let holes: Vec<_> = board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Via(via) if violation.items.contains(&via.uuid) => Some(via),
        _ => None,
    }).collect();
    let [a, b] = holes.as_slice() else { return false };
    let layers = board.enabled_layers.cu_stack();
    let [a_ends, b_ends] = [a, b].map(|via| [via.padstack.drill.start, via.padstack.drill.end].map(|end| layers.iter().position(|&layer| layer == end)));
    a.net == b.net && (a_ends[0].max(a_ends[1]) == b_ends[0].min(b_ends[1]) || b_ends[0].max(b_ends[1]) == a_ends[0].min(a_ends[1]))
}

pub(in crate::core) struct Drilled(Vec<(V2, i32, usize, usize)>);

impl Drilled {
    pub(in crate::core) fn of(board: &Board, layers: &[PcbLayerId]) -> Drilled {
        let last = layers.len() - 1;
        let pads = board.footprints.iter().flat_map(|part| &part.pads).map(|pad| (pad.pos, pad.padstack.drill.size, 0, last));
        let vias = board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Via(via) => {
                let [a, b] = [via.padstack.drill.start, via.padstack.drill.end].map(|end| layers.iter().position(|&layer| layer == end));
                let (a, b) = (a.unwrap_or(0), b.unwrap_or(last));
                Some((via.pos, via.padstack.drill.size, a.min(b), a.max(b)))
            }
            BoardTrack::Track(_) => None,
        });
        Drilled(pads.chain(vias).map(|(at, size, low, high)| (at, size.x.max(size.y) / 2, low, high)).filter(|&(_, radius, ..)| radius > 0).collect())
    }

    pub(in crate::core) fn beside<'d>(&'d self, blind: &'d Blind, gap: i32) -> impl Iterator<Item = (V2, i32, bool)> + 'd {
        let through = self.0.iter().filter(|&&(_, _, low, high)| low.max(blind.low) <= high.min(blind.high));
        through.map(move |&(at, radius, low, high)| (at, radius + blind.drill / 2 + gap, low.max(blind.low) == high.min(blind.high)))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::core::pcb_tests::call;
    use crate::core::route_critic_tests::{added, drc};
    use crate::core::route_run_tests::four_layers;

    fn hemmed_in() -> String {
        let pad = |index: usize, x: i32| {
            format!(r#"(footprint "P" (layer "F.Cu") (uuid "11111111-1111-4111-8111-{index:012}") (at {x} 100) (pad "1" smd circle (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net "A") (uuid "22222222-2222-4222-8222-{index:012}"))) "#)
        };
        let copper = |index: usize, ends: &str, width: &str, layer: &str| {
            format!(r#"(segment {ends} (width {width}) (locked yes) (layer "{layer}") (net "B") (uuid "33333333-3333-4333-8333-{index:012}")) "#)
        };
        let across = "(start 105 95.3) (end 105 104.7)";
        let joint = r#"(via (at 105 97) (size 0.6) (drill 0.3) (locked yes) (layers "F.Cu" "B.Cu") (net "B") (uuid "44444444-4444-4444-8444-000000000001")) "#;
        let frame = r#"(gr_rect (start 95 95) (end 115 105) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "55555555-5555-4555-8555-000000000001")) "#;
        [pad(1, 100), pad(2, 110), copper(1, across, "0.2", "F.Cu"), copper(2, across, "0.2", "In1.Cu"), copper(3, "(start 97 100) (end 113 100)", "9.2", "B.Cu"), joint.to_owned(), frame.to_owned()].concat()
    }

    #[test]
    fn stacked_microvias_reach_a_layer_that_no_through_via_can_reach() {
        let kind = |a: &str, b: &str| json!({"layers":[a, b],"diameter_mm":0.3,"drill_mm":0.1});
        let vias = |given: Value| {
            let (mut engine, path) = four_layers("microvias", &hemmed_in());
            let before = drc(&path);
            let out = engine.apply_batch(&[call("board.autoroute", given)]).unwrap().output.remove(0);
            engine.save().unwrap();
            let layers = engine.design().pcb().enabled_layers.cu_stack();
            let mut kinds: Vec<_> = Blind::used(engine.design().pcb(), &layers).into_iter().map(|blind| (blind.low, blind.high, blind.laser)).collect();
            kinds.sort_unstable();
            let count = engine.design().pcb().tracks.iter().filter(|track| matches!(track, BoardTrack::Via(_))).count();
            let worse: Vec<String> = added(&before, &drc(&path)).into_iter().filter(|line| !line.starts_with("MicroviaCrossesCore")).collect();
            (out["routed"].as_u64(), kinds, count, worse)
        };
        let none: Vec<String> = Vec::new();
        assert_eq!(vias(json!({})), (Some(0), Vec::new(), 1, none.clone()));
        let kinds = json!({"via_kinds":[kind("F.Cu", "In1.Cu"), kind("In2.Cu", "In1.Cu")]});
        assert_eq!(vias(kinds), (Some(1), vec![(0, 1, true), (1, 2, true)], 5, none));
        let core = json!({"layers":["In1.Cu","In2.Cu"],"diameter_mm":0.6,"drill_mm":0.3,"micro":false});
        let (routed, kinds, count, warned) = vias(json!({"via_kinds":[kind("F.Cu", "In1.Cu"), core]}));
        assert_eq!((routed, kinds, count), (Some(1), vec![(0, 1, true), (1, 2, false)], 5));
        assert_eq!(warned, ["DrilledHolesColocated +2"]);
        let (mut engine, _) = four_layers("microvias", &hemmed_in());
        for wrong in [json!({}), json!([kind("F.Cu", "B.Cu")]), json!([kind("F.Cu", "In7.Cu")]), json!([kind("In1.Cu", "In1.Cu")])] {
            let refused = engine.apply_batch(&[call("board.autoroute", json!({"via_kinds":wrong}))]);
            assert!(format!("{:?}", refused.err()).contains("via_kinds"), "{wrong}");
        }
    }
}
