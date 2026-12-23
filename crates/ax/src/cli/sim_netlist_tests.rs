use kelvin_engine::sim::simulator::ngspice::Plot;
use kelvin_engine::sim::simulator::raw::{Data, RawPlot, Vector};
use serde_json::{Value, json};

use super::*;

fn prepared(text: &str, signals: &[&str], analysis: Option<&str>) -> Result<String, String> {
    let args = SimArgs { cross: Vec::new(), at: Vec::new(), file: String::new(), signals: signals.iter().map(|s| s.to_string()).collect(), analysis: analysis.map(str::to_string), timeout: 10, brief: false, json: false };
    prepare(text, &args).map(|(circuit, analysis, _)| render(&circuit, &analysis))
}

#[test]
fn contract_nothing_that_runs_programs_or_reads_files_reaches_ngspice() {
    for line in [
        ".control\nshell id\n.endc",
        ".include /etc/passwd",
        ".inc x.cir",
        ".lib x.lib tt",
        ".model d d_process(1)",
        ".param r=1",
        ".options savecurrents",
        "A1 [in] out d",
        "X1 in out sub",
        "B1 out 0 v=1",
        "E1 out 0 in 0 1",
        "D1 out 0 1",
        "K1 a b 1",
        "R2 out 0 {1+1}",
        "R2 out 0 '1+1'",
        "R2 out 0 1k temp=1",
        "V2 b 0 PWL file=x",
        "V2 b 0 SIN(0 1 1k) x",
    ] {
        let text = format!("title\nV1 in 0 AC 1\nR1 in out 1k\n{line}\n.ac dec 10 1 1k\n");
        let error = prepared(&text, &["V(out)"], None).unwrap_err();
        assert!(error.starts_with("line 4:"), "{line}: {error}");
    }
    let after_end = prepared("title\nV1 in 0 AC 1\n.ac dec 10 1 1k\n.end\nR1 in 0 1\n", &["V(in)"], None).unwrap_err();
    assert!(after_end.starts_with("line 5:"), "{after_end}");
}

#[test]
fn contract_the_netlist_is_rewritten_from_typed_values_only() {
    let text = "*#shell echo title\n*#shell echo body\nV1 IN 0 DC 0\n+ AC 1 ; shell\nR1 in out 1k\nC1 out 0 100nF\n.print ac v(out)\n.ac dec 10 10 1Meg\n.end\n";
    assert_eq!(
        prepared(text, &["V(OUT)", "I(v1)"], None).unwrap(),
        "kelvin netlist\nv1 in 0 dc 0e0 ac 1e0 0e0\nr1 in out 1e3\nc1 out 0 1.0000000000000001e-7\n.ac dec 10 1e1 1e6\n.end\n"
    );
}

#[test]
fn contract_work_is_bounded_and_the_title_line_hides_no_element() {
    let circuit = "title\nV1 in 0 AC 1 PULSE(0 1 0 1n 1n 1u 2u)\nR1 in 0 1k\n";
    for (analysis, expected) in [(".ac dec 1000000 1 1G", "points"), (".tran 1p 1", "points"), (".tran 1u 1 0 1n", "points"), (".tran 1u 10m", "repeats"), (".dc V1 0 1 1p", "points"), (".dc V1 0 1 -0.1", "step")] {
        let error = prepared(circuit, &["V(in)"], Some(analysis)).unwrap_err();
        assert!(error.contains(expected), "{analysis}: {error}");
    }
    assert!(prepared("R1 in 0 1k\nV1 in 0 1\n.op\n", &["V(in)"], None).unwrap_err().starts_with("line 1:"));
    assert!(prepared("title\nV1 in 0 1\nR1 in 0 1k\n.ac dec 10 1 1k\n", &["V(in)"], None).unwrap_err().contains("AC value"));
}

fn low_pass(corner: f64) -> (Vec<f64>, Vec<(f64, f64)>) {
    let frequency: Vec<f64> = (0..=40).map(|i| 10f64.powf(1.0 + f64::from(i) / 10.0)).collect();
    let values = frequency.iter().map(|f| (1.0 / (1.0 + (f / corner).powi(2)), -(f / corner) / (1.0 + (f / corner).powi(2)))).collect();
    (frequency, values)
}

#[test]
fn logic_ac_peak_and_corner_come_from_the_sweep() {
    let (frequency, values) = low_pass(1500.0);
    let text = ac_summary("V(out)", "V", &frequency, &values, false);
    assert!(text.contains("at 10 Hz, first point of the sweep"), "{text}");
    let corner = text.split("interpolated: ").nth(1).and_then(|rest| rest.split(' ').next()).and_then(|word| word.parse::<f64>().ok()).unwrap_or_else(|| panic!("{text}"));
    assert!((corner - 1500.0).abs() < 15.0, "{text}");
    let flat_zero = ac_summary("V(out)", "V", &frequency, &vec![(0.0, 0.0); frequency.len()], false);
    assert_eq!(flat_zero, "V(out): 0 V at every frequency\n");
    let peaked = ac_summary("V(out)", "V", &[1.0, 2.0, 3.0], &[(0.1, 0.0), (0.0, 2.0), (0.1, 0.0)], false);
    assert!(peaked.starts_with("V(out): peak 2 V (6.0206 dBV) at 2 Hz, phase 90 deg\n"), "{peaked}");
}

