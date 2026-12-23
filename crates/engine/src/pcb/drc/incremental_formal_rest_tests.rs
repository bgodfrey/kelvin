use super::*;

fn there_and_back(about: &str, path: &PathBuf, edits: &[Value]) -> Vec<Step> {
    let history = ["undo", "redo"].into_iter().flat_map(|command| std::iter::repeat_n(json!(command), edits.len()));
    let mut steps = agree(about, path, &edits.iter().cloned().chain(history).collect::<Vec<_>>());
    steps.truncate(edits.len());
    steps
}

fn mask_head() -> String {
    HEAD.replace("(25 \"Edge.Cuts\" user)", "(1 \"F.Mask\" user) (25 \"Edge.Cuts\" user)").replace("(pad_to_mask_clearance 0)", "(pad_to_mask_clearance 1.0)")
}

fn mask_pad(n: u32, at: (f64, f64), layers: &str, net: &str) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" smd rect (at 0 0) (size 2 2) (layers {layers}) {net} (uuid \"{}\"))\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1),
        item_id(n + 2)
    )
}

fn bridges(steps: &[Step]) -> Vec<usize> {
    steps.iter().map(|step| step.order.iter().filter(|row| row.starts_with("SoldermaskBridge ")).count()).collect()
}

#[test]
#[ignore = "release: a solder mask bridge to a zone follows the edit that brings them together, from the zone side and from the aperture side"]
fn mask_bridges_to_a_zone_follow_the_edit_that_brings_them_together() {
    let zone = "  (zone (net 2) (net_name \"B\") (layer \"F.Cu\") (uuid \"22222222-0000-4000-8000-000000000271\") (hatch edge 0.5)\n    (connect_pads (clearance 0.2)) (min_thickness 0.25) (filled_areas_thickness no)\n    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon (pts (xy 120 95) (xy 140 95) (xy 140 115) (xy 120 115))))\n";
    let items = format!("{OUTLINE}{zone}{}", mask_pad(261, (100.0, 100.0), "\"F.Cu\" \"F.Mask\"", "(net 1 \"A\")"));
    let path = synthetic_on("mask-zone", &mask_head(), &items);
    let id = "22222222-0000-4000-8000-000000000271";
    let corner = |index: u32, x: f64, y: f64| json!({ "command": "board_item.move_point", "args": { "id": format!("id:{id}"), "point": index, "to": [(x * 1e6) as i64, (y * 1e6) as i64] } });
    let edits = [json!([corner(0, 95.0, 95.0), corner(3, 95.0, 115.0)]), json!([corner(0, 120.0, 95.0), corner(3, 120.0, 115.0)])];
    let steps = there_and_back("mask zone", &path, &edits);
    all_updated("mask zone", &steps);
    assert_eq!(bridges(&steps), [1, 0]);

    let opening = format!("  (gr_rect (start 99 99) (end 101 101) (stroke (width 0.1) (type solid)) (fill yes) (layer \"F.Mask\") (uuid \"{}\"))\n", item_id(281));
    let items = format!("{OUTLINE}{zone}{opening}{}", plain_track(291, (110.0, 100.0), (118.0, 100.0), 1));
    let path = synthetic_on("mask-moved", &mask_head(), &items);
    let pad = item_id(281);
    let edits = [moves(&pad, "18.5mm", "0mm"), moves(&pad, "-18.5mm", "0mm")];
    let steps = there_and_back("mask moved", &path, &edits);
    all_updated("mask moved", &steps);
    let found = bridges(&steps);
    assert!(found[0] > 0 && found[1] == 0, "{found:?}");
}

#[test]
#[ignore = "release: without a refill, the track named in a missing connection on one net does not depend on the tracks of another net that were there at the last check"]
fn pins_a_bug_the_order_of_tied_clusters_follows_edits_of_another_net() {
    let segment = |n: u32, from: (f64, f64), to: (f64, f64), layer: &str, net: u32| plain_track(n, from, to, net).replace("F.Cu", layer);
    let items: String = (0..40)
        .map(|n| {
            let x = 95.0 + 2.0 * f64::from(n);
            let filler = segment(600 + n, (x, 120.0), (x, 125.0), "F.Cu", 2);
            if n % 4 != 0 {
                return filler;
            }
            format!("{filler}{}{}", segment(500 + n, (x, 95.0), (x, 100.0), "F.Cu", 1), segment(540 + n, (x, 100.0), (x, 105.0), "B.Cu", 1))
        })
        .collect();
    let path = synthetic("tied-clusters", &format!("{OUTLINE}{items}"));
    let edits: Vec<Value> = (0..40).filter(|n| n % 4 != 0).map(|n| deletes(&item_id(600 + n))).collect();
    let steps = agree_with("tied clusters", &path, &edits, Wanted { refill: false, ..wanted() });
    all_updated("tied clusters", &steps);
    assert!(steps.iter().all(|step| step.markers > 0), "the tied clusters stay unconnected");
}
