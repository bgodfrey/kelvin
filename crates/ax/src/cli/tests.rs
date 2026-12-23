use kelvin_engine::jobs::*;
use serde_json::{Value, json};

use crate::cli::schema::job_from_json;
use crate::cli::{execute, job_from_argv};

const EXISTING_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

fn argv(line: &str, input: &str) -> Vec<String> {
    let mut words: Vec<String> = ["kicad-cli"].into_iter().chain(line.split_whitespace()).map(String::from).collect();
    words.push(input.to_string());
    words
}

fn from_line(line: &str) -> Job {
    job_from_argv(&argv(line, EXISTING_FILE)).unwrap_or_else(|failure| panic!("{line}: {failure:?}"))
}

fn from_json(path: &str, mut arguments: Value) -> Job {
    arguments["input"] = json!(EXISTING_FILE);
    let words: Vec<&str> = path.split(' ').collect();
    job_from_json(&words, &arguments).unwrap_or_else(|failure| panic!("{path}: {failure:?}"))
}

fn failure_of(line: &str) -> (i32, String) {
    let failure = job_from_argv(&argv(line, EXISTING_FILE)).expect_err("the command line is refused");
    (failure.code, failure.message.unwrap_or_default())
}

#[test]
fn line_and_json_build_the_same_job_for_each_command() {
    struct Case {
        label: &'static str,
        line: &'static str,
        json_path: &'static str,
        json: Value,
        check: fn(&str, &Job),
    }
    let cases = [
        Case {
            label: "gerbers_line_and_json_build_the_same_job",
            line: "pcb export gerbers -o out/ --layers F.Cu,B.Cu --no-x2 --precision 5 --erd --subtract-soldermask -D A=1 -D B=2",
            json_path: "pcb export gerbers",
            json: json!({
                "output": "out/", "layers": "F.Cu,B.Cu", "no_x2": true, "precision": 5, "exclude_refdes": true,
                "subtract_soldermask": true, "define_var": ["A=1", "B=2"]
            }),
            check: |label, job| {
                let Job::ExportPcbGerbers(gerbers) = job else { panic!("{label}: not a gerbers job") };
                assert_eq!(gerbers.base.output_path, "out/", "{label}");
                assert_eq!(gerbers.plot.filename, EXISTING_FILE, "{label}");
                assert_eq!(gerbers.plot.arg_layers.as_deref(), Some("F.Cu,B.Cu"), "{label}");
                assert!(!gerbers.gerber.use_x2_format, "{label}");
                assert!(gerbers.gerber.include_netlist_attributes, "{label}");
                assert_eq!(gerbers.gerber.precision, 5, "{label}");
                assert!(!gerbers.plot.plot_ref_des, "{label}");
                assert!(gerbers.plot.plot_footprint_values, "{label}");
                assert!(gerbers.plot.subtract_solder_mask_from_silk, "{label}");
                assert_eq!(gerbers.base.var_overrides.get("B").map(String::as_str), Some("2"), "{label}");
            },
        },
        Case {
            label: "drill_line_and_json_build_the_same_job",
            line: "pcb export drill --format gerber --excellon-units in --excellon-separate-th --generate-map --map-format svg",
            json_path: "pcb export drill",
            json: json!({ "format": "gerber", "excellon_units": "in", "excellon_separate_th": true, "generate_map": true, "map_format": "svg" }),
            check: |label, job| {
                let Job::ExportPcbDrill(drill) = job else { panic!("{label}: not a drill job") };
                assert_eq!(drill.format, DrillFormat::Gerber, "{label}");
                assert_eq!(drill.drill_units, DrillUnits::Inch, "{label}");
                assert!(!drill.excellon_combine_pth_npth, "{label}");
                assert!(drill.generate_map, "{label}");
                assert_eq!(drill.map_format, DrillMapFormat::Svg, "{label}");
                assert_eq!(drill.gerber_precision, 6, "{label}");
            },
        },
        Case {
            label: "drc_line_and_json_build_the_same_job",
            line: "pcb drc --format json --severity-error --severity-warning --units mils --schematic-parity --refill-zones --exit-code-violations",
            json_path: "pcb drc",
            json: json!({
                "format": "json", "severity_error": true, "severity_warning": true, "units": "mils", "schematic_parity": true,
                "refill_zones": true, "exit_code_violations": true
            }),
            check: |label, job| {
                let Job::PcbDrc(drc) = job else { panic!("{label}: not a DRC job") };
                assert_eq!(drc.rc.format, RcFormat::Json, "{label}");
                assert_eq!(drc.rc.units, RcUnits::Mils, "{label}");
                assert_eq!(drc.rc.severity, RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING, "{label}");
                assert!(drc.parity && drc.refill_zones && drc.rc.exit_code_violations, "{label}");
                assert_eq!(drc.rc.filename, EXISTING_FILE, "{label}");
                assert_eq!(failure_of("pcb drc --units furlongs"), (1, "Invalid units specified".to_string()), "{label}");
            },
        },
        Case {
            label: "sch_export_pdf_line_and_json_build_the_same_job",
            line: "sch export pdf -o out.pdf -t Dark --pages 1,,3 -b --exclude-pdf-metadata -n --variant A",
            json_path: "sch export pdf",
            json: json!({ "output": "out.pdf", "theme": "Dark", "pages": "1,,3", "black_and_white": true, "exclude_pdf_metadata": true, "no_background_color": true, "variant": ["A"] }),
            check: |label, job| {
                let Job::ExportSchPlot(pdf) = job else { panic!("{label}: not a plot job") };
                assert_eq!(pdf.plot.plot_format, SchPlotFormat::Pdf, "{label}");
                assert_eq!(pdf.plot.plot_pages, ["1", "3"], "{label}");
                assert!(!pdf.plot.plot_all, "{label}");
                assert!(pdf.plot.black_and_white, "{label}");
                assert!(!pdf.plot.pdf_metadata && pdf.plot.pdf_property_popups && pdf.plot.pdf_hierarchical_links, "{label}");
                assert!(!pdf.plot.use_background_color, "{label}");
                assert_eq!(pdf.plot.theme, "Dark", "{label}");
                assert_eq!(pdf.plot.variant_names, ["A"], "{label}");
                assert_eq!(pdf.base.output_path, "out.pdf", "{label}");
                assert!(!pdf.base.output_path_is_directory, "{label}");
            },
        },
        Case {
            label: "sch_erc_line_and_json_build_the_same_job",
            line: "sch erc --severity-all --format json -o erc.json",
            json_path: "sch erc",
            json: json!({ "severity_all": true, "format": "json", "output": "erc.json" }),
            check: |label, job| {
                let Job::SchErc(erc) = job else { panic!("{label}: not an ERC job") };
                assert_eq!(erc.rc.severity, RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION, "{label}");
                assert_eq!(erc.rc.format, RcFormat::Json, "{label}");
                assert_eq!(erc.base.output_path, "erc.json", "{label}");
                assert_eq!(erc.rc.units, RcUnits::Mm, "{label}");
            },
        },
        Case {
            label: "render_line_and_json_build_the_same_job",
            line: "pcb render -o board.jpg -w 800 --side bottom --quality high --rotate -45,0,45 --light-top 0.5 --zoom 2.5",
            json_path: "pcb render",
            json: json!({ "output": "board.jpg", "width": 800, "side": "bottom", "quality": "high", "rotate": "-45,0,45", "light_top": "0.5", "zoom": 2.5 }),
            check: |label, job| {
                let Job::PcbRender(render) = job else { panic!("{label}: not a render job") };
                assert_eq!((render.width, render.height), (800, 900), "{label}");
                assert_eq!(render.side, RenderSide::Bottom, "{label}");
                assert_eq!(render.quality, RenderQuality::High, "{label}");
                assert_eq!(render.format, RenderFormat::Jpeg, "{label}");
                assert_eq!([render.rotation_x, render.rotation_y, render.rotation_z], [-45.0, 0.0, 45.0], "{label}");
                assert_eq!(render.light_top_intensity, [0.5; 3], "{label}");
                assert_eq!(render.zoom, 2.5, "{label}");
                assert_eq!(render.appearance_preset, "follow_plot_settings", "{label}");
                assert_eq!(failure_of("pcb render -o board.bmp"), (1, "Invalid image format".to_string()), "{label}");
            },
        },
        Case {
            label: "jobset_run_line_and_json_build_the_same_job",
            line: "jobset run --stop-on-error -f jobs.kicad_jobset --output Fab",
            json_path: "jobset run",
            json: json!({ "stop_on_error": true, "file": "jobs.kicad_jobset", "output": "Fab" }),
            check: |label, job| {
                assert_eq!(
                    job,
                    &Job::JobsetRun(JobsetRun {
                        project_file: EXISTING_FILE.to_string(),
                        jobset_file: "jobs.kicad_jobset".to_string(),
                        output_key: "Fab".to_string(),
                        stop_on_error: true,
                    }),
                    "{label}"
                );
            },
        },
    ];
    for case in cases {
        let job = from_line(case.line);
        let json_job = from_json(case.json_path, case.json);
        assert_eq!(job, json_job, "{}", case.label);
        (case.check)(case.label, &job);
    }
    let mut words = argv("pcb render -o board.jpg -w 800 --side bottom --quality high --rotate -45,0,45 --light-top 0.5 --zoom 2.5", EXISTING_FILE);
    words.insert(words.len() - 1, "--background".to_string());
    words.insert(words.len() - 1, "clear".to_string());
    assert_eq!(job_from_argv(&words).expect_err("an unknown background is refused").message.as_deref(), Some("Invalid background"), "render_line_and_json_build_the_same_job");
}

