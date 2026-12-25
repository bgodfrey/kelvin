use super::*;
use crate::kiid::Kiid;

#[test]
fn a_printed_handle_resolves_to_the_item_it_names() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 32) as u32
    };
    let mut ids: Vec<Kiid> = (0..5_000)
        .map(|_| Kiid::parse(&format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", next(), next() & 0xffff, next() & 0xffff, next() & 0xffff, (((next() as u64) << 32) | u64::from(next())) & 0xffff_ffff_ffff)).unwrap())
        .collect();
    ids.extend((0..200).map(|n| Kiid::parse(&format!("00000000-0000-0000-0000-{n:012x}")).unwrap()));
    for n in 0..20 {
        ids.push(Kiid::parse(&format!("abc{n:03x}00-0000-4000-8000-{n:012x}")).unwrap());
        ids.push(Kiid::parse(&format!("abc{n:03x}11-0000-4000-8000-{:012x}", n + 100)).unwrap());
    }
    for n in 0..5 {
        ids.push(Kiid::parse(&format!("00000000-0000-0000-0000-{:012x}", 0x61_6b2f10 + n)).unwrap());
        ids.push(Kiid::parse(&format!("00000000-0000-0000-0000-0{:011x}", 0x61_6b2f10 + n)).unwrap());
    }
    ids.sort_by_key(|uuid| uuid.to_string());
    ids.dedup();
    let index = handles::HandleIndex::from_ids(ids.clone());
    let mut printed = std::collections::HashSet::new();
    for id in &ids {
        let shown = handles::handle_in(&index, *id);
        assert!(printed.insert(shown.clone()), "two items print {shown}");
        assert_eq!(index.lookup_in(&shown).unwrap(), Some(*id), "{shown} must name {id}");
    }
    assert_eq!(index.lookup_in("#0000").unwrap_err().error, Fault::NotFound);
}

#[test]
fn a_string_for_zone_settings_is_refused_and_adds_nothing() {
    let file = scratch("zone-settings").join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let square = serde_json::json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
    let call = Call { command: "board.add_zone".to_owned(), args: serde_json::json!({ "layer": "F.Cu", "points": square, "settings": "{\"clearance\": 300000}" }) };
    let refused = engine.apply_batch(&[call]).unwrap_err().error.to_string();
    assert!(refused.contains("an object is expected") && refused.contains("settings"), "{refused}");
    assert!(engine.design().pcb().zones.is_empty());
}

#[test]
#[ignore = "release: Property over every violation: each handle resolves to its item or is reported ambiguous"]
fn the_handles_of_a_check_name_the_items_that_the_violation_holds() {
    let engine = Engine::open(&copied("multichannel", "multichannel_mixer")).unwrap();
    let report = checked(&engine, CheckArgs::default());
    let mut handled = 0;
    for spot in report.rules.iter().flat_map(|group| &group.violations) {
        for handle in spot.ids.split(' ').filter(|handle| !handle.is_empty()) {
            handled += 1;
            match handles::lookup(&engine, handle) {
                Ok(Some(uuid)) => assert_eq!(handles::handle(uuid), handle),
                Ok(None) => panic!("{handle} is not a handle"),
                Err(error) => assert_eq!(error.error, Fault::Ambiguous, "{handle}: {error:?}"),
            }
        }
    }
    assert!(handled > 0);
}

#[test]
fn a_handle_reaches_a_track_that_has_no_name() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let track = handles::lookup(&engine, "#9db402").unwrap().expect("the track of the cluster task has this handle");
    assert_eq!(track, Kiid::parse("9db40276-8a67-4269-a714-5e1fee32810a").unwrap());
    assert!(matches!(handles::lookup(&engine, "#zz"), Ok(None)));
    assert_eq!(handles::lookup(&engine, "#fffff0000").unwrap_err().error, Fault::NotFound);
}

#[test]
#[ignore = "release: Shared short handle refused ambiguous and every longer choice resolves"]
fn a_handle_that_two_items_share_is_refused_with_longer_ones() {
    let engine = Engine::open(&copied("multichannel", "multichannel_mixer")).unwrap();
    let mut keys: Vec<String> = handles::every_id(&engine).iter().map(|uuid| uuid.to_string().replace('-', "").trim_start_matches('0').to_owned()).collect();
    keys.sort();
    keys.dedup();
    let shared = keys.windows(2).find(|pair| pair[0].len() > 8 && pair[1].len() > 8 && pair[0][..4] == pair[1][..4]).expect("two items of this board share four digits");
    let error = handles::lookup(&engine, &format!("#{}", &shared[0][..4])).unwrap_err();
    assert_eq!(error.error, Fault::Ambiguous);
    assert!(error.choices.len() >= 2, "{error:?}");
    for longer in &error.choices {
        assert!(handles::lookup(&engine, longer).unwrap().is_some(), "{longer}");
    }
}

#[test]
fn a_net_with_a_slash_in_its_name_is_shown_and_found_by_the_name_shown() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let found = engine
        .ax()
        .find(&Query { kind: Some(Kind::Pad), net: Some("/VPP/MCLR".to_owned()), ..Query::default() })
        .unwrap();
    assert!(found.matches > 0, "the shown name finds the pads of the raw net");
    for row in &found.rows {
        let net = row.0.iter().find(|(name, _)| *name == "net").map(|(_, cell)| cell);
        assert!(matches!(net, Some(Cell::Text(text)) if text == "/VPP/MCLR"), "{net:?}");
    }
    let call = Call { command: "board.route".to_owned(), args: serde_json::json!({ "from": "U1.1", "to": "U1.2", "net": "/VPP/MCLR" }) };
    let resolved = engine.ax().resolve(&[call]).unwrap();
    assert_eq!(resolved[0].args["net"], serde_json::json!("/VPP{slash}MCLR"));
}

fn pad_forms(engine: &Engine) {
    let ax = engine.ax();
    let (dot, colon) = (ax.inspect("U2.14").unwrap().0, ax.inspect("U2:14").unwrap().0);
    assert_eq!(serde_json::to_value(&dot).unwrap(), serde_json::to_value(&colon).unwrap());
    let around = |name: &str| {
        let mut value = serde_json::to_value(ax.near(&Place::Name(name.into()), 5.0, 10).unwrap()).unwrap();
        value["near"] = serde_json::Value::Null;
        value
    };
    assert_eq!(around("U2.14"), around("U2:14"));
    assert_eq!(ax.board_items_named("U2:14").unwrap(), ax.board_items_named("U2.14").unwrap());
    for command in ["board.route", "board.route_diff_pair"] {
        let call = |from: &str, to: &str| Call { command: command.to_owned(), args: serde_json::json!({ "from": from, "to": to }) };
        let (dot, colon) = (ax.resolve(&[call("U2.14", "C1.1")]).unwrap(), ax.resolve(&[call("U2:14", "C1:1")]).unwrap());
        assert_eq!(dot[0].args, colon[0].args, "{command}");
        assert!(dot[0].args["from"].as_str().is_some_and(|from| from.ends_with(":14")), "{command}: {}", dot[0].args);
    }
    let wire = |from: &str| Call { command: "wire.connect".to_owned(), args: serde_json::json!({ "from": from, "to": "R1.1" }) };
    assert_eq!(ax.resolve(&[wire("U1.8")]).unwrap()[0].args, ax.resolve(&[wire("U1:8")]).unwrap()[0].args);
}

#[test]
fn a_pad_is_named_with_a_dot_or_a_colon_on_every_surface_that_takes_one() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    pad_forms(&engine);
}