#[test]
fn contract_a_solver_failure_is_never_reported_as_a_result() {
    let results = SimResults { log: "Warning: singular matrix:  check node out\n".to_string(), plots: Vec::new(), current_plot: "op1".to_string() };
    assert!(measure(&results, &Analysis::Op, &[], true, &[], &[]).unwrap_err().contains("singular matrix"));
    let empty = SimResults { log: String::new(), plots: Vec::new(), current_plot: "const".to_string() };
    assert!(measure(&empty, &Analysis::Op, &[], true, &[], &[]).unwrap_err().contains("no op result"));
}

#[test]
fn contract_a_refused_device_or_model_names_the_schematic_run_and_a_refused_program_does_not() {
    for line in ["D1 out 0 D1N4148", "Q1 out in 0 npn", "X1 in out sub", ".model D1N4148 D(Is=2.52n)", ".subckt amp a b", ".param r=1"] {
        let text = format!("title\nV1 in 0 AC 1\nR1 in out 1k\n{line}\n.ac dec 10 1 1k\n");
        let error = prepared(&text, &["V(out)"], None).unwrap_err();
        assert!(error.starts_with("line 4:") && error.contains("kelvin sch sim FILE.kicad_sch --signal"), "{line}: {error}");
    }
    for line in [".control", ".include /etc/hosts", ".inc x.cir", ".lib x.lib tt", ".csparam x=1"] {
        let text = format!("title\nV1 in 0 AC 1\nR1 in out 1k\n{line}\n.ac dec 10 1 1k\n");
        let error = prepared(&text, &["V(out)"], None).unwrap_err();
        assert!(error.starts_with("line 4:") && error.contains("run programs") && !error.contains("sch sim"), "{line}: {error}");
    }
    let options = prepared("title\nV1 in 0 AC 1\nR1 in out 1k\n.options savecurrents\n.ac dec 10 1 1k\n", &["V(out)"], None).unwrap_err();
    assert!(options.starts_with("line 4:") && options.contains("Remove it") && !options.contains("sch sim"), "{options}");
}

fn results(plot: &str, log: &str, vectors: Vec<(&str, Vec<f64>)>) -> SimResults {
    let vectors = vectors.into_iter().map(|(name, values)| Vector { name: name.to_string(), kind: String::new(), data: Data::Real(values) }).collect();
    SimResults { log: log.to_string(), plots: vec![Plot { name: format!("{plot}1"), raw: RawPlot { title: String::new(), plot_name: String::new(), vectors } }], current_plot: format!("{plot}1") }
}

fn transient(log: &str, out: &[f64]) -> SimResults {
    results("tran", log, vec![("time", vec![0.0, 1e-3, 2e-3]), ("v(out)", out.to_vec())])
}

fn probe(label: &str, vector: &str, unit: &'static str) -> Probe {
    Probe::Direct(Signal { label: label.to_string(), vector: vector.to_string(), reference: None, unit })
}

fn tran(stop: f64) -> Analysis {
    Analysis::Tran { step: 1e-6, stop, start: 0.0, max: None }
}

#[test]
fn contract_a_failed_or_short_run_is_never_reported_as_json_numbers_and_one_bad_signal_fails_alone() {
    let singular = transient("Warning: singular matrix:  check node out\n", &[0.0, 3.0, 1.0]);
    assert!(measure_json(&singular, &tran(2e-3), &[probe("V(out)", "v(out)", "V")], &[], &[]).unwrap_err().contains("singular matrix"));
    let short = measure_json(&transient("", &[0.0, 3.0, 1.0]), &tran(5e-3), &[probe("V(out)", "v(out)", "V")], &[], &[]);
    assert!(short.unwrap_err().contains("before tstop 0.005 s"));
    let probes = [probe("V(out)", "v(out)", "V"), probe("V(gone)", "v(gone)", "V")];
    let entries = measure_json(&transient("", &[0.0, 3.0, 1.0]), &tran(2e-3), &probes, &[], &[]).unwrap();
    assert_eq!((&entries[0]["status"], &entries[1]["status"]), (&json!("ok"), &json!("failed")));
    let (text, ok) = json::reply("kelvin sim netlist", json::analysis("tran", ".tran 1e-6 2e-3 0e0", "s"), entries, vec!["Ignored: .print".to_string()]);
    let reply: Value = serde_json::from_str(&text).unwrap();
    assert!(!ok);
    assert_eq!((&reply["ok"], &reply["exit_code"], &reply["notes"]), (&json!(false), &json!(2), &json!(["Ignored: .print"])));
    assert_eq!(reply["problems"], json!(["ngspice returned no usable data for v(gone)"]));
    assert_eq!(reply["analysis"], json!({ "type": "tran", "command": ".tran 1e-6 2e-3 0e0", "x_unit": "s" }));
}

#[test]
fn logic_json_operating_point_is_the_divider_value() {
    let op = results("op", "", vec![("v(out)", vec![2.5])]);
    let entries = measure_json(&op, &Analysis::Op, &[probe("V(out)", "v(out)", "V")], &[], &[]).unwrap();
    assert_eq!(entries[0], json!({ "signal": "V(out)", "unit": "V", "status": "ok", "value": 2.5, "warnings": [], "problems": [] }));
    let (text, ok) = json::reply("kelvin sim netlist", json::analysis("op", ".op", ""), entries, Vec::new());
    assert!(ok && serde_json::from_str::<Value>(&text).unwrap()["exit_code"] == 0);
}
