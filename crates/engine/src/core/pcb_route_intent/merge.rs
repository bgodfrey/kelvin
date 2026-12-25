use super::*;
use crate::core::pcb_route_protect::copper_layers;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Override {
    net: String,
    role: Option<NetRole>,
    min_width_mm: Option<f64>,
    width_mm: Option<f64>,
    max_skew_mm: Option<f64>,
    current_a: Option<f64>,
    layers: Option<Vec<String>>,
    #[serde(default)]
    protect: Option<bool>,
    #[serde(default)]
    skip: bool,
    #[serde(default)]
    soft: bool,
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::argument("intent_overrides", message.into())
}

fn length(mm: f64) -> Result<i32, CommandError> {
    let nm = (mm * 1e6).round();
    if !(1.0..=i32::MAX as f64).contains(&nm) {
        return Err(invalid("a width must be a positive length in millimetres"));
    }
    Ok(nm as i32)
}

pub(super) fn apply(board: &Board, nets: &mut BTreeMap<i32, NetIntent>, value: Option<&Value>) -> Result<Vec<String>, CommandError> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let overrides: Vec<Override> = serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
    let mut applied = BTreeSet::new();
    for entry in overrides {
        let row = crate::core::pcb_net_query::named_net(board, &entry.net).and_then(|code| nets.get_mut(&code)).ok_or_else(|| invalid(format!("unknown net {:?}", entry.net)))?;
        if !applied.insert(entry.net.clone()) {
            return Err(invalid(format!("duplicate override for {:?}", entry.net)));
        }
        if let Some(role) = entry.role {
            row.classify(role, 1.0, entry.soft);
        } else if entry.soft {
            row.classify(row.role, row.confidence, true);
        }
        row.demoted = entry.soft;
        if entry.current_a.is_some_and(|a| !a.is_finite() || a <= 0.0) {
            return Err(invalid("current_a must be a positive number"));
        }
        row.sizing.current_a = entry.current_a;
        row.protect = entry.protect.unwrap_or(row.role == NetRole::RfProtected);
        row.skip = entry.skip;
        row.layers = entry.layers.map(|names| copper_layers(board, "intent_overrides", &names)).transpose()?;
        row.min_width_nm = entry.min_width_mm.map(length).transpose()?;
        row.width_nm = entry.width_mm.map(length).transpose()?;
        if let (Some(min), Some(width)) = (row.min_width_nm, row.width_nm) {
            if width < min {
                return Err(invalid(format!("width_mm is below min_width_mm for {:?}", entry.net)));
            }
        }
        if let Some(skew) = entry.max_skew_mm {
            row.max_skew_nm = Some(if skew == 0.0 { 0 } else { i64::from(length(skew)?) });
        }
        row.evidence.insert(0, Evidence { source: "override", detail: entry.net, weight: 1.0 });
    }
    Ok(applied.into_iter().collect())
}
