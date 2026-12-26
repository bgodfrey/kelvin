use std::collections::BTreeMap;

use kelvin_engine::core::{Call, Engine};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::describe::track_length;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::{json, Map, Value};

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::editor::apply_as;
use crate::kiapi::backplane as bp;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

fn nanometres(value: &Value) -> i64 {
    (value.as_f64().unwrap_or_default() * 1e6).round() as i64
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn call(group: &bp::KelvinLengthGroup, report_only: bool) -> Call {
    let mut args = json!({ "nets": group.nets, "preview": report_only, "closest": true });
    if let Some(target) = &group.target {
        args["target"] = json!(target.value_nm);
        args["closest"] = json!(false);
    }
    if let Some(within) = &group.within {
        args["within"] = json!(within.value_nm);
    }
    if !group.chip_lengths.is_empty() {
        let lengths = group.chip_lengths.iter().map(|chip| (chip.net.clone(), json!(chip.length.as_ref().map_or(0, |length| length.value_nm))));
        args["chip"] = Value::Object(lengths.collect::<Map<_, _>>());
    }
    if group.outer_share != 0.0 {
        args["outer"] = json!(group.outer_share);
    }
    Call { command: "board.match_lengths".to_owned(), args }
}

#[derive(Default)]
struct Looks {
    pads: usize,
    outer: f64,
}

fn looks(board: &Board) -> BTreeMap<String, Looks> {
    let mut looks: BTreeMap<String, Looks> = BTreeMap::new();
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        looks.entry(board.net_name(pad.net).to_owned()).or_default().pads += 1;
    }
    for item in board.tracks.iter() {
        if let BoardTrack::Track(track) = item {
            if track.layer.is_external_copper() {
                looks.entry(board.net_name(track.net).to_owned()).or_default().outer += track_length(track);
            }
        }
    }
    looks
}

fn matched_net(signal: &Value, looks: &BTreeMap<String, Looks>) -> bp::KelvinMatchedNet {
    let nets: Vec<String> = signal["nets"].as_array().into_iter().flatten().map(text).collect();
    bp::KelvinMatchedNet {
        branched: nets.iter().any(|net| looks.get(net).is_some_and(|look| look.pads > 2)),
        outer_nm: nets.iter().filter_map(|net| looks.get(net)).map(|look| look.outer).fold(0.0, f64::max).round() as i64,
        nets,
        before_nm: nanometres(&signal["before_mm"]),
        after_nm: nanometres(&signal["after_mm"]),
        target_nm: nanometres(&signal["target_mm"]),
        pair_apart_nm: nanometres(&signal["pair_apart_mm"]),
        state: text(&signal["state"]),
        why: text(&signal["why"]),
        rule: text(&signal["rule"]),
    }
}

fn matched_group(group: &bp::KelvinLengthGroup, output: &Value, looks: &BTreeMap<String, Looks>) -> bp::KelvinMatchedGroup {
    let nets: Vec<_> = output["signals"].as_array().into_iter().flatten().map(|signal| matched_net(signal, looks)).collect();
    let before = nets.iter().filter(|net| net.state != "left_out").map(|net| net.before_nm);
    let spread_before_nm = before.clone().max().unwrap_or_default() - before.min().unwrap_or_default();
    bp::KelvinMatchedGroup { name: group.name.clone(), spread_before_nm, spread_after_nm: nanometres(&output["spread_mm"]), nets }
}

impl PcbHandler {
    pub(super) fn match_lengths(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bp::KelvinMatchLengths) -> Result<bp::KelvinMatchLengthsResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if self.commits.is_active(connection, client) {
            return Err(bad_request("matching lengths is a change of its own: end the open commit first"));
        }
        if request.groups.is_empty() || request.groups.iter().any(|group| group.nets.is_empty()) {
            return Err(bad_request("each group needs its nets"));
        }
        let looks = looks(board(engine)?.1);
        let calls: Vec<Call> = request.groups.iter().map(|group| call(group, request.report_only)).collect();
        let applied = apply_as(engine, client, &calls).map_err(|error| bad_request(error.to_string()))?;
        let groups = request.groups.iter().zip(&applied.output).map(|(group, output)| matched_group(group, output, &looks)).collect();
        Ok(bp::KelvinMatchLengthsResponse { groups })
    }
}
