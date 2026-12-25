use serde_json::{Value, json};

use super::pcb_tests::{board, footprint};

const PAD_A: &str = "cccccccc-0000-4000-8000-0000000000a1";
const PAD_B: &str = "cccccccc-0000-4000-8000-0000000000a2";
const PAD_C: &str = "cccccccc-0000-4000-8000-0000000000a3";

fn pad(id: &str, number: u32, x: i32, net: &str) -> String {
    format!("(pad \"{number}\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"{id}\"))")
}

fn segment(id: u32, from: &str, to: &str, net: &str) -> String {
    format!("(segment (start {from}) (end {to}) (width 0.25) (layer \"F.Cu\") (net \"{net}\") (uuid \"cccccccc-0000-4000-8000-0000000002{id:02}\"))")
}

fn inspected(args: Value) -> Vec<Value> {
    let pads = format!("{} {} {}", pad(PAD_A, 1, -5, "N1"), pad(PAD_B, 2, 5, "N1"), pad(PAD_C, 3, 12, "N2"));
    let mut engine = board("net-inspector", &footprint(&pads));
    for text in [segment(1, "5 10", "15 10", "N1"), segment(2, "0 50", "10 50", "N3")] {
        engine.apply_batch(&[super::pcb_tests::call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
    }
    engine.query("board.net_inspector", &args).unwrap()["nets"].as_array().unwrap().clone()
}

fn row<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter().find(|row| row["name"] == name).unwrap_or_else(|| panic!("no row for {name}: {rows:?}"))
}

#[test]
fn a_net_shows_its_pads_vias_and_the_length_of_its_tracks_with_the_length_on_each_layer() {
    let rows = inspected(json!({}));
    let n1 = row(&rows, "N1");
    assert_eq!((n1["pads"].as_i64(), n1["vias"].as_i64()), (Some(2), Some(0)));
    let track = n1["track_length"].as_i64().unwrap();
    assert!((9_000_000..=10_000_000).contains(&track), "the track between the two pads is 10 mm long and the part inside the pads is cut off: {track}");
    assert_eq!(n1["total_length"].as_i64().unwrap(), track + n1["via_length"].as_i64().unwrap() + n1["die_length"].as_i64().unwrap());
    assert_eq!(n1["layers"]["F.Cu"].as_i64(), Some(track));
    assert_eq!(n1["netclass"], "Default");
    let n2 = row(&rows, "N2");
    assert_eq!((n2["pads"].as_i64(), n2["track_length"].as_i64()), (Some(1), Some(0)));
}
