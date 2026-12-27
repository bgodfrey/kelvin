
use super::*;

fn ask(engine: &mut Engine, options: &str) -> Value {
    value(go(engine, &format!("return kelvin.fab.check({{folder: 'fab'{options}}})"), Mode::Apply))
}

#[test]
fn packages_without_a_receipt_say_why_their_preflight_is_unverified_and_never_pass_it() {
    let (mut engine, _dir) = packaged("fab-agent-loose");
    let loose = ask(&mut engine, "");
    assert_eq!((&loose["ok"], &loose["board_preflight"]), (&json!(true), &json!("unchecked")), "{loose:#}");
    let rows = loose["unverified"].as_array().expect("unverified rows");
    assert_eq!(rows.len(), 1, "{loose:#}");
    assert_eq!(rows[0]["what"], "board_preflight");
    assert!(rows[0]["why"].as_str().unwrap().contains("loose files"), "{loose:#}");
    assert!(rows[0]["fix"].as_str().unwrap().contains("deliver"), "{loose:#}");

    let mut house = seeded("fab-agent-report-only");
    value(go(&mut house, "return kelvin.fab({folder: 'fab', house: 'jlcpcb', drc: false, refill: false, view3d: false})", Mode::Apply));
    let notes = house.design().dir.join("fab/t-jlcpcb-FABRICATION.md");
    let text = std::fs::read_to_string(&notes).unwrap();
    std::fs::write(&notes, format!("**order**\n| D2 | M2.5 |\n| Y1 |\n{}", text.replace(|c: char| !c.is_ascii(), ""))).unwrap();
    let reported = ask(&mut house, "");
    assert_eq!((&reported["problems"], &reported["board_preflight"]), (&json!([]), &json!("unchecked")), "{reported:#}");
    assert!(reported["unverified"][0]["why"].as_str().unwrap().contains("export report"), "{reported:#}");

    let report = house.design().dir.join("fab/t-jlcpcb-report.json");
    let mut claimed: Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    claimed["board_preflight"] = json!("passed");
    claimed["counts"] = json!({ "fail": 0 });
    claimed["checks"] = json!([]);
    std::fs::write(&report, claimed.to_string()).unwrap();
    assert_eq!(ask(&mut house, "")["board_preflight"], "unchecked");
}
