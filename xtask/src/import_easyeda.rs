use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const CORPUS_DIRS: &[&str] = &["kicad/qa/data/pcbnew/plugins/easyeda", "kicad/qa/data/pcbnew/plugins/easyedapro"];

fn corpus() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in CORPUS_DIRS {
        let Ok(entries) = fs::read_dir(crate::fs_util::ref_dir().join(dir)) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            if path.is_file() && matches!(ext.as_str(), "json" | "zip" | "epro" | "efoo") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn key(path: &Path) -> String {
    let parent = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
    let stem = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    format!("{parent}/{stem}")
}

fn safe_name(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

pub fn run(args: &[&str]) -> ExitCode {
    match args {
        ["sch", rest @ ..] => sch_compare(rest.first().copied()),
        _ => {
            eprintln!("usage: cargo xtask import-easyeda sch [filter]");
            ExitCode::FAILURE
        }
    }
}

type ItemCounts = [usize; 7];

fn source_counts(file: &Path) -> Result<ItemCounts, String> {
    use kelvin_engine::import::easyeda::{sch, structs};
    let bytes = fs::read(file).map_err(|error| error.to_string())?;
    let found = sch::find_sch_file_in_stream(&file.to_string_lossy(), &bytes).map_err(|error| error.0)?;
    let found = found.ok_or("no schematic")?;
    let mut counts = [0; 7];
    for sub in structs::document_schematics(&found.json).map_err(|error| error.0)?.unwrap_or_default() {
        let data = structs::Document::from_json(sub.data_str.as_ref().unwrap_or(&serde_json::Value::Null)).map_err(|error| error.0)?;
        for shape in &data.shape {
            let first = shape.split("#@$").next().unwrap_or("");
            let fields: Vec<&str> = first.split('~').collect();
            match fields[0] {
                "LIB" => counts[0] += 1,
                "F" if fields.get(1) == Some(&"part_netLabel_netPort") => counts[1] += 1,
                "F" => counts[0] += 1,
                "N" => counts[1] += 1,
                "W" => {
                    let numbers: Vec<&str> = fields.get(1).map_or(Vec::new(), |points| points.split(' ').collect());
                    let mut points: Vec<(&str, &str)> = numbers.chunks_exact(2).map(|pair| (pair[0], pair[1])).collect();
                    points.dedup();
                    counts[2] += points.len().saturating_sub(1);
                }
                "J" => counts[3] += 1,
                "O" => counts[4] += 1,
                "T" => counts[5] += 1,
                "R" => counts[6] += 1,
                _ => {}
            }
        }
    }
    Ok(counts)
}

fn screen_counts(screen: &kelvin_engine::sch::Screen) -> ItemCounts {
    use kelvin_engine::sch::screen::SchItem;
    let mut counts = [0; 7];
    for item in &screen.items {
        let slot = match item {
            SchItem::Symbol(_) => 0,
            SchItem::Label(_) => 1,
            SchItem::Line(_) => 2,
            SchItem::Junction(_) => 3,
            SchItem::NoConnect(_) => 4,
            SchItem::Text(_) => 5,
            SchItem::Shape(_) => 6,
            _ => continue,
        };
        counts[slot] += 1;
    }
    counts
}

pub(crate) fn first_line_difference(ours: &str, theirs: &str) -> Option<(usize, String, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (ours.lines().collect(), theirs.lines().collect());
    (0..a.len().max(b.len()))
        .find(|&i| a.get(i) != b.get(i))
        .map(|i| (i + 1, a.get(i).unwrap_or(&"<end>").to_string(), b.get(i).unwrap_or(&"<end>").to_string()))
}

fn sch_compare(filter: Option<&str>) -> ExitCode {
    use kelvin_engine::import::easyeda::sch;
    use kelvin_engine::sch::{SymbolLib, GENERATOR_VERSION, SEXPR_SYMBOL_LIB_FILE_VERSION};
    let out_dir = crate::fs_util::oracle_dir("import-easyeda").join("sch");
    let (mut passed, mut refused, mut failed) = (0, 0, 0);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/easyeda");
    let mut files = corpus();
    files.extend(fs::read_dir(fixtures).into_iter().flatten().flatten().map(|entry| entry.path()));
    for file in files {
        let key = key(&file);
        if filter.is_some_and(|f| !key.contains(f)) {
            continue;
        }
        if !sch::can_read_schematic_file(&file) {
            refused += 1;
            println!("{key}: not a schematic");
            continue;
        }
        let private = out_dir.join(safe_name(&key));
        let _ = fs::remove_dir_all(&private);
        let imported = match sch::load_schematic_file(&file, &private, "import") {
            Ok(imported) => imported,
            Err(error) => {
                failed += 1;
                println!("{key}: FAIL: the import fails: {}", error.0);
                continue;
            }
        };
        let library = SymbolLib { version: SEXPR_SYMBOL_LIB_FILE_VERSION, generator_version: GENERATOR_VERSION.to_string(), symbols: Vec::new(), kicad11: None };
        let mut problems = Vec::new();
        crate::import_eagle::check_import(&imported.schematic, "easyeda_import", &library, &private, &mut problems);
        let mut ours = [0; 7];
        for loaded in &imported.schematic.screens {
            for (slot, count) in screen_counts(&loaded.screen).iter().enumerate() {
                ours[slot] += count;
            }
        }
        match source_counts(&file) {
            Ok(source) if source == ours => {}
            Ok(source) => problems.push(format!("item counts {ours:?}, source {source:?}")),
            Err(error) => problems.push(format!("source counts: {error}")),
        }
        if problems.is_empty() {
            passed += 1;
            println!("{key}: pass; pages {}, items {ours:?}", imported.schematic.screens.len());
        } else {
            failed += 1;
            println!("{key}: FAIL");
            for problem in problems {
                println!("  {problem}");
            }
        }
    }
    println!("import-easyeda sch: {passed} pass, {refused} not a schematic, {failed} failed");
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
