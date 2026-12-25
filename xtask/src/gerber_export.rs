use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use kelvin_engine::gerber::{self, Bounds, ExportLayer, FileKind, UNDEFINED_LAYER, UNSELECTED_LAYER, Viewport};
use kelvin_engine::pcb::layer::PcbLayerId;

use crate::fab_export::{Board, private_copy};
use crate::fs_util::oracle_root;

const BOARDS: [&str; 4] = ["pic_programmer", "interf_u", "ecc83-pp", "video"];
const LAYERS: &str = "F.Cu,B.Cu,F.Paste,B.Paste,F.SilkS,B.SilkS,F.Mask,B.Mask,Edge.Cuts";
const LONG_SIDE: f64 = 3000.0;
const TIMEOUT: Duration = Duration::from_secs(600);

fn kicad_oracle(what: &str, command: &mut Command, limit: Duration, out: &Path) -> Result<(), String> {
    let (stdout_path, stderr_path) = (out.with_extension("oracle-stdout"), out.with_extension("oracle-stderr"));
    let capture = |path: &Path| fs::File::create(path).map_err(|error| format!("cannot create {}: {error}", path.display()));
    command.stdin(std::process::Stdio::null()).stdout(capture(&stdout_path)?).stderr(capture(&stderr_path)?);
    let result = crate::oracle_run::run_oracle(command, limit, &[0]);
    let stdout = fs::read_to_string(&stdout_path).unwrap_or_default();
    let stderr = fs::read_to_string(&stderr_path).unwrap_or_default();
    let _ = fs::remove_file(&stdout_path);
    let _ = fs::remove_file(&stderr_path);
    let tail: Vec<&str> = stdout.lines().chain(stderr.lines()).filter(|line| !line.trim().is_empty()).collect();
    let tail = tail[tail.len().saturating_sub(3)..].join("\n");
    if let Err(reason) = result {
        return Err(if tail.is_empty() { format!("kicad-cli {reason} while it wrote {what}") } else { format!("kicad-cli {reason} while it wrote {what}: {tail}") });
    }
    if fs::read_dir(out).is_ok_and(|mut entries| entries.next().is_some()) { Ok(()) } else { Err(format!("kicad-cli ended with exit code 0 and wrote no file of {what}")) }
}

fn plot(board: &Path, layers: &str, out: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(out);
    fs::create_dir_all(out).expect("create the plot directory");
    kicad_oracle("the plot", crate::kicad_cli::command().args(["pcb", "export", "gerbers", "--no-x2", "--no-netlist", "--no-protel-ext", "--layers", layers, "--output"]).arg(out).arg(board), TIMEOUT, out)
}

fn drill(board: &Path, out: &Path) -> Result<PathBuf, String> {
    let _ = fs::remove_dir_all(out);
    fs::create_dir_all(out).expect("create the drill directory");
    kicad_oracle("the drill file", crate::kicad_cli::command().args(["pcb", "export", "drill", "--output"]).arg(out).arg(board), TIMEOUT, out)?;
    let mut files: Vec<PathBuf> = fs::read_dir(out).map_err(|e| e.to_string())?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "drl")).collect();
    match files.len() {
        1 => Ok(files.remove(0)),
        count => Err(format!("kicad-cli wrote {count} drill files, one is expected")),
    }
}

fn far_pixels(source: &Path, plotted: &Path) -> (u64, u64) {
    let [a, b] = [source, plotted].map(|path| gerber::read_file(path).expect("a plotted file reads").1.scene());
    let (ba, bb) = (a.bounds(), b.bounds());
    let bounds = Bounds { min_x: ba.min_x.min(bb.min_x), min_y: ba.min_y.min(bb.min_y), max_x: ba.max_x.max(bb.max_x), max_y: ba.max_y.max(bb.max_y) };
    let pitch = ((bounds.max_x - bounds.min_x).max(bounds.max_y - bounds.min_y) / LONG_SIDE).max(1.0);
    let view = Viewport::covering(&bounds, pitch);
    let (ra, rb) = (a.render(&view), b.render(&view));
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && x < i64::from(view.width) && y < i64::from(view.height) && ra.get(x as u32, y as u32);
    let (mut differ, mut far) = (0u64, 0u64);
    for y in 0..view.height {
        for x in 0..view.width {
            let want = ra.get(x, y);
            if rb.get(x, y) == want {
                continue;
            }
            differ += 1;
            let near_edge = (-1..=1).any(|dy| (-1..=1).any(|dx| at(i64::from(x) + dx, i64::from(y) + dy) != want));
            far += u64::from(!near_edge);
        }
    }
    (differ, far)
}

struct Outcome {
    compared: usize,
    failed: Vec<String>,
}

