use std::collections::BTreeMap;

use serde_json::Value;

pub(super) const COLUMNS: [&str; 10] = ["row_id", "metric", "op", "today", "stage_a", "stage_b", "designer", "last_green", "machine", "stage_c"];
pub(super) const SPEED: [&str; 8] = ["cancel_ms", "ms_p95", "ms", "seconds", "lay_ms_per_conn", "first_copper_s", "cancel_latency_ms", "repair_s"];
const METRICS: [(&str, &str); 37] = [
    ("ms_p95", "/window/ms_p95"),
    ("equal_full", "/window/equal_full"),
    ("intent_bytes", "/contract/intent_bytes"),
    ("intent_full_bytes", "/contract/intent_full_bytes"),
    ("status_running_bytes", "/contract/status_running_bytes"),
    ("terminal_bytes", "/contract/terminal_bytes"),
    ("accept_bytes", "/contract/accept_bytes"),
    ("cancel_bytes", "/contract/cancel_bytes"),
    ("cancel_ms", "/contract/cancel_ms"),
    ("failed_pages_cover_all", "/contract/failed_pages_cover_all"),
    ("ms", "/kelvin/repair/ms"),
    ("untouched", "/kelvin/repair/untouched"),
    ("unconnected_after", "/kelvin/repair/open_nets"),
    ("complete", "/diag/complete"),
    ("fix_true", "/diag/fix_true"),
    ("completion", "/completion"),
    ("seconds", "/time/seconds"),
    ("vias", "/vias/placed"),
    ("via_ratio", "/vias/ratio"),
    ("length_ratio", "/length/ratio"),
    ("worst_net_ratio", "/worst_net_ratio/ratio"),
    ("drc_added", "/kicad/errors_added"),
    ("drc_new", "/kicad/drc_new"),
    ("cancel_latency_ms", "/stop/cancel_latency_ms"),
    ("kept_drc_new", "/stop/kept_drc_new"),
    ("first_copper_s", "/first_copper_s"),
    ("repair_s", "/nudge/repair_s"),
    ("unrelated_changed_pct", "/nudge/unrelated_changed_pct"),
    ("deterministic", "/repeat/deterministic"),
    ("timeout", "/timeout"),
    ("lay_ms_per_conn", "/time/lay_ms_per_conn"),
    ("existing_copper_changed", "/existing/existing_copper_changed"),
    ("rerun_changes_kept", "/existing/rerun_changes_kept"),
    ("partial_equals_manual", "/existing/partial_equals_manual"),
    ("existing_changed", "/existing/existing_changed"),
    ("peak_live_bytes", "/time/peak_live_bytes"),
    ("open_after", "/kicad/open_after"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Stage {
    A,
    B,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Op {
    AtLeast,
    AtMost,
    Exactly,
}

#[derive(Clone, Debug)]
pub(super) struct Line {
    cells: [String; 10],
    op: Op,
}

#[derive(Clone, Debug)]
pub(super) struct Ledger {
    text: Vec<Result<Line, String>>,
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub(super) enum State {
    Green,
    Red,
    NotMeasured,
    NotCalibrated,
    Indicative,
}

pub(super) struct Verdict {
    pub row_id: String,
    pub state: State,
    pub measured: Option<f64>,
    pub target: String,
    pub was_green: bool,
}

pub(super) struct Report {
    pub verdicts: Vec<Verdict>,
    pub blockers: BTreeMap<String, Vec<&'static str>>,
}

impl Report {
    pub(super) fn fails(&self, close: bool) -> bool {
        !self.blockers.is_empty() || self.verdicts.iter().any(|v| (v.state == State::Red && v.was_green) || (close && matches!(v.state, State::Red | State::NotMeasured | State::Indicative)))
    }
}

pub(super) fn filled(cell: &str) -> Option<&str> {
    Some(cell.trim()).filter(|cell| !cell.is_empty() && *cell != "-")
}

impl Line {
    pub(super) fn cell(&self, column: usize) -> &str {
        &self.cells[column]
    }

    pub(super) fn op(&self) -> Op {
        self.op
    }

    fn row_name(&self) -> &str {
        self.cells[0].strip_suffix(&format!(".{}", self.cells[1])).unwrap_or(&self.cells[0])
    }

    fn target(&self, stage: Stage) -> Option<&str> {
        match stage {
            Stage::A => filled(&self.cells[4]),
            Stage::B => filled(&self.cells[5]).or_else(|| filled(&self.cells[4])),
        }
    }

    fn holds(&self, value: f64, target: f64) -> bool {
        match self.op {
            Op::AtLeast => value >= target - 1e-9,
            Op::AtMost => value <= target + 1e-9,
            Op::Exactly => (value - target).abs() <= 1e-9,
        }
    }
}

impl Ledger {
    pub(super) fn parse(text: &str) -> Result<Ledger, String> {
        let mut lines = Vec::new();
        let mut header_seen = false;
        for (at, raw) in text.lines().enumerate() {
            if raw.starts_with('#') || raw.trim().is_empty() {
                lines.push(Err(raw.to_string()));
                continue;
            }
            let cells: Vec<String> = raw.split('\t').map(str::to_string).collect();
            let cells: [String; 10] = cells.try_into().map_err(|_| format!("line {}: a ledger line has the {} tab-separated columns {COLUMNS:?}", at + 1, COLUMNS.len()))?;
            if !header_seen {
                header_seen = true;
                if cells.iter().map(String::as_str).ne(COLUMNS) {
                    return Err(format!("line {}: the header is {COLUMNS:?}", at + 1));
                }
                lines.push(Err(raw.to_string()));
                continue;
            }
            let op = match cells[2].as_str() {
                ">=" => Op::AtLeast,
                "<=" => Op::AtMost,
                "==" => Op::Exactly,
                other => return Err(format!("line {}: {other:?} is not >=, <= or ==", at + 1)),
            };
            for column in [3, 4, 5, 6, 7, 9] {
                if let Some(cell) = filled(&cells[column])
                    && cell.parse::<f64>().is_err()
                {
                    return Err(format!("line {}: {} {cell:?} is not a number", at + 1, COLUMNS[column]));
                }
            }
            lines.push(Ok(Line { cells, op }));
        }
        Ok(Ledger { text: lines })
    }

    pub(super) fn format(&self) -> String {
        let mut out = String::new();
        for line in &self.text {
            match line {
                Ok(line) => out.push_str(&line.cells.join("\t")),
                Err(raw) => out.push_str(raw),
            }
            out.push('\n');
        }
        out
    }

    pub(super) fn lines(&self) -> impl Iterator<Item = &Line> {
        self.text.iter().filter_map(|line| line.as_ref().ok())
    }

    pub(super) fn check(&self, runs: &[Value], stage: Stage) -> Report {
        let mut blockers = BTreeMap::<String, Vec<_>>::new();
        for run in runs {
            let row = run["identity"]["row"].as_str().or_else(|| run["board"].as_str()).unwrap_or("unknown");
            let args = &run["identity"]["args"];
            let repair = args["moved"].as_array().is_some_and(|names| !names.is_empty());
            let unlocked = repair || args["shove"] == true || ["unlock_nets", "unlock_regions_mm"].iter().any(|key| args[*key].as_array().is_some_and(|items| !items.is_empty()));
            let positive = |count: &Value| count.as_u64().is_some_and(|n| n > 0);
            let changed = |name: &str| positive(&run["existing"][name]);
            let copper = (repair && run["kelvin"]["repair"]["protected_changed"] != 0) || (!unlocked && changed("existing_changed")) || changed("existing_copper_changed") || changed("rerun_changes_kept") || run["existing"]["partial_equals_manual"] == false;
            for (failed, reason) in [
                (!run["error"].is_null(), "run failed"),
                (positive(&run["overclaim"]), "overclaim"),
                (copper, "copper mismatch"),
                (positive(&run["kicad"]["drc_new"]), "new KiCad DRC errors"),
                (positive(&run["stop"]["kept_drc_new"]), "new KiCad DRC errors after Stop"),
                (matches!(row, "ecc83" | "sonde" | "pic" | "pic_programmer") && run["repeat"]["deterministic"] == false, "different repeat results"),
                (positive(&run["intent"]["false_hard"]) || positive(&run["false_hard"]), "false hard intent"),
            ] {
                if failed {
                    let reasons = blockers.entry(row.to_owned()).or_default();
                    if !reasons.contains(&reason) {
                        reasons.push(reason);
                    }
                }
            }
        }
        let verdicts = self
            .lines()
            .filter_map(|line| {
                let target = line.target(stage)?;
                let row = line.row_name();
                let measured = median(runs, row, &line.cells[1]);
                let designer = designer_value(runs, row, &line.cells[1]).or_else(|| filled(&line.cells[6]).and_then(|cell| cell.parse().ok()));
                let uncalibrated = is_quality(&line.cells[1]) && matches!((designer, target.parse::<f64>()), (Some(value), Ok(bound)) if !line.holds(value, bound));
                let quiet = runs.iter().filter(|run| matches_row(run,row)).all(|run| run["identity"]["quiet"].as_bool() == Some(true));
                let invalid = runs.iter().filter(|run| matches_row(run, row)).any(|run| {
                    let name = run["identity"]["row"].as_str().unwrap_or_default();
                    blockers.contains_key(name)
                });
                let state = if invalid {
                    State::Red
                } else if uncalibrated {
                    State::NotCalibrated
                } else if measured.is_some() && SPEED.contains(&line.cells[1].as_str()) && !quiet {
                    State::Indicative
                } else {
                    match (measured, target.parse::<f64>()) {
                        (Some(value), Ok(bound)) if line.holds(value, bound) => State::Green,
                        (Some(_), _) => State::Red,
                        (None, _) => State::NotMeasured,
                    }
                };
                Some(Verdict { row_id: line.cells[0].clone(), state, measured, target: format!("{} {target}", line.cells[2]), was_green: filled(&line.cells[7]).is_some() })
            })
            .collect();
        Report { verdicts, blockers }
    }

    pub(super) fn record(&mut self, runs: &[Value], stage: Stage) -> usize {
        let report = self.check(runs, stage);
        if report.fails(false) {
            return 0;
        }
        let green: BTreeMap<&str, f64> = report.verdicts.iter().filter(|v| v.state == State::Green).filter_map(|v| Some((v.row_id.as_str(), v.measured?))).collect();
        let mut raised = 0;
        for line in self.text.iter_mut().filter_map(|line| line.as_mut().ok()) {
            let Some(&value) = green.get(line.cells[0].as_str()) else { continue };
            let better = match filled(&line.cells[7]).and_then(|old| old.parse::<f64>().ok()) {
                None => true,
                Some(old) => match line.op {
                    Op::AtLeast => value > old,
                    Op::AtMost => value < old,
                    Op::Exactly => false,
                },
            };
            if better {
                let row = line.row_name().to_string();
                let machine = runs.iter().find(|run| run["identity"]["row"].as_str() == Some(row.as_str())).map(|run| format!("{}-{}", run["identity"]["machine"]["os"].as_str().unwrap_or("?"), run["identity"]["machine"]["arch"].as_str().unwrap_or("?")));
                line.cells[7] = format!("{}", (value * 10_000.0).round() / 10_000.0);
                line.cells[8] = machine.unwrap_or_else(|| "-".to_string());
                raised += 1;
            }
        }
        raised
    }
}

pub(super) fn value_of(run: &Value, metric: &str) -> Option<f64> {
    let pointer = METRICS.iter().find(|(name, _)| *name == metric).map_or_else(|| format!("/quality/result/{metric}"), |(_, pointer)| pointer.to_string());
    match run.pointer(&pointer)? {
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        value => value.as_f64(),
    }
}

fn is_quality(metric: &str) -> bool {
    METRICS.iter().all(|(name, _)| *name != metric)
}

fn designer_value(runs: &[Value], row: &str, metric: &str) -> Option<f64> {
    runs.iter().filter(|run| run["identity"]["row"].as_str() == Some(row)).find_map(|run| run["quality"]["designer"][metric].as_f64())
}

pub(super) fn metric_names() -> impl Iterator<Item = &'static str> {
    METRICS.iter().map(|(name, _)| *name)
}

fn matches_row(run: &Value, row: &str) -> bool {
    let Some(name) = run["identity"]["row"].as_str() else { return false };
    name == row || name.split_once(".repair-").is_some_and(|(board,motion)| matches!(motion, "move" | "rotate" | "far") && (row == "repair" || row.strip_prefix("repair.") == Some(board)))
}

fn median(runs: &[Value], row: &str, metric: &str) -> Option<f64> {
    if row == "repair" || row.starts_with("repair.") {
        let mut worst: Option<f64> = None;
        let mut moves = std::collections::BTreeSet::new();
        for run in runs.iter().filter(|run| matches_row(run,row)) {
            let name = run["identity"]["row"].as_str()?;
            moves.insert(name);
            let value = value_of(run, metric)?;
            worst = Some(worst.map_or(value, |old| if metric == "untouched" {old.min(value)} else {old.max(value)}));
        }
        return worst.filter(|_| moves.len() == if row == "repair" { 12 } else { 3 });
    }
    if row == "contract" {
        let boards: &[&str] = if matches!(metric, "cancel_ms" | "cancel_bytes") {
            &["onair"]
        } else {
            &["pic", "vme.byte0", "onair"]
        };
        let mut worst: Option<f64> = None;
        for board in boards {
            let mut measured = false;
            for run in runs
                .iter()
                .filter(|r| matches_row(r, row) && r["identity"]["board"].as_str() == Some(*board))
            {
                let value = value_of(run, metric)?;
                measured = true;
                worst = Some(worst.map_or(value, |old| {
                    if metric == "failed_pages_cover_all" {
                        old.min(value)
                    } else {
                        old.max(value)
                    }
                }));
            }
            if !measured {
                return None;
            }
        }
        return worst;
    }
    if row == "diag" && metric == "complete" {
        let mut count = 0;
        let mut complete = 0;
        for run in runs {
            for key in ["failed", "skipped", "not_tried"] {
                for entry in run["kelvin"][key].as_array().into_iter().flatten() {
                    count += 1;
                    let named = |key: &str| entry[key].as_str().is_some_and(|s| !s.is_empty());
                    if named("kind") && (named("blocker") || named("blocker_reason"))
                        && (named("fix") || named("fix_reason"))
                        && (entry["kind"] != "blocked_channel" || entry["gap_um"].is_i64() && entry["need_um"].is_i64()) {
                        complete += 1;
                    }
                }
            }
        }
        return (count > 0).then(|| f64::from(complete) / f64::from(count));
    }
    let mut values: Vec<f64> = runs.iter().filter(|run| run["identity"]["row"].as_str() == Some(row)).filter_map(|run| value_of(run, metric)).collect();
    if metric == "equal_full" {
        return values.into_iter().min_by(f64::total_cmp);
    }
    values.sort_by(f64::total_cmp);
    (!values.is_empty()).then(|| values[(values.len() - 1) / 2])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TSV: &str = "# targets\nrow_id\tmetric\top\ttoday\tstage_a\tstage_b\tdesigner\tlast_green\tmachine\tstage_c\n\
sonde.seconds\tseconds\t<=\t2.76\t2.76\t2.0\t-\t1.5\tmacos-aarch64\t-\n\
sonde.completion\tcompletion\t>=\t0.958\t0.958\t1.0\t-\t-\t-\t-\n";

    fn run(seconds: f64, completion: f64, overclaim: u64) -> Value {
        json!({ "identity": { "row": "sonde", "quiet": true, "machine": { "os": "windows", "arch": "x86_64" } }, "time": { "seconds": seconds }, "completion": completion, "overclaim": overclaim })
    }

    #[test]
    fn a_row_that_was_green_and_is_red_fails_the_check() {
        let ledger = Ledger::parse(TSV).unwrap();
        let slow = ledger.check(&[run(3.0, 1.0, 0)], Stage::A);
        assert_eq!(slow.verdicts[0].state, State::Red);
        assert!(slow.fails(false));
        let never_green = ledger.check(&[run(1.0, 0.5, 0)], Stage::A);
        assert_eq!(never_green.verdicts[1].state, State::Red);
        assert!(!never_green.fails(false) && never_green.fails(true));
    }

    #[test]
    fn a_target_that_the_designer_fails_is_not_a_gate() {
        let tsv = format!("{}sonde.hv_share\thv_share\t>=\t0.56\t-\t0.7\t-\t0.72\t-\t-\n", TSV);
        let ledger = Ledger::parse(&tsv).unwrap();
        let mut measured = run(1.0, 1.0, 0);
        measured["quality"] = json!({ "designer": { "hv_share": 0.5 }, "result": { "hv_share": 0.4 } });
        let report = ledger.check(&[measured.clone()], Stage::B);
        let share = report.verdicts.iter().find(|v| v.row_id == "sonde.hv_share").unwrap();
        assert_eq!(share.state, State::NotCalibrated);
        assert!(!report.fails(false) && !report.fails(true), "seconds and completion are green");
    }

    #[test]
    fn a_bad_repeat_blocks_the_batch_before_any_last_green_changes() {
        for bad in [
            json!({"identity":{"row":"unlisted"}, "kicad":{"drc_new":1}}),
            json!({"identity":{"row":"unlisted"}, "stop":{"kept_drc_new":1}}),
            json!({"identity":{"row":"pic"}, "repeat":{"deterministic":false}}),
            json!({"identity":{"row":"ecc83"}, "error":"failed to save"}),
            json!({"board":"vme", "false_hard":1}),
            json!({"identity":{"row":"unlisted"}, "intent":{"false_hard":1}}),
            json!({"identity":{"row":"unlisted"}, "overclaim":1}),
            json!({"identity":{"row":"unlisted"}, "existing":{"existing_copper_changed":1}}),
        ] {
            let mut ledger = Ledger::parse(TSV).unwrap();
            let before = ledger.format();
            let runs = [run(1.0, 1.0, 0), bad, run(1.0, 1.0, 0)];
            assert!(ledger.check(&runs, Stage::A).fails(false), "{:?}", runs[1]);
            assert_eq!(ledger.record(&runs, Stage::A), 0);
            assert_eq!(ledger.format(), before);
        }
    }

    #[test]
    fn record_never_lowers_last_green() {
        let mut ledger = Ledger::parse(TSV).unwrap();
        assert_eq!(ledger.record(&[run(2.5, 0.97, 0)], Stage::A), 1);
        let written = ledger.format();
        assert!(written.contains("sonde.seconds\tseconds\t<=\t2.76\t2.76\t2.0\t-\t1.5\tmacos-aarch64\t-"), "{written}");
        assert!(written.contains("sonde.completion\tcompletion\t>=\t0.958\t0.958\t1.0\t-\t0.97\twindows-x86_64\t-"), "{written}");
        assert_eq!(ledger.record(&[run(1.2, 0.96, 0)], Stage::A), 1);
        let written = ledger.format();
        assert!(written.contains("\t1.2\twindows-x86_64\t") && written.contains("\t0.97\twindows-x86_64\t"), "{written}");
    }

    fn release_ledger() -> Ledger {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("checks/router-targets.tsv");
        let text = std::fs::read_to_string(path).expect("read the ledger");
        Ledger::parse(&text).expect("parse the ledger")
    }

    #[test]
    fn a_speed_row_from_a_loaded_machine_is_indicative_never_red() {
        let ledger = Ledger::parse(TSV).unwrap();
        let mut loaded = run(3.0, 1.0, 0);
        loaded["identity"]["quiet"] = json!(false);
        let report = ledger.check(&[loaded], Stage::A);
        assert_eq!(report.verdicts[0].state, State::Indicative);
        assert!(!report.fails(false));
        assert!(report.fails(true));
        let report = ledger.check(&[run(3.0, 1.0, 0)], Stage::A);
        assert_eq!(report.verdicts[0].state, State::Red);
    }

    #[test]
    fn a_debug_stop_cannot_set_the_mcp_latency_record_or_hide_an_oversize_reply() {
        let mut ledger = Ledger::parse(include_str!("../../checks/router-targets.tsv")).unwrap();
        let mut run = json!({"identity":{"row":"contract","board":"onair","quiet":false},"contract":{"cancel_ms":284.064,"cancel_bytes":4097}});
        let state = |run: &Value, id: &str| ledger.check(std::slice::from_ref(run), Stage::B).verdicts.into_iter().find(|v| v.row_id == id).unwrap().state;
        assert_eq!(state(&run, "contract.cancel_ms"), State::Indicative);
        assert_eq!(state(&run, "contract.cancel_bytes"), State::Red);
        run["identity"]["quiet"] = json!(true);
        assert_eq!(state(&run, "contract.cancel_ms"), State::Red);
        run["identity"]["quiet"] = json!(false);
        run["contract"] = json!({"cancel_ms":184.0});
        assert_eq!(state(&run, "contract.cancel_ms"), State::Indicative);
        assert_eq!(ledger.record(&[run], Stage::B), 0);
    }

    #[test]
    fn one_missed_window_fails_even_if_the_median_is_perfect_and_timing_is_loaded() {
        let ledger = release_ledger();
        let sample = |ratio: f64| json!({"identity":{"row":"window","quiet":false},"window":{"equal_full":ratio,"ms_p95":5}});
        let runs = [sample(1.0), sample(199.0 / 200.0), sample(1.0)];
        let report = ledger.check(&runs, Stage::B);
        let state = |id: &str| report.verdicts.iter().find(|v| v.row_id == id).unwrap().state;
        assert_eq!(state("window.equal_full"), State::Red);
        assert_eq!(state("window.ms_p95"), State::Indicative);
    }

    #[test]
    fn an_overclaim_makes_every_row_red() {
        let ledger = Ledger::parse(TSV).unwrap();
        let report = ledger.check(&[run(1.0, 1.0, 0), run(1.0, 1.0, 2)], Stage::A);
        assert!(report.verdicts.iter().all(|v| v.state == State::Red));
        assert!(report.fails(false));
        let mut ledger = ledger;
        assert_eq!(ledger.record(&[run(1.0, 1.0, 2)], Stage::A), 0);
    }
}
