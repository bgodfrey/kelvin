use serde::Serialize;
use serde_json::Value;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::expr::item::ItemId;
use crate::pcb::track::BoardTrack;

use super::pcb_route_auto::{Plan, layers_of};
use super::pcb_route_field::PITCH;
use super::pcb_route_limits::apart;
use super::pcb_route_plan::end_name;
use super::pcb_route_report::FailureDiagnostic;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FailureKind {
    BlockedChannel,
    ViaTooLarge,
    PlaneSplit,
    StarvedThermal,
    NoPlaneSite,
    ZoneKeepsPadOut,
    LengthUnsatisfiable,
    TimeBudget,
    NoPadLayer,
    RuleForbids,
    Unknown,
}

pub(super) fn kind_of(reason: &str, neck: &Value) -> FailureKind {
    use FailureKind::*;
    if reason.contains("PlaneSplit:") {
        PlaneSplit
    } else if reason.strip_prefix("the route would break a design rule: ").is_some_and(|detail| detail.starts_with(DrcCode::StarvedThermal.title())) {
        StarvedThermal
    } else if reason.starts_with("NoPlaneSite:") {
        NoPlaneSite
    } else if reason.starts_with("ZoneKeepsPadOut:") {
        ZoneKeepsPadOut
    } else if reason.starts_with("the length rule cannot be met") || reason.starts_with("the skew rule cannot be met")
        || reason.strip_prefix("the route would break a design rule: ").is_some_and(|detail| {
            [DrcCode::DiffPairUncoupledLengthTooLong, DrcCode::SkewOutOfRange, DrcCode::LengthOutOfRange]
                .iter().any(|code| detail.starts_with(code.title()))
        })
    {
        LengthUnsatisfiable
    } else if reason == "time_limit" || reason.starts_with("TimeBudget") {
        TimeBudget
    } else if reason.contains("no signal layer") || reason.starts_with("the connection has no layer") || reason.starts_with("NoPadLayer") {
        NoPadLayer
    } else if reason.contains("disallow") || reason.contains("not allowed") || reason.starts_with("RuleForbids") {
        RuleForbids
    } else if neck["short_nm"].as_i64().is_some_and(|short| short > 0) {
        if neck["via"] == true { ViaTooLarge } else { BlockedChannel }
    } else {
        Unknown
    }
}

impl FailureDiagnostic {
    pub(super) fn new(reason: &str, neck: &Value, at: V2, layer: Option<String>) -> Self {
        Self {
            kind: kind_of(reason, neck),
            at_mm: [f64::from(at.x) / 1e6, f64::from(at.y) / 1e6],
            layer,
            blocker: None,
            blocker_reason: Some("the search identified no single obstacle"),
            gap_um: None,
            need_um: None,
            fix: None,
            fix_reason: Some("no rule for this case"),
        }
    }

    pub(super) fn identify(&mut self, name: String) {
        if !name.is_empty() {
            self.blocker = Some(name.chars().take(160).collect());
            self.blocker_reason = None;
        }
    }

    pub(super) fn suggest(&mut self, text: String) {
        if text.chars().count() <= 160 {
            self.fix = Some(text);
            self.fix_reason = None;
        } else {
            self.fix_reason = Some("the suggestion exceeds the report limit");
        }
    }

    fn length_hint(&mut self, reason: &str, net: &str) {
        let mm = |text: &str| text.strip_suffix(" mm")?.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
        if let Some((prefix, values)) = reason.rsplit_once(" maximum uncoupled length ")
            && let Some((_, rule)) = prefix.split_once(" (")
            && let Some((limit, actual)) = values.strip_suffix(')').and_then(|s| s.split_once("; actual "))
        {
            self.identify(rule.to_owned());
            if let (Some(limit), Some(actual)) = (mm(limit), mm(actual))
                && actual > limit
            {
                self.suggest(format!("Reduce uncoupled length on the pair by {:.4} mm to meet {rule}.", actual - limit));
            }
            return;
        }
        let Some((start, rest)) = reason.split_once("rule '") else { return };
        let Some((rule, bounds)) = rest.split_once('\'') else { return };
        self.identify(rule.to_owned());
        let delta = if let Some((limit, actual)) = bounds.strip_suffix(')').and_then(|s| s.split_once("; actual ")) {
            let value = limit.strip_prefix(" min length ").or_else(|| limit.strip_prefix(" max length "));
            value.and_then(mm).zip(mm(actual)).map(|(a, b)| a - b)
        } else if let Some(limit) = bounds.strip_prefix(" allows at most ") {
            start.strip_suffix(" and ").and_then(|s| s.rsplit_once("routed length is "))
                .and_then(|(_, actual)| mm(actual)).zip(mm(limit)).map(|(a, b)| b - a)
        } else {
            start.strip_suffix(" short of ").and_then(|s| s.rsplit_once(": ")).and_then(|(_, short)| mm(short))
        };
        if let Some(delta) = delta.filter(|v| *v != 0.0) {
            let action = if delta > 0.0 { "Lengthen" } else { "Shorten" };
            self.suggest(format!("{action} the matched path on {net} by {:.4} mm to meet {rule}.", delta.abs()));
        }
    }

