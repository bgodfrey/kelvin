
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
    value(go(&mut house, "return kelvin.fab({folder: 'fab', house: 'jlcpcb', drc: false, refill: false})", Mode::Apply));
    let reported = ask(&mut house, "");
    assert_eq!((&reported["problems"], &reported["board_preflight"]), (&json!([]), &json!("unchecked")), "{reported:#}");
    assert!(reported["unverified"][0]["why"].as_str().unwrap().contains("export report"), "{reported:#}");
}
