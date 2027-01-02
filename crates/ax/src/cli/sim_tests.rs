use kelvin_engine::sim::simulator::ngspice::{Plot, SimResults};
use kelvin_engine::sim::simulator::raw::{Data, RawPlot, Vector};

use super::*;

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn refused(words: &[&str]) -> String {
    parse(&argv(words)).unwrap_err()
}

fn transient(log: &str, out: &[f64]) -> Simulation {
    let vector = |name: &str, values: &[f64]| Vector { name: name.to_string(), kind: String::new(), data: Data::Real(values.to_vec()) };
    let raw = RawPlot { title: String::new(), plot_name: String::new(), vectors: vec![vector("time", &[0.0, 1e-3, 2e-3]), vector("/out", out)] };
    Simulation {
        supplied: Vec::new(),
        warnings: Vec::new(),
        failure: None,
        command: ".tran 1u 2m".to_string(),
        sim_type: SimType::Tran,
        options: OPTION_DEFAULT_FLAGS,
        netlist: String::new(),
        signals: argv(&["V(/out)", "V(/in)", "I(R1)"]),
        results: SimResults { log: log.to_string(), plots: vec![Plot { name: "tran1".to_string(), raw }], current_plot: "tran1".to_string() },
        integrated_noise: Vec::new(),
        measurements: Vec::new(),
        tuner_messages: Vec::new(),
    }
}

fn brief(signal: &str) -> Readout {
    readout(".tran 1u 2m", &argv(&[signal]), &[], &[], true).unwrap()
}

#[test]
fn a_tuned_value_that_is_no_number_no_longer_tunes_to_zero() {
    for words in [["--tune", "R1=abc"], ["--tune", "R1=4k7"], ["--multi-run", "R1=1k:x:3"]] {
        let error = refused(&[words[0], words[1], "a.kicad_sch"]);
        assert!(error.starts_with(words[0]) && error.contains("not a SPICE number"), "{words:?}: {error}");
    }
    let args = parse(&argv(&["--tune", "R1=4.7k", "a.kicad_sch"])).unwrap().unwrap();
    assert_eq!(args.tuners, [("R1".to_string(), 4700.0)]);
}

#[test]
fn contract_a_summary_the_run_cannot_answer_is_refused_before_it_starts() {
    for (words, expected) in [
        (&["--brief", "--command", ".tran 1u 1m"][..], "need --signal"),
        (&["--brief"], "need --signal"),
        (&["--at", "1k"], "need --signal"),
        (&["--brief", "--command", ".noise v(out) V1 dec 10 1 1k", "--signal", "onoise_spectrum"], "Run other analyses without them"),
        (&["--brief", "--command", ".ac dec 10 1 1k", "--signal", "V(/out) (phase)"], "read magnitudes"),
        (&["--brief", "--command", ".ac dec 10 1 1k", "--signal", "P(R1)"], "no AC summary"),
        (&["--command", ".op", "--signal", "V(/out)", "--at", "1m"], "--at needs a sweep"),
        (&["--command", ".tran 1u 1m", "--signal", "V(/out)", "--cross", "1Hz"], "needs a number in V"),
    ] {
        let mut words = words.to_vec();
        words.push("a.kicad_sch");
        let error = refused(&words);
        assert!(error.contains(expected), "{words:?}: {error}");
    }
    let many: Vec<String> = (0..9).map(|i| format!("V(/n{i})")).collect();
    assert!(readout(".tran 1u 1m", &many, &[], &[], true).unwrap_err().contains("at most 8"));
}

#[test]
fn contract_a_failed_or_short_run_is_never_summarized() {
    let singular = transient("Warning: singular matrix:  check node out\n", &[0.0, 3.0, 1.0]);
    assert!(measured(&singular, &brief("V(/out)")).unwrap_err().contains("singular matrix"));
    let mut short = transient("", &[0.0, 3.0, 1.0]);
    short.command = ".tran 1u 5m".to_string();
    assert!(measured(&short, &brief("V(/out)")).unwrap_err().contains("before tstop 0.005 s"));
}

#[test]
fn contract_a_missing_fourier_table_or_a_failed_run_is_an_error_without_brief() {
    let table = "Fourier analysis for v(/out):\n  No. Harmonics: 2, THD: 5 %, Gridsize: 200\n0 0 0.5 0 0 0\n1 1000 2.0 -45 1 0\n";
    let asked = |signal: &str| [(signal.to_string(), "1k".to_string())];
    let ran = transient(table, &[0.0, 3.0, 1.0]);
    assert_eq!(solved(&ran, &asked("V(/out)")), Ok(()));
    let absent = solved(&ran, &asked("V(/outt)")).unwrap_err();
    assert!(absent.starts_with("no Fourier result for V(/outt) at 1k: ngspice returned no table for it. Try V(/out), "), "{absent}");
    let failed = transient("Warning: singular matrix:  check node out\n", &[0.0, 3.0, 1.0]);
    assert!(solved(&failed, &[]).unwrap_err().contains("singular matrix"));
}

#[test]
fn contract_a_workbook_or_an_empty_command_is_never_silently_ignored() {
    for words in [
        &["--workbook", "w.wbk", "--signal", "V(/out)"][..],
        &["--workbook", "w.wbk", "--command", ".op"],
        &["--workbook", "w.wbk", "--signal", "V(/out)", "--brief"],
    ] {
        let mut words = words.to_vec();
        words.push("a.kicad_sch");
        assert!(refused(&words).contains("cannot be combined with --command, --signal"), "{words:?}");
    }
    assert!(parse(&argv(&["--workbook", "w.wbk", "--tune", "R1=4.7k", "a.kicad_sch"])).unwrap().is_some());
    for command in ["", "   "] {
        let error = refused(&["--command", command, "--signal", "V(/out)", "a.kicad_sch"]);
        assert!(error.starts_with("--command:") && error.contains("it is empty"), "{command:?}: {error}");
    }
}
