use serde::Serialize;

use super::{CHECKS, CheckRow};

#[derive(Debug, Clone, Serialize)]
pub struct RubricRow {
    pub area: &'static str,
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looked_at: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_judged: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
}

const NOT_APPLICABLE: [(&str, &str); 6] = [
    ("power", "no power rail has a pad"),
    ("decoupling", "no active part has a power pin on a rail"),
    ("crystal", "no crystal is wired to a driver"),
    ("pairs", "no coupled pair is routed"),
    ("thermal", "no through-hole lead or small two-pad part is on the board"),
    ("fab", "the board has no pad and no drawing on a fabrication layer"),
];

const NOT_JUDGED: [(&str, &str); 3] = [
    ("decoupling", "a part on a power rail has no pin typed as a power input, or no pin on ground"),
    ("crystal", "a crystal is not wired to a driver on two signal nets"),
    ("pairs", "nets named as a pair are not routed side by side, so their skew was not measured"),
];

const NOT_CHECKED: [(&str, &str); 7] = [
    ("impedance", "no impedance is calculated from the stackup"),
    ("return paths", "return paths are not traced"),
    ("creepage", "creepage paths are not measured"),
    ("thermal vias under a hot part", "thermal vias under hot parts are not counted"),
    ("antenna keep-out", "antenna keep-out areas are not checked"),
    ("silkscreen", "silkscreen legibility and placement are not reviewed"),
    ("assembly", "assembly and test-point coverage are not reviewed"),
];

pub fn rubric(checks: &[CheckRow]) -> Vec<RubricRow> {
    let mut rows = Vec::new();
    for &(check, _) in &CHECKS {
        rows.push(match checks.iter().find(|row| row.check == check) {
            Some(row) => judged(check, row),
            None => RubricRow { area: check, state: "not checked", looked_at: None, found: None, not_judged: None, why: Some("not requested this run") },
        });
    }
    for &(area, why) in &NOT_CHECKED {
        rows.push(RubricRow { area, state: "not checked", looked_at: None, found: None, not_judged: None, why: Some(why) });
    }
    rows
}

fn reason(table: &[(&str, &'static str)], check: &str) -> Option<&'static str> {
    table.iter().find(|(name, _)| *name == check).map(|(_, why)| *why)
}

fn judged(check: &'static str, row: &CheckRow) -> RubricRow {
    let not_judged = (row.not_judged > 0).then_some(row.not_judged);
    let (state, why) = match (row.looked_at, not_judged) {
        (0, Some(_)) => ("not checked", reason(&NOT_JUDGED, check)),
        (0, None) => ("not applicable", reason(&NOT_APPLICABLE, check)),
        (_, Some(_)) => ("checked", reason(&NOT_JUDGED, check)),
        (_, None) => ("checked", None),
    };
    RubricRow { area: check, state, looked_at: Some(row.looked_at), found: Some(row.found), not_judged, why }
}
