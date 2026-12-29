use std::path::PathBuf;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_render::model3d::fit;

fn name(file: &PathBuf) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn check_models(board: &Board, cache: &mut ModelCache, models: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    for (index, file) in models.iter().enumerate() {
        let name = name(file);
        let model = fit::load_case(file).map_err(|_| format!("Could not read a solid from {name}. Choose a STEP file with faces."))?;
        let report = fit::check(board, cache, Some(&model), &[]);
        if report.invalid_case { findings.push(format!("The geometry in {name} could not be checked.")); }
        for part in report.case_hits { findings.push(format!("{part} intersects {name}.")); }
        if index == 0 {
            if !report.missing_models.is_empty() { findings.push(format!("Missing models for {}.", report.missing_models.join(", "))); }
            for (a, b) in report.collisions { findings.push(format!("{a} and {b} overlap.")); }
        }
    }
    Ok(findings)
}

pub struct Fit {
    pub file: String,
    pub hits: Vec<String>,
    pub bounds: [[f64; 3]; 2],
}

pub fn case_hits(board: &Board, cache: &mut ModelCache, files: &[PathBuf], shift: [f64; 3], turn: f64, boxes: &[(String, [[f64; 3]; 2])]) -> Result<Vec<Fit>, String> {
    let mut models = Vec::new();
    for file in files {
        let mut model = fit::load_case(file).map_err(|_| format!("{} holds no solid that can be read; use a STEP file with faces", name(file)))?;
        fit::place(&mut model, shift, turn);
        models.push(model);
    }
    let cases: Vec<_> = models.iter().collect();
    let found = fit::case_hits(board, cache, &cases, boxes).ok_or("the geometry of the case cannot be checked")?;
    Ok(files.iter().zip(found).zip(&models).map(|((file, hits), model)| Fit { file: name(file), hits, bounds: fit::bounds(model) }).collect())
}
