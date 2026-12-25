use super::*;

fn refs(found: &Found) -> Vec<String> {
    found
        .rows
        .iter()
        .filter_map(|row| row.0.iter().find(|(name, _)| *name == "ref"))
        .filter_map(|(_, cell)| match cell {
            Cell::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_page_two_of_find_has_the_rows_after_page_one_and_nothing_twice() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let ax = engine.ax();
    let unpaged = refs(
        &ax.find(&Query { kind: Some(Kind::Part), limit: Some(10_000), ..Query::default() })
            .unwrap(),
    );
    assert!(unpaged.len() > 50, "{} parts", unpaged.len());
    for limit in [1, 7, 50] {
        let mut joined = Vec::new();
        let mut from = 0;
        loop {
            let page = ax
                .find(&Query { kind: Some(Kind::Part), limit: Some(limit), from: Some(from), ..Query::default() })
                .unwrap();
            assert_eq!(page.matches, unpaged.len());
            joined.extend(refs(&page));
            match page.next_from {
                Some(next) => from = Some(next).filter(|next| *next > from).expect("a page moves on"),
                None => break,
            }
        }
        assert_eq!(joined, unpaged, "limit {limit}");
    }
    let page = ax
        .find(&Query { kind: Some(Kind::Part), limit: Some(7), from: Some(7), ..Query::default() })
        .unwrap();
    assert_eq!(refs(&page), unpaged[7..14].to_vec());
}

#[test]
fn a_check_page_two_continues_the_numbered_violations() {
    let engine = Engine::open(&qa("severities")).unwrap();
    let ax = engine.ax();
    let whole = ax.check(&CheckArgs { per_rule: Some(usize::MAX), ..CheckArgs::default() }).unwrap().run();
    let all: Vec<usize> = whole.rules.iter().flat_map(|group| group.violations.iter().map(|spot| spot.n)).collect();
    assert!(all.len() > 2, "{all:?}");
    assert_eq!(all, (1..=all.len()).collect::<Vec<_>>());
    let mut joined = Vec::new();
    let mut from = 0;
    loop {
        let page = ax
            .check(&CheckArgs { from: Some(from), per_rule: Some(2), ..CheckArgs::default() })
            .unwrap()
            .run();
        assert_eq!(page.errors + page.warnings, all.len());
        joined.extend(page.rules.iter().flat_map(|group| group.violations.iter().map(|spot| spot.n)));
        match page.next_from {
            Some(next) => from = Some(next).filter(|next| *next > from).expect("a page moves on"),
            None => break,
        }
    }
    assert_eq!(joined, all);
}

#[test]
fn projected_net_counts_agree_with_inspection_and_the_recorded_via_leaders() {
    for (project, stem, total, peak) in [("stickhub", "StickHub", 47, 49), ("video", "video", 588, 104)] {
        let engine = Engine::open(&copied(project, stem)).unwrap();
        let ax = engine.ax();
        let query = Query { kind: Some(Kind::Net), fields: vec!["net".into(), "vias".into()], limit: Some(usize::MAX), ..Query::default() };
        let table = ax.find(&query).unwrap();
        assert_eq!((table.matches, table.rows.len(), table.next_from), (total, total, None));
        let mut winners = Vec::new();
        let mut checked = 0;
        for row in table.rows {
            let [("net", Cell::Text(name)), ("vias", Cell::Count(vias))] = row.0.as_slice() else { panic!("{row:?}") };
            assert!(*vias <= peak);
            if *vias == peak {
                winners.push(name.clone());
            }
            if checked == 16 || name.contains(['*', '?']) {
                continue;
            }
            let Inspected::Net(net) = ax.inspect(name).unwrap().0 else { panic!("{name}") };
            if net.pads.len() < 2 {
                continue;
            }
            let fields = ["net", "pads", "vias", "tracks", "class", "length", "unrouted"].map(String::from).to_vec();
            let exact = ax.find(&Query { fields, net: Some(name.clone()), ..query.clone() }).unwrap();
            assert_eq!(net.vias, *vias);
            assert_eq!(exact.rows, [Row(vec![
                ("net", Cell::Text(net.net)), ("pads", Cell::Count(net.pads.len())), ("vias", Cell::Count(net.vias)),
                ("tracks", Cell::Count(net.tracks)), ("class", Cell::Text(net.class)), ("length", Cell::Number(net.length_mm)),
                ("unrouted", Cell::Count(net.unrouted)),
            ])]);
            checked += 1;
        }
        assert_eq!(checked, 16);
        assert_eq!(winners, ["GND"]);
    }
}

#[test]
fn net_class_projection_follows_undo_redo_and_rejected_project_rules() {
    let mut engine = Engine::open(&copied("stickhub", "StickHub")).unwrap();
    let read = |engine: &Engine| {
        let ax = engine.ax();
        let query = Query { kind: Some(Kind::Net), net: Some("GND".into()), fields: vec!["class".into()], ..Query::default() };
        let Inspected::Net(net) = ax.inspect("GND").unwrap().0 else { panic!("expected GND") };
        assert_eq!(ax.find(&query).unwrap().rows, [Row(vec![("class", Cell::Text(net.class.clone()))])]);
        net.class
    };
    let assign = |name: &str| crate::core::Call {
        command: "net_classes.set".into(),
        args: serde_json::json!({
            "classes": [{"name": "Default"}, {"name": name}],
            "patterns": [{"pattern": "GND", "netclass": name}]
        }),
    };
    let original = read(&engine);
    engine.apply_batch(&[assign("GroundTest")]).unwrap();
    let changed = read(&engine);
    assert_eq!(changed.split(',').next(), Some("GroundTest"));
    engine.undo().unwrap();
    assert_eq!(read(&engine), original);
    engine.redo().unwrap();
    assert_eq!(read(&engine), changed);
    let mut draft = engine.begin_draft().unwrap();
    engine.extend_draft(&mut draft, &[assign("DraftGround")]).unwrap();
    assert_eq!(read(&engine).split(',').next(), Some("DraftGround"));
    engine.abort_draft(draft);
    assert_eq!(read(&engine), changed);
}
