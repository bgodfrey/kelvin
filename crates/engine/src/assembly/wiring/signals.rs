use regex::Regex;
use std::sync::LazyLock;

pub(super) fn name(raw: &str) -> String {
    let label = raw.rsplit('/').next().unwrap_or_default().trim().to_ascii_uppercase();
    if label.starts_with("NET-(") || label.starts_with("UNCONNECTED-") || label.starts_with("NET-<") {
        String::new()
    } else {
        label
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Rail {
    Known(f64),
    Unknown,
}

pub(super) fn rail(label: &str) -> Option<Rail> {
    static VOLTS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|_)([+-]?[0-9]+)(?:\.([0-9]+)V|V([0-9]*))(?:_|$)").expect("voltage pattern"));
    if let Some(caps) = VOLTS.captures(label) {
        let fraction = caps.get(2).or_else(|| caps.get(3))?.as_str();
        return format!("{}.{fraction}", &caps[1]).parse().ok().map(Rail::Known);
    }
    for word in label.split('_') {
        match word.trim_start_matches('+') {
            "GND" | "AGND" | "DGND" | "PGND" | "GNDA" | "GNDD" | "GROUND" => return Some(Rail::Known(0.0)),
            "VBAT" | "VBUS" | "VCC" | "VDD" | "VIN" | "VOUT" | "VSS" | "AVDD" | "DVDD" => return Some(Rail::Unknown),
            _ => {}
        }
    }
    None
}

fn ends(a: &str, b: &str, x: &str, y: &str) -> bool {
    matches!((a.strip_suffix(x), b.strip_suffix(y)), (Some(left), Some(right)) if left == right)
}

pub(super) fn crossed(a: &str, b: &str) -> bool {
    [("_P", "_N"), ("+", "-"), ("DP", "DM"), ("CANH", "CANL"), ("A", "B")]
        .iter()
        .any(|(x, y)| ends(a, b, x, y) || ends(b, a, x, y))
}

fn serial(label: &str) -> Option<bool> {
    label.split(['_', '.']).find_map(|word| match word {
        "TX" | "TXD" => Some(true),
        "RX" | "RXD" => Some(false),
        _ => None,
    })
}

pub(super) fn agrees(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if let (Some(x), Some(y)) = (serial(a), serial(b)) {
        return x != y;
    }
    a == b || matches!((rail(a),rail(b)), (Some(Rail::Known(x)),Some(Rail::Known(y))) if x == y)
}