fn round_trip(board: &Board) -> Result<Outcome, String> {
    let work = oracle_root().join("gerbview-ui/export-gate").join(&board.key);
    let source = private_copy(board);
    let (first, second) = (work.join("source-plot"), work.join("exported-plot"));
    plot(&source, LAYERS, &first)?;
    let mut files: Vec<PathBuf> = fs::read_dir(&first).map_err(|e| e.to_string())?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "gbr")).collect();
    files.sort();
    let source_drill = drill(&source, &work.join("source-drill"))?;
    let images: Vec<(String, FileKind, gerber::GerberImage)> = files.iter().map(|path| gerber::read_file(path).map(|(kind, image)| (path.display().to_string(), kind, image)).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    let named: Vec<(&str, &gerber::GerberImage)> = images.iter().map(|(name, _, image)| (name.as_str(), image)).collect();
    let (mapping, known) = gerber::find_known_gerbers_loaded(&named);
    if known != images.len() {
        return Err(format!("the layer map knows {known} of {} plotted files", images.len()));
    }
    let copper = gerber::export_copper_layer_count(&mapping);
    let holes = gerber::read_file(&source_drill).map_err(|e| e.to_string())?.1;
    let layers: Vec<ExportLayer> = images.iter().zip(&mapping).map(|((_, kind, image), &pcb_layer)| ExportLayer { image, excellon: *kind == FileKind::Excellon, pcb_layer }).collect();
    let exported = work.join(format!("{}.kicad_pcb", board.key));
    fs::write(&exported, gerber::export_pcb(&layers, copper)).map_err(|e| e.to_string())?;
    let wanted: Vec<String> = mapping.iter().filter(|&&layer| layer != UNSELECTED_LAYER && layer != UNDEFINED_LAYER).map(|&layer| PcbLayerId(layer).name()).collect();
    plot(&exported, &wanted.join(","), &second).map_err(|error| format!("the exported board: {error}"))?;
    let (mut compared, mut failed) = (0, Vec::new());
    let holes_only = work.join(format!("{}-holes.kicad_pcb", board.key));
    fs::write(&holes_only, gerber::export_pcb(&[ExportLayer { image: &holes, excellon: true, pcb_layer: UNDEFINED_LAYER }], copper)).map_err(|e| e.to_string())?;
    let exported_drill = drill(&holes_only, &work.join("exported-drill"))?;
    let (differ, far) = far_pixels(&source_drill, &exported_drill);
    println!("  drill: {differ} pixels differ at edges, {far} differ more than 1 px from an edge");
    compared += 1;
    if far > 0 {
        failed.push(format!("drill: {far} pixels"));
    }
    for ((path, _, _), &layer) in images.iter().zip(&mapping) {
        if layer == UNSELECTED_LAYER || layer == UNDEFINED_LAYER {
            continue;
        }
        let name = PcbLayerId(layer).name();
        let by_name = second.join(Path::new(path).file_name().expect("a plotted file has a name"));
        let by_layer = second.join(format!("{}-{}.gbr", board.key, name.replace('.', "_")));
        let plotted = if by_name.is_file() { by_name } else { by_layer };
        compared += 1;
        if !plotted.is_file() {
            failed.push(format!("{name}: no plot"));
            continue;
        }
        let (differ, far) = far_pixels(Path::new(path), &plotted);
        println!("  {name}: {differ} pixels differ at edges, {far} differ more than 1 px from an edge");
        if far > 0 {
            failed.push(format!("{name}: {far} pixels"));
        }
    }
    Ok(Outcome { compared, failed })
}

pub fn run_gate(filter: Option<&str>) -> ExitCode {
    let boards: Vec<Board> = crate::corpus(&["kicad_pcb"])
        .into_iter()
        .filter(|path| path.to_string_lossy().replace('\\', "/").contains("/demos/"))
        .filter_map(|source| {
            let key = source.file_stem()?.to_string_lossy().into_owned();
            (BOARDS.contains(&key.as_str()) && filter.is_none_or(|f| key.contains(f))).then_some(Board { key, source })
        })
        .collect();
    if boards.is_empty() {
        eprintln!("gerber-export-roundtrip: no board of the list matches");
        return ExitCode::FAILURE;
    }
    let (mut layers, mut bad) = (0, 0);
    for board in &boards {
        println!("{}", board.key);
        match round_trip(board) {
            Ok(outcome) => {
                layers += outcome.compared;
                bad += outcome.failed.len();
                for failure in outcome.failed {
                    println!("  FAIL {failure}");
                }
            }
            Err(error) => {
                bad += 1;
                println!("  FAIL {error}");
            }
        }
    }
    println!("gerber-export-roundtrip: {} boards, {layers} layers compared, {bad} failed", boards.len());
    if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::kicad_oracle;
    use crate::oracle_run::fakes;

    #[test]
    fn a_gerber_oracle_run_that_ends_early_names_the_last_lines_it_printed() {
        let work = fakes::scratch("gerber-export");
        #[cfg(windows)]
        let mut noisy = {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new("cmd");
            command.raw_arg(format!("/C echo cut>{} & echo oracle-text>&2 & exit 3", work.join("noisy.gbr").display()));
            command
        };
        #[cfg(not(windows))]
        let mut noisy = {
            let mut command = Command::new("sh");
            command.arg("-c").arg(format!("echo cut > '{}'; echo oracle-text >&2; exit 3", work.join("noisy.gbr").display()));
            command
        };
        let error = kicad_oracle("the plot", &mut noisy, Duration::from_secs(20), &work).expect_err("a noisy run that ends early fails with its output");
        assert!(error.contains("ended with exit code 3") && error.contains("oracle-text"), "{error}");
    }
}
