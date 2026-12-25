use super::*;
use crate::core::pcb_tests::{board, call};
use crate::core::route_tests::{footprint, pair_pad};

#[test]
fn pages_preserve_every_failure_and_stay_readable_as_history_after_an_edit() {
    let mut engine = board("route-pages", &footprint(1, (10., 10.), &pair_pad(1, "A")));
    let failures: Vec<_> = (0..1000).map(|n| json!({"net":format!("signal-{n}"),"reason":"水".repeat(300),"kind":"blocked_channel","fix":"reduce width","blocker":"P3.1"})).collect();
    engine.remember_route(&json!({"run_id":"0123456789ab","failed":failures}));
    let mut args = json!({"run_id":"0123456789ab","limit":200});
    let mut seen = 0;
    loop {
        let page = engine.query("board.autoroute_failed", &args).unwrap();
        assert!(page.to_string().len() <= 16384);
        for entry in page["failed"].as_array().unwrap() {
            assert!(entry.to_string().len() <= 420);
            assert_eq!(entry["net"], format!("signal-{seen}"));
            seen += 1;
        }
        if page["next_cursor"].is_null() {
            break;
        }
        assert_ne!(page["next_cursor"], args["cursor"]);
        args["cursor"] = page["next_cursor"].clone();
    }
    assert_eq!(seen, 1000);
    let id = engine.design().pcb().footprints[0].uuid;
    engine
        .apply_batch(&[call("item.move", json!({"ids":[id.to_string()],"dx":500000}))])
        .unwrap();
    let history = engine.query("board.autoroute_failed", &args).unwrap();
    assert_eq!(history["historical"], json!(true), "{history}");
    assert!(engine.query("board.autoroute_failed", &json!({"run_id":"c_0123456789ab"})).is_err());
}

#[test]
fn region_selects_either_endpoint_and_explicit_options_override_the_preset() {
    let pads = [
        footprint(1, (10., 10.), &pair_pad(1, "A")),
        footprint(2, (20., 10.), &pair_pad(2, "A")),
        footprint(3, (10., 20.), &pair_pad(3, "B")),
        footprint(4, (20., 20.), &pair_pad(4, "B")),
    ];
    let mut engine = board("route-region", &pads.join(" "));
    for region in [[9, 9, 11, 11], [21, 11, 19, 9]] {
        let result = engine
            .apply_batch(&[call(
                "board.autoroute",
                json!({"plan_only":true,"region_mm":region,"preset":"fast","dfm":true}),
            )])
            .unwrap();
        let value = &result.output[0];
        assert_eq!(value["connections"], 1);
        assert_eq!(value["nets"][0]["net"], "A");
        assert_eq!(
            value["preset"]["effective"],
            json!({"dfm":true,"variants":false,"check":"fast","max_seconds":30})
        );
    }
    for args in [
        json!({"scope":"nets"}),
        json!({"scope":"selection","nets":["A"]}),
        json!({"region_mm":[1,2,3]}),
        json!({"region_mm":[1,2,3,4],"nets":["A"]}),
    ] {
        assert!(engine.apply_batch(&[call("board.autoroute", args)]).is_err());
    }
}

#[test]
fn accepting_a_dry_run_across_drafts_survives_an_aborted_accept() {
    use crate::core::Author;
    let mut engine = board(
        "route-draft",
        &format!(
            "{} {}",
            footprint(1, (10., 10.), &pair_pad(1, "A")),
            footprint(2, (20., 10.), &pair_pad(2, "A"))
        ),
    );
    let mut draft = engine.begin_draft().unwrap();
    let preview = engine
        .extend_draft(&mut draft, &[call("board.autoroute", json!({"dry_run":true}))])
        .unwrap();
    let id = &preview.output[0]["run_id"];
    let accept = call("board.autoroute_accept", json!({"run_id":id}));
    engine.commit_draft(draft, "Preview", Author::Human);
    assert!(engine.design().pcb().tracks.is_empty());
    let mut draft = engine.begin_draft().unwrap();
    engine.extend_draft(&mut draft, std::slice::from_ref(&accept)).unwrap();
    engine.abort_draft(draft);
    assert!(engine.design().pcb().tracks.is_empty());
    assert_eq!(
        engine.query("board.autoroute_failed", &json!({"run_id":id})).unwrap()["failed"],
        json!([])
    );
    let mut draft = engine.begin_draft().unwrap();
    let result = engine.extend_draft(&mut draft, &[accept]).unwrap();
    assert_eq!(result.output[0]["kept"], json!(["A"]));
    engine.commit_draft(draft, "Keep", Author::Human);
    assert_eq!(engine.design().pcb().tracks.len(), 1);
    assert_eq!(engine.query("board.autoroute_failed", &json!({"run_id":id})).unwrap()["historical"], json!(true));
}
