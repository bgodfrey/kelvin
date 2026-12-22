use super::*;
use crate::core::args::Args;
use crate::core::pcb_route_auto::AUTOROUTE;
use crate::core::pcb_tests::board;
use crate::core::route_tests::{footprint, pair_pad};

#[test]
fn a_wire_that_goes_on_from_its_own_via_keeps_to_the_layers_it_may_use() {
    let pads = [(1, 10.0), (2, 20.0), (3, 30.0)].map(|(index, x)| footprint(index, (x, 10.0), &pair_pad(index, "CLK_P"))).concat();
    let via = "(via (at 15 10) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"CLK_P\") (uuid \"dddddddd-0000-4000-8000-000000000401\"))";
    let engine = board("couple-own-via", &format!("{pads} {via}"));
    let mut base = engine.design().pcb().clone();
    let via = base.tracks.pop().unwrap();
    let BoardTrack::Via(at) = &via else { panic!("{via:?}") };
    let laid = [Entry { of: vec![0], changes: vec![BoardChange::Add { item: via.clone(), group: None }], narrowed: None }];
    for (args, front) in [(json!({}), true), (json!({"layers":["B.Cu"]}), false)] {
        let mut plan = Plan::read(&base, std::path::Path::new("test.kicad_pcb"), &Args::parse(AUTOROUTE.args, &args).unwrap()).unwrap();
        plan.limit_layers();
        let duet = Duet { board: &base, plan: &plan, layers: &plan.layers_for, nets: [at.net; 2], pitch: 0 };
        let (connection, layers) = duet.joined(1, &laid).unwrap();
        let start = if connection.from == at.pos { layers.source } else { layers.target };
        assert_eq!((start.contains(&F_CU), start.contains(&B_CU)), (front, true), "{args}");
    }
}
