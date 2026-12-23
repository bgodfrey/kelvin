use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::geom::vector2d::V2;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::layer::{B_CU, F_CU, IN1_CU};

const LAYER_IDS: [i32; 3] = [F_CU.0, B_CU.0, IN1_CU.0];
const ZONES: usize = 4;

fn provider(name: &str) -> u8 {
    PROVIDERS.iter().position(|entry| entry.name == name).expect("the provider is registered") as u8
}

fn noted(provider: u8, code: DrcCode, items: &[Kiid], layer: i32, x: i32, nets: &[i32]) -> Noted {
    let mut violation = Violation::new(code, items.to_vec(), V2::new(x, 0), MarkerLayer::Board(PcbLayerId(layer)));
    violation.provider = provider;
    Noted { violation, nets: nets.to_vec() }
}

fn identity(found: &[Noted]) -> Vec<(u8, i32, Vec<Kiid>, i32)> {
    found.iter().map(|noted| (noted.violation.provider, layer_of(&noted.violation).unwrap_or(-1), noted.violation.items.clone(), noted.violation.position.x)).collect()
}

fn plan(zones: HashSet<Kiid>, layers: Lset, nets: HashSet<i32>, zone_order: HashMap<Kiid, usize>) -> Plan {
    Plan { changed: HashSet::new(), near: Vec::new(), nets, layers, zones, zone_order, nets_whole: false, duplicated: HashSet::new(), footprint_rank: Vec::new(), diff_pair_boxes: OnceLock::new(), touched_items: Default::default() }
}

fn with_empty_board(test: impl FnOnce(&ExprBoard)) {
    let mut board = Board::default();
    let connectivity = ConnectivityData::build(&mut board);
    let design = BoardDesignSettings::load(None, &board);
    let net_settings = NetSettings::default();
    test(&ExprBoard::new(&board, &design, &net_settings, &connectivity));
}

struct Dice {
    state: u64,
    serial: i32,
}

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state % sides
    }
}

struct World {
    pairs: BTreeSet<(i32, usize, usize)>,
    slivers: BTreeMap<i32, Vec<i32>>,
}

fn roll(dice: &mut Dice, base: Option<&World>, touched: &HashSet<usize>, layers: &[i32]) -> World {
    let mut world = World { pairs: BTreeSet::new(), slivers: BTreeMap::new() };
    for layer in LAYER_IDS {
        for a in 0..ZONES {
            for b in a + 1..ZONES {
                let rolled = base.is_none() || touched.contains(&a) || touched.contains(&b);
                let present = if rolled { dice.below(3) == 0 } else { base.is_some_and(|before| before.pairs.contains(&(layer, a, b))) };
                if present {
                    world.pairs.insert((layer, a, b));
                }
            }
        }
        let xs = match base {
            Some(before) if !layers.contains(&layer) => before.slivers[&layer].clone(),
            _ => (0..dice.below(3)).map(|_| { dice.serial += 1; dice.serial }).collect(),
        };
        world.slivers.insert(layer, xs);
    }
    world
}

fn emit(world: &World, zones: &[Kiid], pair_ok: impl Fn(usize, usize) -> bool, layer_ok: impl Fn(i32) -> bool) -> Vec<Noted> {
    let (clearance, sliver) = (provider("copper_clearance"), provider("sliver_checker"));
    assert!(clearance < sliver, "the registry runs copper_clearance before sliver_checker");
    let mut found = Vec::new();
    for &(layer, a, b) in &world.pairs {
        if pair_ok(a, b) {
            found.push(noted(clearance, DrcCode::Clearance, &[zones[a], zones[b]], layer, 0, &[]));
        }
    }
    for (&layer, xs) in &world.slivers {
        if layer_ok(layer) {
            found.extend(xs.iter().map(|&x| noted(sliver, DrcCode::CopperSliver, &[], layer, x, &[])));
        }
    }
    found
}

#[test]
fn an_update_lists_zone_pair_and_sliver_findings_in_the_order_of_a_full_run() {
    let zones: Vec<Kiid> = (0..ZONES).map(|index| Kiid::from_name(&format!("zone {index}"))).collect();
    let zone_order: HashMap<Kiid, usize> = zones.iter().copied().enumerate().map(|(rank, uuid)| (uuid, rank)).collect();
    let mut dice = Dice { state: 0x9e37_79b9_7f4a_7c15, serial: 0 };
    let mut interleaved = 0;
    for round in 0..400 {
        let touched: HashSet<usize> = (0..ZONES).filter(|_| dice.below(3) == 0).collect();
        let layers: Vec<i32> = LAYER_IDS.iter().copied().filter(|_| dice.below(2) == 0).collect();
        let before = roll(&mut dice, None, &touched, &layers);
        let after = roll(&mut dice, Some(&before), &touched, &layers);
        let old = emit(&before, &zones, |_, _| true, |_| true);
        let fresh = emit(&after, &zones, |a, b| touched.contains(&a) || touched.contains(&b), |layer| layers.contains(&layer));
        let wanted = identity(&emit(&after, &zones, |_, _| true, |_| true));
        let edit = plan(touched.iter().map(|&zone| zones[zone]).collect(), Lset::of(&layers.iter().map(|&layer| PcbLayerId(layer)).collect::<Vec<_>>()), HashSet::new(), zone_order.clone());
        with_empty_board(|expr| {
            let kept = old.iter().filter(|found| !edit.replaces(found, expr)).count();
            interleaved += usize::from(kept > 0 && !fresh.is_empty());
            let merged = edit.merge(&old, fresh, expr).expect("zone pairs and slivers have an order key");
            assert_eq!(identity(&merged), wanted, "round {round}: touched zones {touched:?}, layers {layers:?}");
        });
    }
    assert!(interleaved > 200, "the rounds keep some findings and take some: {interleaved}");
}

#[test]
fn a_kept_and_a_fresh_finding_of_one_provider_without_an_order_key_make_the_merge_refuse() {
    let (width, connections) = (provider("connection_width"), provider("zone_connections"));
    let item = Kiid::from_name("track");
    let kept = noted(width, DrcCode::ConnectionWidth, &[item], F_CU.0, 1, &[7]);
    let replaced = noted(width, DrcCode::ConnectionWidth, &[item], F_CU.0, 2, &[5]);
    let edit = plan(HashSet::new(), Lset::default(), HashSet::from([5]), HashMap::new());
    let old = vec![kept.clone(), replaced];
    let fresh_width = noted(width, DrcCode::ConnectionWidth, &[item], F_CU.0, 3, &[5]);
    with_empty_board(|expr| {
        assert!(edit.merge(&old, vec![fresh_width], expr).is_none(), "the kept finding of net 7 and the fresh one of net 5 have no common order");
        let fresh_other = noted(connections, DrcCode::ConnectionWidth, &[item], F_CU.0, 4, &[5]);
        let merged = edit.merge(&old, vec![fresh_other], expr).expect("the fresh finding belongs to another provider");
        assert_eq!(identity(&merged), identity(&[kept, noted(connections, DrcCode::ConnectionWidth, &[item], F_CU.0, 4, &[5])]));
    });
}
