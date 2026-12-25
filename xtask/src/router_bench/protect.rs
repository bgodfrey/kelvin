use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use kelvin_engine::core::{Engine, job::Job};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::{board::Board, out::{CTL_FOR_BOARD, Out}, write_board, zone_fill::fill_board_zones};
use kelvin_engine::project::backup::sha256_hex;
use kelvin_engine::router::pns_kicad_iface::BoardChange;
use kelvin_engine::sexpr::FormatMode;
use serde_json::json;

use super::strip::{apply, counts, drc, snapshot, strip_copper};

fn hashes(board: &Board, names: &BTreeSet<String>) -> BTreeMap<Kiid, String> {
    let stack = board.enabled_layers.cu_stack();
    board.tracks.iter().filter(|item| names.contains(board.net_name(item.net()))).map(|item| {
        let mut out = Out::new(CTL_FOR_BOARD, Some(board.copper_layer_count), &board.nets);
        out.board = Some(board);
        out.board_layers = Some(board.enabled_layers);
        out.format_track(item, &stack);
        (item.uuid(), sha256_hex(out.w.finish(FormatMode::Normal).as_bytes()))
    }).collect()
}

fn changed(before: &BTreeMap<Kiid, String>, after: &BTreeMap<Kiid, String>) -> usize {
    before.iter().filter(|(id, hash)| after.get(*id) != Some(*hash)).count()
}

pub(super) fn run(slug: &str, source: &Path) -> Result<bool, String> {
    let dir = std::env::temp_dir().join(format!("protect-{slug}-{}", std::process::id()));
    let base = snapshot(source, &dir.join("base"));
    let mut original = Engine::open(&base).map_err(|e| e.to_string())?;
    let plan = original.autoroute_input(&json!({})).and_then(|input| input.describe()).map_err(|e| e.to_string())?;
    let board = original.design().pcb();
    let rails: BTreeSet<_> = plan["intent"].as_array().into_iter().flatten()
        .filter(|row| matches!(row["role"].as_str(), Some("ground" | "power")))
        .filter_map(|row| row["net"].as_str().map(str::to_owned)).collect();
    let was = hashes(board, &rails);
    if was.is_empty() {
        return Err(format!("{slug}: no existing power or ground copper"));
    }
    let mut pads = BTreeMap::new();
    for pad in board.footprints.iter().flat_map(|fp| fp.pads.iter()) {
        *pads.entry(pad.net).or_insert(0) += 1;
    }
    let candidates: BTreeSet<_> = board.tracks.iter().map(kelvin_engine::pcb::track::BoardTrack::net).filter(|&code| {
        code > 0 && pads.get(&code) == Some(&2) && !rails.contains(board.net_name(code))
    }).collect();
    let codes: BTreeSet<_> = candidates.into_iter().take(5).collect();
    let nets: Vec<_> = codes.iter().map(|&code| board.net_name(code).to_owned()).collect();
    if nets.len() < 2 {
        return Err(format!("{slug}: too few two-pad signals"));
    }
    strip_copper(&mut original, Some(&codes))?;
    original.save().map_err(|e| e.to_string())?;
    let mut open = [0; 2];
    let mut moved = 0;
    for (i, case) in ["shove", "keep"].into_iter().enumerate() {
        let file = snapshot(&base, &dir.join(case));
        let mut engine = Engine::open(&file).map_err(|e| e.to_string())?;
        let mut args = json!({"shove":true,"nets":nets});
        if i == 1 {
            args["keep_nets"] = json!(rails);
        }
        let result = apply(&mut engine, "board.autoroute", args)?;
        if result["connections"].as_u64().unwrap_or_default() == 0 {
            return Err(format!("{slug}: no stripped connections searched"));
        }
        engine.save().map_err(|e| e.to_string())?;
        let saved = Engine::open(&file).map_err(|e| e.to_string())?;
        let report = drc(&file, &dir.join(format!("{case}.json")), Duration::from_secs(120))?;
        open[i] = counts(&report).unconnected;
        if i == 1 {
            moved = changed(&was, &hashes(saved.design().pcb(), &rails));
        }
    }
    println!("{}", json!({"identity":{"row":slug},"existing":{"existing_copper_changed":moved},"items":was.len(),"rails":rails,"signals":nets,"shove_open":open[0],"keep_open":open[1],"scratch":dir}));
    let mut pass = moved == 0 && open[1] <= open[0];
    if slug == "sonde" {
        let mut engine = Engine::open(&base).map_err(|e| e.to_string())?;
        let done = engine.autoroute_input(&json!({"nets":nets})).and_then(|input| input.run(&Job::default())).map_err(|e| e.to_string())?;
        if done.entries().len() < 2 {
            return Err("partial Keep needs two successful nets".into());
        }
        let entry = &done.entries()[0];
        let chosen = BTreeSet::from([entry.net_name.clone()]);
        let mut manual = engine.design().pcb().clone();
        for change in &entry.changes {
            let BoardChange::Add { item, .. } = change else { return Err("expected additions only".into()) };
            manual.tracks.push(item.clone());
        }
        if manual.zones.iter().any(|z| !z.is_rule_area) {
            fill_board_zones(&mut manual, &base);
        }
        let id = done.output()["run_id"].clone();
        if !engine.hand_over_autorouted(done) {
            return Err("preview became stale".into());
        }
        let reply = apply(&mut engine, "board.autoroute_accept", json!({"run_id":id,"mode":"keep_and_reroute","keep_nets":chosen}))?;
        let expected = sha256_hex(write_board(&manual).as_bytes());
        let actual = sha256_hex(write_board(engine.design().pcb()).as_bytes());
        let kept = hashes(engine.design().pcb(), &chosen);
        if kept.is_empty() || !reply["reroute_nets"].as_array().is_some_and(|names| !names.is_empty()) {
            return Err("partial Keep produced no retained copper or no rerun".into());
        }
        apply(&mut engine, "board.autoroute", json!({"nets":reply["reroute_nets"],"keep_nets":chosen,"shove":true}))?;
        let altered = changed(&kept, &hashes(engine.design().pcb(), &chosen));
        println!("{}", json!({"identity":{"row":"keep"},"existing":{"rerun_changes_kept":altered},"count":kept.len()}));
        println!("{}", json!({"identity":{"row":"accept"},"existing":{"partial_equals_manual":actual == expected},"expected":expected,"actual":actual}));
        pass &= altered == 0 && actual == expected;
    }
    Ok(pass)
}
