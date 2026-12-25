use std::path::{Path, PathBuf};
use std::{env, fs};

use super::{Case, Input, Source};

use crate::fs_util::kicad_ref;

const FAILING_SET_BOARDS: usize = 3;
const KICAD_NONDETERMINISTIC: &[&str] = &["pcb-upgrade__complex_hierarchy__force"];

struct JobSpec {
    words: &'static [&'static str],
    source: Source,
    sets: &'static [(&'static str, &'static [&'static str])],
}

const JOBS: &[JobSpec] = &[
    JobSpec { words: &["pcb", "upgrade"], source: Source::Pcb, sets: &[("plain", &[]), ("force", &["--force"]), ("missing-input", &[])] },
    JobSpec { words: &["sch", "upgrade"], source: Source::Sch, sets: &[("plain", &[]), ("force", &["--force"]), ("missing-input", &[])] },
    JobSpec {
        words: &["fp", "upgrade"],
        source: Source::FpLibrary,
        sets: &[("plain", &[]), ("force-output", &["--force", "-o", "upgraded.pretty"]), ("output-conflict", &["--force", "-o", "{input}"])],
    },
    JobSpec {
        words: &["sym", "upgrade"],
        source: Source::SymLibrary,
        sets: &[("plain", &[]), ("force-output", &["--force", "-o", "upgraded.kicad_sym"]), ("missing-input", &[])],
    },
    JobSpec {
        words: &["pcb", "drc"],
        source: Source::Pcb,
        sets: &[
            ("default", &[]),
            ("json-all-inch", &["--format", "json", "--severity-all", "--units", "in", "-o", "out/drc.json"]),
            ("missing-input", &["--severity-all"]),
            ("errors-mils", &["--severity-error", "--units", "mils"]),
            ("json-warnings-exclusions", &["--format", "json", "--severity-warning", "--severity-exclusions"]),
            ("json-parity-exit", &["--format", "json", "--schematic-parity", "--exit-code-violations", "-o", "out/parity.json"]),
            ("json-all-track-errors-var", &["--format", "json", "--severity-all", "--all-track-errors", "-D", "KELVIN_TEST=1", "-o", "out/drc-${KELVIN_TEST}.json"]),
            ("json-refill-save", &["--format", "json", "--refill-zones", "--save-board"]),
        ],
    },
    JobSpec {
        words: &["sch", "erc"],
        source: Source::Sch,
        sets: &[
            ("default", &[]),
            ("json-all-exit", &["--format", "json", "--severity-all", "--exit-code-violations", "--units", "mils"]),
            ("missing-input", &[]),
            ("errors-inch", &["--severity-error", "--units", "in"]),
            ("all-mils", &["--severity-all", "--units", "mils", "-o", "out/erc.rpt"]),
            ("json-warnings-exclusions-var", &["--format", "json", "--severity-warning", "--severity-exclusions", "-D", "KELVIN_TEST=1", "-o", "out/erc-${KELVIN_TEST}.json"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "drill"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-o", "drill/"]),
            ("inch-keep-report", &["--excellon-units", "in", "--excellon-zeros-format", "keep", "--excellon-separate-th", "--generate-report", "-o", "drill/"]),
            ("missing-input", &["-o", "drill/"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "pos"],
        source: Source::Pcb,
        sets: &[("default", &[]), ("csv-front-inch", &["--format", "csv", "--side", "front", "--units", "in", "--smd-only"]), ("missing-input", &[])],
    },
    JobSpec { words: &["pcb", "export", "ipcd356"], source: Source::Pcb, sets: &[("default", &[]), ("output", &["-o", "net/test.d356"]), ("missing-input", &[])] },
    JobSpec {
        words: &["pcb", "export", "stats"],
        source: Source::Pcb,
        sets: &[("default", &[]), ("json-inch", &["--format", "json", "--units", "in", "--subtract-holes-from-board"]), ("missing-input", &[])],
    },
    JobSpec {
        words: &["pcb", "export", "gencad"],
        source: Source::Pcb,
        sets: &[("default", &[]), ("options", &["-f", "--unique-pins", "--unique-footprints", "--store-origin-coord", "-o", "cad/test.cad"]), ("missing-input", &[])],
    },
    JobSpec { words: &["sch", "export", "netlist"], source: Source::Sch, sets: &[("default", &[]), ("xml", &["--format", "kicadxml", "-o", "net/test.xml"]), ("spice", &["--format", "spice"]), ("missing-input", &[])] },
    JobSpec {
        words: &["sch", "export", "bom"],
        source: Source::Sch,
        sets: &[
            ("default", &[]),
            ("preset-tsv", &["--preset", "Grouped By Value", "--format-preset", "TSV", "-o", "bom/test.tsv"]),
            (
                "custom",
                &[
                    "--fields",
                    "Reference,Value,Footprint,${QUANTITY},${DNP}",
                    "--group-by",
                    "Value,Footprint",
                    "--sort-field",
                    "Value",
                    "--filter",
                    "r*",
                    "--exclude-dnp",
                    "--ref-range-delimiter",
                    "-",
                    "-o",
                    "bom/custom.csv",
                ],
            ),
            ("variant", &["--variant", "Variant2", "-o", "bom/variant.csv"]),
            ("variants-two", &["--variant", "Variant 1", "--variant", "Variant2", "-o", "bom/${VARIANT}.csv"]),
            ("variants-no-placeholder", &["--variant", "Variant 1", "--variant", "Variant2"]),
            ("bad-preset", &["--preset", "nothing-like-it"]),
            ("missing-input", &[]),
        ],
    },
    JobSpec { words: &["sch", "export", "python-bom"], source: Source::Sch, sets: &[("default", &[]), ("output", &["-o", "bom/test.xml"]), ("missing-input", &[])] },
    JobSpec { words: &["sch", "export", "svg"], source: Source::Sch, sets: &[("default", &["-o", "svg/"]), ("bw-no-sheet", &["-b", "-e", "-o", "svg/", "--pages", "1"]), ("missing-input", &["-o", "svg/"])] },
    JobSpec { words: &["sch", "export", "ps"], source: Source::Sch, sets: &[("default", &["-o", "ps/"]), ("bw-no-sheet", &["-b", "-e", "-o", "ps/", "--pages", "1"]), ("missing-input", &["-o", "ps/"])] },
    JobSpec { words: &["sch", "export", "dxf"], source: Source::Sch, sets: &[("default", &["-o", "dxf/"]), ("bw-no-sheet", &["-b", "-e", "-o", "dxf/", "--pages", "1"]), ("missing-input", &["-o", "dxf/"])] },
    JobSpec { words: &["sch", "export", "pdf"], source: Source::Sch, sets: &[("default", &["-o", "out/test.pdf"]), ("bw-no-sheet", &["-b", "-e", "-o", "out/test.pdf", "--pages", "1"]), ("missing-input", &["-o", "out/test.pdf"])] },
    JobSpec {
        words: &["pcb", "export", "gerbers"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-o", "gerbers/"]),
            ("no-x2-common", &["--no-x2", "--no-netlist", "--no-protel-ext", "-l", "F.Cu,B.Cu,F.SilkS", "--cl", "Edge.Cuts", "-o", "gerbers/"]),
            ("missing-input", &["-o", "gerbers/"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "svg"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-l", "F.Cu,Edge.Cuts", "-o", "svg/test.svg"]),
            ("multi-bw-no-sheet", &["--mode-multi", "-b", "--exclude-drawing-sheet", "-l", "F.Cu,B.Cu,F.SilkS", "-o", "svg/"]),
            ("missing-input", &["-l", "F.Cu", "-o", "svg/test.svg"]),
        ],
    },
    JobSpec {
        words: &["pcb", "render"],
        source: Source::Pcb,
        sets: &[
            ("default", &["--width", "400", "--height", "300", "-o", "out/render.png"]),
            ("missing-input", &["--width", "400", "--height", "300", "-o", "out/render.png"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "pdf"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-l", "F.Cu,Edge.Cuts", "-o", "out/test.pdf"]),
            ("separate", &["--mode-separate", "-l", "F.Cu,B.Cu", "-o", "pdf/"]),
            ("missing-input", &["-l", "F.Cu", "-o", "out/test.pdf"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "dxf"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-l", "F.Cu,Edge.Cuts", "-o", "dxf/test.dxf"]),
            ("multi-mm", &["--mode-multi", "--ou", "mm", "-l", "F.Cu,B.Cu", "-o", "dxf/"]),
            ("contours", &["--use-contours", "-l", "F.Cu,Edge.Cuts", "-o", "dxf/test.dxf"]),
            ("missing-input", &["-l", "F.Cu", "-o", "dxf/test.dxf"]),
        ],
    },
    JobSpec {
        words: &["pcb", "export", "ps"],
        source: Source::Pcb,
        sets: &[
            ("default", &["-l", "F.Cu,Edge.Cuts", "-o", "ps/test.ps"]),
            ("multi", &["--mode-multi", "-l", "F.Cu,B.Cu", "-o", "ps/"]),
            ("missing-input", &["-l", "F.Cu", "-o", "ps/test.ps"]),
        ],
    },
];

const PCB_PROJECTS: [&str; 10] =
    ["microwave", "ecc83", "sonde xilinx", "interf_u", "pic_programmer", "complex_hierarchy", "stickhub", "multichannel", "kit-dev-coldfire-xilinx_5213", "openair-max"];
const SCH_PROJECTS: [&str; 10] = [
    "ecc83",
    "sonde xilinx",
    "interf_u",
    "pic_programmer",
    "complex_hierarchy",
    "stickhub",
    "multichannel",
    "kit-dev-coldfire-xilinx_5213",
    "openair-max",
    "royalblue54L_feather",
];

fn project_inputs(source: Source, filter: Option<&str>) -> Vec<Input> {
    let demos = kicad_ref().join("demos");
    let extension = if source == Source::Pcb { "kicad_pcb" } else { "kicad_sch" };
    let names: &[&str] = if source == Source::Pcb { &PCB_PROJECTS } else { &SCH_PROJECTS };
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/cli-jobs");
    let mut fixture_names: Vec<String> = fs::read_dir(&fixtures).map(|entries| entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect()).unwrap_or_default();
    fixture_names.sort();
    let mut directories: Vec<(String, PathBuf)> = names.iter().map(|name| (name.to_string(), demos.join(name))).collect();
    directories.extend(fixture_names.into_iter().map(|name| (name.clone(), fixtures.join(name))));
    if source == Source::Sch {
        directories.push(("variants".to_string(), demos.join("../qa/data/cli/variants")));
    }
    let mut inputs = Vec::new();
    for (name, directory) in directories {
        let mut files: Vec<String> = fs::read_dir(&directory)
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .filter(|file| file.ends_with(&format!(".{extension}")))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        let project = fs::read_dir(&directory)
            .map(|entries| entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).filter(|f| f.ends_with(".kicad_pro")).min())
            .ok()
            .flatten();
        let stem = project.as_deref().map(|p| p.trim_end_matches(".kicad_pro").to_string());
        let file = stem.map(|stem| format!("{stem}.{extension}")).filter(|file| files.contains(file)).or_else(|| files.first().cloned());
        let Some(file) = file else { continue };
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        inputs.push(Input { name: name.replace(' ', "_"), source_directory: directory, file });
    }
    inputs
}

fn library_inputs(source: Source, filter: Option<&str>) -> Vec<Input> {
    let share = crate::kicad_cli::install().join("share/kicad");
    let (directory, suffix) = if source == Source::FpLibrary { ("footprints", ".pretty") } else { ("symbols", ".kicad_sym") };
    let mut entries: Vec<(u64, String)> = fs::read_dir(share.join(directory))
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(suffix))
                .map(|entry| {
                    let size = if source == Source::FpLibrary { fs::read_dir(entry.path()).map_or(0, |files| files.count() as u64) } else { entry.metadata().map_or(0, |m| m.len()) };
                    (size, entry.file_name().to_string_lossy().into_owned())
                })
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries
        .into_iter()
        .filter(|(size, _)| *size > 0)
        .filter(|(_, name)| filter.is_none_or(|f| name.contains(f)))
        .take(10)
        .map(|(_, name)| Input { name: name.replace(['.', ' '], "_"), source_directory: share.join(directory), file: name })
        .collect()
}

pub(super) fn cases(job_filter: Option<&str>, project_filter: Option<&str>) -> Vec<Case> {
    let mut cases = Vec::new();
    for spec in JOBS {
        let job = spec.words.join(" ");
        if job_filter.is_some_and(|f| !job.contains(f)) {
            continue;
        }
        let inputs = match spec.source {
            Source::Pcb | Source::Sch => project_inputs(spec.source, project_filter),
            _ => library_inputs(spec.source, project_filter),
        };
        for (position, input) in inputs.into_iter().enumerate() {
            for (label, set) in spec.sets {
                let missing = label.starts_with("missing");
                if missing && spec.source == Source::Pcb && position >= FAILING_SET_BOARDS {
                    continue;
                }
                let mut arguments: Vec<String> = spec.words.iter().map(|word| word.to_string()).collect();
                let input_name = if missing { format!("missing-{}", input.file) } else { input.file.clone() };
                arguments.extend(set.iter().map(|argument| argument.replace("{input}", &input_name)));
                arguments.push(input_name);
                let id = format!("{}__{}__{}", spec.words.join("-"), input.name, label);
                if KICAD_NONDETERMINISTIC.contains(&id.as_str()) {
                    continue;
                }
                cases.push(Case {
                    id,
                    job: job.clone(),
                    arguments,
                    input: Input { name: input.name.clone(), source_directory: input.source_directory.clone(), file: input.file.clone() },
                    jobset: None,
                });
            }
        }
    }
    if job_filter.is_none_or(|f| "jobset run".contains(f) || f.contains("jobset")) {
        cases.extend(jobset_cases(project_filter));
    }
    cases
}

const JOBSET_ID_STATS: &str = "11111111-1111-4111-8111-111111111111";
const JOBSET_ID_DRILL: &str = "22222222-2222-4222-8222-222222222222";
const JOBSET_ID_POS: &str = "33333333-3333-4333-8333-333333333333";
const JOBSET_ID_BOM: &str = "44444444-4444-4444-8444-444444444444";
const JOBSET_ID_NETLIST: &str = "55555555-5555-4555-8555-555555555555";
const JOBSET_ID_ERC: &str = "66666666-6666-4666-8666-666666666666";
const JOBSET_ID_ECHO: &str = "77777777-7777-4777-8777-777777777777";
const JOBSET_ID_COPY: &str = "88888888-8888-4888-8888-888888888888";
const JOBSET_ID_FAIL: &str = "99999999-9999-4999-8999-999999999999";
const JOBSET_ID_FOLDER: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const JOBSET_ID_ARCHIVE: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
pub(super) const JOBSET_FILE: &str = "gate.kicad_jobset";

fn jobset_job(id: &str, kind: &str, description: &str, settings: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "id": id, "type": kind, "description": description, "settings": settings })
}

fn jobset_destination(id: &str, kind: &str, description: &str, only: &[&str], path: &str) -> serde_json::Value {
    let mut settings = serde_json::json!({ "output_path": path });
    if kind == "archive" {
        settings["format"] = "zip".into();
    }
    serde_json::json!({ "id": id, "type": kind, "description": description, "only": only, "settings": settings })
}

fn jobset_text(set: &str, has_schematic: bool) -> String {
    use serde_json::json;
    let mut jobs = vec![
        jobset_job(JOBSET_ID_ECHO, "special_execute", "", json!({ "command": "echo hello from the jobset", "ignore_exit_code": false, "record_output": true })),
        jobset_job(JOBSET_ID_STATS, "pcb_export_stats", "Board statistics", json!({ "output_filename": "stats/${PROJECTNAME}.rpt" })),
        jobset_job(JOBSET_ID_DRILL, "pcb_export_drill", "", json!({ "output_dir": "drill/" })),
        jobset_job(JOBSET_ID_POS, "pcb_export_pos", "Positions", json!({ "output_filename": "pos/positions.pos" })),
    ];
    if has_schematic {
        jobs.push(jobset_job(JOBSET_ID_BOM, "sch_export_bom", "", json!({ "output_filename": "bom.csv" })));
        jobs.push(jobset_job(JOBSET_ID_NETLIST, "sch_export_netlist", "Netlist", json!({ "format": "kicad", "output_filename": "net/${PROJECTNAME}.net" })));
        jobs.push(jobset_job(JOBSET_ID_ERC, "sch_erc", "", json!({ "output_filename": "erc.rpt" })));
    }
    jobs.push(jobset_job(JOBSET_ID_COPY, "special_copyfiles", "", json!({ "source": "${PROJECTNAME}.kicad_pro", "dest": "copied", "overwrite": true, "zero_copies_error": false })));
    if set == "every-job" {
        jobs = every_job(has_schematic);
    }
    if set == "export-3d" {
        jobs = export_3d_jobs();
    }
    if set.contains("fail") {
        jobs = vec![
            jobs.remove(0),
            jobset_job(JOBSET_ID_FAIL, "special_execute", "Failing command", json!({ "command": "exit 3", "ignore_exit_code": false, "record_output": false })),
            jobs.remove(0),
        ];
    }
    let destinations = vec![
        jobset_destination(JOBSET_ID_FOLDER, "folder", "Out folder", &[], "out/"),
        jobset_destination(JOBSET_ID_ARCHIVE, "archive", "", &[JOBSET_ID_ECHO, JOBSET_ID_STATS], "archive/${PROJECTNAME}"),
    ];
    let file = json!({ "jobs": jobs, "meta": { "version": 1 }, "outputs": destinations });
    serde_json::to_string_pretty(&file).expect("a jobset serialises")
}

fn every_job(has_schematic: bool) -> Vec<serde_json::Value> {
    use serde_json::json;
    let layers = json!(["F.Cu", "B.Cu", "Edge.Cuts"]);
    let mut settings = vec![
        ("pcb_drc", json!({ "output_filename": "drc/${PROJECTNAME}.rpt" })),
        ("pcb_export_gerbers", json!({ "output_filename": "gerbers/", "layers": layers })),
        ("pcb_export_svg", json!({ "output_filename": "svg/", "layers": layers, "gen_mode": "multi" })),
        ("pcb_export_pdf", json!({ "output_filename": "pdf/${PROJECTNAME}.pdf", "layers": layers })),
        ("pcb_export_dxf", json!({ "output_filename": "dxf/", "layers": layers })),
        ("pcb_export_ps", json!({ "output_filename": "ps/", "layers": layers })),
        ("pcb_export_gencad", json!({ "output_filename": "cad/${PROJECTNAME}.cad" })),
        ("pcb_export_ipcd356", json!({ "output_filename": "net/${PROJECTNAME}.d356" })),
        ("pcb_export_ipc2581", json!({ "output_filename": "ipc/${PROJECTNAME}.xml" })),
        ("pcb_export_odb", json!({ "output_filename": "odb/${PROJECTNAME}-odb.zip" })),
        ("pcb_render", json!({ "output_filename": "render/${PROJECTNAME}.png", "width": 400, "height": 300 })),
    ];
    if has_schematic {
        settings.extend([
            ("sch_export_plot_svg", json!({ "output_dir": "sch-svg/", "format": "svg" })),
            ("sch_export_plot_pdf", json!({ "output_filename": "sch-pdf/${PROJECTNAME}.pdf", "format": "pdf" })),
            ("sch_export_plot_ps", json!({ "output_dir": "sch-ps/", "format": "post" })),
            ("sch_export_plot_dxf", json!({ "output_dir": "sch-dxf/", "format": "dxf" })),
        ]);
    }
    settings.into_iter().enumerate().map(|(index, (kind, value))| jobset_job(&format!("c0000000-0000-4000-8000-{index:012}"), kind, "", value)).collect()
}

fn export_3d_jobs() -> Vec<serde_json::Value> {
    use serde_json::json;
    let formats = [
        ("step", "step", json!({})),
        ("stpz", "stpz", json!({})),
        ("brep", "brep", json!({})),
        ("xao", "xao", json!({ "export_pads": true })),
        ("glb", "glb", json!({ "export_tracks": true, "export_zones": true })),
        ("ply", "ply", json!({ "export_silkscreen": true })),
        ("stl", "stl", json!({ "export_soldermask": true })),
        ("u3d", "u3d", json!({ "export_pads": true })),
        ("pdf", "pdf", json!({})),
    ];
    formats
        .into_iter()
        .enumerate()
        .map(|(index, (format, extension, extra))| {
            let mut settings = json!({ "output_filename": format!("3d/${{PROJECTNAME}}.{extension}"), "format": format, "board_only": true, "overwrite": true });
            for (key, value) in extra.as_object().expect("the extra settings are an object") {
                settings[key] = value.clone();
            }
            jobset_job(&format!("d0000000-0000-4000-8000-{index:012}"), "pcb_export_3d", "", settings)
        })
        .collect()
}

const JOBSET_SETS: &[(&str, &[&str])] = &[
    ("all-destinations", &[]),
    ("every-job", &[]),
    ("export-3d", &[]),
    ("archive-by-id", &["--output", JOBSET_ID_ARCHIVE]),
    ("fail-keeps-going", &[]),
    ("fail-stops", &["--stop-on-error"]),
    ("unknown-output", &["--output", "nothing like it"]),
    ("missing-input", &[]),
];

fn jobset_cases(project_filter: Option<&str>) -> Vec<Case> {
    let mut cases = Vec::new();
    for input in project_inputs(Source::Pcb, project_filter) {
        let stem = input.file.trim_end_matches(".kicad_pcb").to_string();
        let has_schematic = input.source_directory.join(format!("{stem}.kicad_sch")).exists();
        for (label, set) in JOBSET_SETS {
            let mut arguments: Vec<String> = vec!["jobset".into(), "run".into()];
            arguments.extend(set.iter().map(|argument| argument.to_string()));
            arguments.extend(["-f".to_string(), JOBSET_FILE.to_string()]);
            arguments.push(if label.starts_with("missing") { format!("missing-{stem}.kicad_pro") } else { format!("{stem}.kicad_pro") });
            cases.push(Case {
                id: format!("jobset-run__{}__{label}", input.name),
                job: "jobset run".to_string(),
                arguments,
                input: Input { name: input.name.clone(), source_directory: input.source_directory.clone(), file: input.file.clone() },
                jobset: Some(jobset_text(label, has_schematic)),
            });
        }
    }
    cases
}