fn jobset_project(name: &str, jobs: Value) -> (std::path::PathBuf, Vec<String>) {
    let directory = crate::ax::tests::scratch(&format!("jobset-{name}"));
    std::fs::write(directory.join("demo.kicad_pro"), "{}").expect("the project is written");
    let jobset = json!({
        "jobs": jobs,
        "meta": { "version": 1 },
        "outputs": [{ "id": "dest", "type": "folder", "description": "", "only": [], "settings": { "output_path": "out/" } }]
    });
    std::fs::write(directory.join("demo.kicad_jobset"), jobset.to_string()).expect("the jobset is written");
    let words = ["kicad-cli", "jobset", "run", "-f"].map(String::from).into_iter().chain([
        directory.join("demo.kicad_jobset").to_string_lossy().into_owned(),
        directory.join("demo.kicad_pro").to_string_lossy().into_owned(),
    ]);
    (directory, words.collect())
}

fn command_job(id: &str, command: &str) -> Value {
    json!({ "id": id, "type": "special_execute", "description": "", "settings": { "command": command, "ignore_exit_code": false, "record_output": true } })
}

#[test]
fn a_jobset_runs_its_jobs_and_fills_the_destination() {
    let (directory, words) = jobset_project("pass", json!([command_job("say", "echo hello jobset")]));
    let outcome = execute(&words);
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert!(outcome.stdout.contains("| Running job 1: Execute command"));
    assert!(outcome.stdout.contains("hello jobset"));
    assert!(outcome.stdout.contains("1 jobs succeeded, 0 job failed"));
    assert!(directory.join("out/say.log").is_file());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_failed_job_fails_the_run_and_leaves_the_destination_empty() {
    let (directory, words) = jobset_project("fail", json!([command_job("bad", "exit 3")]));
    let outcome = execute(&words);
    assert_eq!(outcome.code, 6);
    assert!(outcome.stdout.contains("0 jobs succeeded, 1 job failed"));
    assert!(!directory.join("out").exists());
    let _ = std::fs::remove_dir_all(directory);
}