    pub(super) fn zone(&mut self, board: &Board, item: ItemRef) {
        let ItemRef::Zone(i) = item else { return };
        let zone = &board.zones[i as usize];
        let name = format!("zone {} ({})", end_name(board, item), board.net_name(zone.net));
        self.identify(name.clone());
        let clearance = grid(i64::from(zone.clearance));
        match self.kind {
            FailureKind::ZoneKeepsPadOut => self.suggest(format!("Check {name} pad connection ({:?}) and {clearance:.2} mm clearance, then refill.", zone.pad_connection)),
            FailureKind::NoPlaneSite => self.suggest(format!("Leave a through-via site in {name} within 1.50 mm of the pad. Check {clearance:.2} mm clearance.")),
            _ => {}
        }
    }
}

fn grid(nm: i64) -> f64 {
    ((nm as f64) / 50_000.0).round() / 20.0
}

pub(super) fn fix_for(d: &mut FailureDiagnostic, board: &Board, plan: &Plan, index: usize, at: V2, item: Option<ItemId>, entry: &Value, explicit_width: bool) {
    use FailureKind::*;
    let connection = &plan.connections[index];
    let net = board.net_name(connection.net);
    let pad = || end_name(board, connection.source);
    let reason = entry["reason"].as_str().unwrap_or_default();
    let neck = &entry["neck"];
    match d.kind {
        BlockedChannel => {
            let Some(width) = neck["width_nm"].as_i64() else { return };
            let (Some(need), Some(gap)) = (d.need_um, d.gap_um) else { return };
            let short = (need - gap).max(0);
            let allowed = (width - short * 1000).div_euclid(50_000) * 50_000;
            if !explicit_width && neck["needed_nm"].is_number() && allowed > 0 && allowed < width && neck["min_width_nm"].as_i64().is_some_and(|min| allowed >= min) {
                let exit = [(connection.from, connection.source), (connection.to, connection.target)]
                    .into_iter()
                    .find(|(point, end)| matches!(end, ItemRef::Pad { .. }) && apart(at, *point) <= f64::from(2 * PITCH))
                    .map_or_else(String::new, |(_, end)| format!(" at {}", end_name(board, end)));
                let mm = grid(allowed);
                d.suggest(format!("Allow {mm:.2} mm track width{exit}, or lower the class width of {net} to {mm:.2} mm."));
                return;
            }
            let shift = ((short + 49) / 50).max(1) as f64 / 20.0;
            match item {
                Some(ItemId::Track(i)) if matches!(&board.tracks[i as usize], BoardTrack::Track(_)) && plan.movable(board, &board.tracks[i as usize]) => {
                    if let Some(name) = &d.blocker {
                        d.suggest(format!("Nudge {name} by {:.2} mm away from the channel.", shift + 0.05));
                    }
                }
                Some(ItemId::Pad { footprint, pad }) => {
                    let fp = &board.footprints[footprint as usize];
                    let centre = fp.pads[pad as usize].pos;
                    let distance = apart(centre, at);
                    if !fp.locked && distance > 0.0 && !fp.reference().is_empty() {
                        let step = |x: i32, y: i32| ((f64::from(x) - f64::from(y)) * shift * 20.0 / distance).round() / 20.0;
                        d.suggest(format!("Move {} away from the channel by X {:+.2} mm, Y {:+.2} mm.", fp.reference(), step(centre.x, at.x), step(centre.y, at.y)));
                    }
                }
                _ => {}
            }
        }
        StarvedThermal => d.suggest(format!("Leave room for thermal spokes when routing {net}. Try the opposite layer, then refill and check the pour.")),
        PlaneSplit => {
            if let Some(cut) = reason.strip_prefix("PlaneSplit: the route would cut a zone of ").and_then(|cut| cut.split_once(" off from its net")).map(|(net, _)| net) {
                d.identify(format!("{cut} pour"));
                d.suggest(format!("Route {net} around the {cut} pour or change layers. Refill and check connectivity."));
                return;
            }
            let layers = &plan.layers_for[index];
            if let Some(other) = layers.middle.iter().copied().find(|&layer| layers.vias && !layers.source.contains(&layer) && plan.map.reference(layer, connection.from) > 0) {
                d.suggest(format!("Route {net} on {} with a via near {}.", board.layer_name(other), pad()));
            } else if let Some(layer) = &d.layer {
                d.suggest(format!("Check the reference pour for {layer} near {} ({:.2}, {:.2} mm).", pad(), grid(at.x.into()), grid(at.y.into())));
            }
        }
        NoPlaneSite | ZoneKeepsPadOut => d.zone(board, connection.target),
        LengthUnsatisfiable => d.length_hint(reason, net),
        NoPadLayer => {
            let end = if plan.layers_for[index].source.is_empty() { connection.source } else { connection.target };
            d.identify(end_name(board, end));
            let own = layers_of(board, end);
            if let Some(layer) = plan.protect.off_power(&own) {
                d.suggest(format!("Add {} to the layers for {net}.", board.layer_name(layer)));
            } else if let Some(&layer) = own.first() {
                d.suggest(format!("Set the type of {} to signal in Board Setup.", board.layer_name(layer)));
            }
        }
        RuleForbids if d.blocker.is_none() => d.identify(reason.to_owned()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vme_length_rejections_name_the_rule_and_distinguish_pair_coupling_from_path_length() {
        for (reason, rule, fix) in [
            ("the route would break a design rule: Differential uncoupled length too long (zdiff_100R_inner maximum uncoupled length 5.0000 mm; actual 27.2308 mm)", "zdiff_100R_inner", "Reduce uncoupled length on the pair by 22.2308 mm to meet zdiff_100R_inner."),
            ("the length rule cannot be met: Track length out of range (rule 'length_DDR_Byte0' min length 29.5000 mm; actual 29.4286 mm)", "length_DDR_Byte0", "Lengthen the matched path on DQ5 by 0.0714 mm to meet length_DDR_Byte0."),
            ("the length rule cannot be met: the routed length is 31.369 mm and rule 'Byte0' allows at most 30.500 mm", "Byte0", "Shorten the matched path on DQ5 by 0.8690 mm to meet Byte0."),
            ("the length rule cannot be met: 2.899 mm short of rule 'Byte0': no straight stretch of at least 1.000 mm was laid", "Byte0", "Lengthen the matched path on DQ5 by 2.8990 mm to meet Byte0."),
        ] {
            let mut d = FailureDiagnostic::new(reason, &Value::Null, V2::new(0, 0), None);
            assert_eq!(d.kind, FailureKind::LengthUnsatisfiable);
            d.length_hint(reason, "DQ5");
            assert_eq!(d.blocker.as_deref(), Some(rule));
            assert_eq!(d.fix.as_deref(), Some(fix));
            assert_eq!((d.fix_reason, d.blocker_reason), (None, None));
        }
    }

    #[test]
    fn every_reason_string_in_the_code_maps_to_a_kind() {
        use FailureKind::*;
        let cases = [
            ("the router did not take the narrower track width", Unknown),
            ("the route ended before its end point", Unknown),
            ("the start pad is on no signal layer", NoPadLayer),
            ("the start pads are on no signal layer", NoPadLayer),
            ("the pair ended before its end", Unknown),
            ("the pair ends on no item of its two nets", Unknown),
            ("it would change a track that was there", Unknown),
            ("the connection has no layer to route on", NoPadLayer),
            ("the start point has no room for a track of this width on its layers", Unknown),
            ("the router moved a via to a place that takes none", Unknown),
            ("PlaneSplit: the laid track crosses a gap in the reference plane", PlaneSplit),
            ("PlaneSplit: crossing a gap in the reference plane", PlaneSplit),
            ("PlaneSplit: the detour changed width or did not use exactly one via", PlaneSplit),
            ("PlaneSplit: the bridge needs the original width and one via near each end", PlaneSplit),
            ("no path within {budget} cells of search", Unknown),
            ("no path within {} mm of the connection", Unknown),
            ("NoPlaneSite: no fill within 2.5 mm", NoPlaneSite),
            ("ZoneKeepsPadOut: check the zone connection and pad clearance", ZoneKeepsPadOut),
            ("the length rule cannot be met: 'Clock'", LengthUnsatisfiable),
            ("the route would break a design rule: Skew between tracks out of range", LengthUnsatisfiable),
            ("the route would break a design rule: Differential pair gap out of range", Unknown),
            ("time_limit", TimeBudget),
            ("stopped", Unknown),
            ("RuleForbids: antenna", RuleForbids),
        ];
        for (reason, expected) in cases {
            assert_eq!(kind_of(reason, &Value::Null), expected, "{reason}");
        }
        for source in [include_str!("pcb_route_connect.rs"), include_str!("pcb_route_field.rs"), include_str!("pcb_route_auto.rs"), include_str!("pcb_route_limits.rs")] {
            for marker in ["Err(\"", "reason: \"", "reasons.push(\"", "reason = \"", "=> format!(\"no path"] {
                for rest in source.split(marker).skip(1) {
                    let literal = rest.split('"').next().unwrap();
                    let reason = if marker.ends_with("no path") { format!("no path{literal}") } else { literal.to_owned() };
                    assert!(cases.iter().any(|&(known, _)| known == reason), "unclassified reason {reason}");
                }
            }
        }
        assert_eq!(kind_of("", &json!({"short_nm":22000,"via":false})), BlockedChannel);
        assert_eq!(kind_of("", &json!({"short_nm":22000,"via":true})), ViaTooLarge);
    }
}
