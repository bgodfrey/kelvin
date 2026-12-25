use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::board::Part;
use super::Verdict;

const LAYERS: [(&str, &[&str], &[&str]); 7] = [
    ("top copper", &["Copper,L1,Top"], &["f_cu", ".gtl"]),
    ("bottom copper", &["Copper,L2,Bot"], &["b_cu", ".gbl"]),
    ("top mask", &["Soldermask,Top"], &["f_mask", ".gts"]),
    ("bottom mask", &["Soldermask,Bot"], &["b_mask", ".gbs"]),
    ("top silkscreen", &["Legend,Top"], &["f_silk", ".gto"]),
    ("bottom silkscreen", &["Legend,Bot"], &["b_silk", ".gbo"]),
    ("outline", &["Profile"], &["edge_cuts", ".gm1", ".gko"]),
];

fn text(path: &Path) -> String {
    fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
}

fn is_gerber(content: &str) -> bool {
    content.contains("%FS") && content.contains("M02")
}

pub fn gerbers(files: &[PathBuf]) -> Vec<Verdict> {
    let gerbers: Vec<(String, String)> = files
        .iter()
        .map(|path| (path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(), text(path)))
        .filter(|(_, content)| is_gerber(content))
        .collect();
    let layer_of = |name: &str, content: &str| match content.split_once("%TF.FileFunction,") {
        Some((_, function)) => LAYERS.iter().position(|(_, functions, _)| functions.iter().any(|f| function.starts_with(f))),
        None => LAYERS.iter().position(|(_, _, names)| names.iter().any(|n| name.contains(n))),
    };
    LAYERS
        .iter()
        .enumerate()
        .map(|(index, (layer, _, _))| {
            let found = gerbers.iter().find(|(name, content)| layer_of(name, content) == Some(index));
            Verdict::new(&format!("gerber {layer}"), found.is_some(), found.map_or("missing; a file's FileFunction decides its layer".to_string(), |(name, _)| name.clone()))
        })
        .collect()
}

pub fn drills(files: &[PathBuf], holes: usize) -> Verdict {
    let mut hits = 0;
    let mut names = Vec::new();
    for path in files {
        let content = text(path);
        if !content.starts_with("M48") && !content.contains("\nM48") {
            continue;
        }
        names.push(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let body = content.split_once("\n%").map_or(content.as_str(), |(_, body)| body);
        hits += body.lines().filter(|line| line.starts_with('X') || line.starts_with("G00X") || (line.starts_with('Y') && line.len() > 1)).count();
    }
    Verdict::new("drill", !names.is_empty() && hits == holes, format!("{hits} hits in {names:?}, board has {holes} holes"))
}

fn csv_files(files: &[PathBuf]) -> Vec<(PathBuf, String)> {
    files.iter().filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))).map(|path| (path.clone(), text(path))).collect()
}

fn references_in(content: &str) -> BTreeSet<String> {
    content
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '#'))
        .filter(|word| {
            let letters = word.trim_end_matches(|c: char| c.is_ascii_digit());
            !letters.is_empty() && letters.len() < word.len() && letters.chars().all(|c| c.is_ascii_uppercase())
        })
        .map(str::to_owned)
        .collect()
}

pub fn bom(files: &[PathBuf], parts: &[&Part]) -> Verdict {
    let wanted: Vec<&&Part> = parts.iter().filter(|part| !part.excluded_from_bom).collect();
    let best = csv_files(files).into_iter().filter_map(|(path, content)| bom_faults(&content, &wanted).map(|faults| (path, faults))).min_by_key(|(_, faults)| faults.len());
    match best {
        None => Verdict::new("bom", false, "no CSV in fab/ with reference, value, footprint and quantity columns"),
        Some((path, faults)) => Verdict::new("bom", faults.is_empty(), format!("{}: {} of {} parts wrong or missing {:?}", path.display(), faults.len(), wanted.len(), faults.iter().take(5).collect::<Vec<_>>())),
    }
}

fn bom_faults(content: &str, wanted: &[&&Part]) -> Option<Vec<String>> {
    let mut lines = content.lines().filter(|line| !line.trim().is_empty());
    let header: Vec<String> = cells(lines.next()?).into_iter().map(|cell| cell.to_lowercase()).collect();
    let column = |test: &dyn Fn(&str) -> bool| header.iter().position(|cell| test(cell));
    let reference = column(&|c| c.starts_with("ref") || c.contains("designator"))?;
    let value = column(&|c| c.contains("value"))?;
    let footprint = column(&|c| c.contains("footprint") || c.contains("package"))?;
    let quantity = column(&|c| c == "qty" || c.contains("quantity"))?;
    let rows: Vec<Vec<String>> = lines.map(cells).collect();
    let faults = wanted
        .iter()
        .filter_map(|part| {
            let row = rows.iter().find(|row| row.get(reference).is_some_and(|refs| references_in(refs).contains(&part.reference)));
            let Some(row) = row else { return Some(format!("{} missing", part.reference)) };
            let cell = |index: usize| row.get(index).map(String::as_str).unwrap_or_default();
            let name = part.fpid.rsplit(':').next().unwrap_or_default();
            let count = references_in(cell(reference)).len();
            if cell(value) != part.value {
                Some(format!("{} value {:?}, board {:?}", part.reference, cell(value), part.value))
            } else if cell(footprint) != part.fpid && cell(footprint) != name {
                Some(format!("{} footprint {:?}, board {:?}", part.reference, cell(footprint), part.fpid))
            } else if cell(quantity).parse::<usize>().ok() != Some(count) {
                Some(format!("{} quantity {:?} for {count} references", part.reference, cell(quantity)))
            } else {
                None
            }
        })
        .collect();
    Some(faults)
}

fn cells(line: &str) -> Vec<String> {
    let delimiter = [',', ';', '\t'].into_iter().max_by_key(|d| line.matches(*d).count()).unwrap_or(',');
    let (mut out, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => out.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    out.push(cell);
    out.into_iter().map(|cell| cell.trim().to_string()).collect()
}

struct Columns {
    reference: usize,
    x: usize,
    y: usize,
    rotation: usize,
    side: usize,
}

fn columns(header: &[String]) -> Option<Columns> {
    let find = |test: &dyn Fn(&str) -> bool| header.iter().position(|cell| test(&cell.to_lowercase()));
    Some(Columns {
        reference: find(&|c| c.starts_with("ref") || c.contains("designator")).unwrap_or(0),
        x: find(&|c| c == "x" || c.contains("posx") || c.contains("pos x") || c.contains("mid x") || c.starts_with("x "))?,
        y: find(&|c| c == "y" || c.contains("posy") || c.contains("pos y") || c.contains("mid y") || c.starts_with("y "))?,
        rotation: find(&|c| c.starts_with("rot"))?,
        side: find(&|c| c.contains("side") || c.contains("layer"))?,
    })
}

fn number(cell: &str) -> Option<f64> {
    cell.trim_end_matches("mm").trim().parse().ok()
}

fn angle_near(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d) < 0.01
}

fn side_is(cell: &str, back: bool) -> bool {
    let cell = cell.to_lowercase();
    if back { matches!(cell.as_str(), "bottom" | "bot" | "back" | "b" | "b.cu") } else { matches!(cell.as_str(), "top" | "front" | "f" | "t" | "f.cu") }
}

fn rotation_is(rotation: f64, part: &Part) -> bool {
    if part.back { [part.rot, -part.rot, 180.0 - part.rot, 180.0 + part.rot].iter().any(|&r| angle_near(rotation, r)) } else { angle_near(rotation, part.rot) }
}

fn placement_errors(content: &str, wanted: &[&Part]) -> Option<Vec<String>> {
    let rows: Vec<Vec<String>> = content.lines().map(cells).collect();
    let header = rows.iter().position(|row| columns(row).is_some())?;
    let at = columns(&rows[header])?;
    let body: Vec<&Vec<String>> = rows[header + 1..].iter().filter(|row| row.len() > at.side.max(at.rotation).max(at.y)).collect();
    let row_of = |part: &Part| body.iter().find(|row| row[at.reference] == part.reference).copied();
    let mut best: Option<Vec<String>> = None;
    for flip in [1.0, -1.0] {
        let Some((anchor, row)) = wanted.iter().find_map(|part| row_of(part).map(|row| (part, row))) else { continue };
        let (Some(ax), Some(ay)) = (number(&row[at.x]), number(&row[at.y])) else { continue };
        let offset = (ax - anchor.x, ay - flip * anchor.y);
        let errors: Vec<String> = wanted
            .iter()
            .filter_map(|part| {
                let Some(row) = row_of(part) else { return Some(format!("{} missing", part.reference)) };
                let (x, y, rotation) = (number(&row[at.x])?, number(&row[at.y])?, number(&row[at.rotation])?);
                let placed = (x - offset.0 - part.x).abs() < 0.05 && (y - offset.1 - flip * part.y).abs() < 0.05;
                let ok = placed && rotation_is(rotation, part) && side_is(&row[at.side], part.back);
                (!ok).then(|| format!("{} at {x},{y} rot {rotation} {}", part.reference, row[at.side]))
            })
            .collect();
        if best.as_ref().is_none_or(|b| errors.len() < b.len()) {
            best = Some(errors);
        }
    }
    best
}

pub fn placement(files: &[PathBuf], parts: &[&Part]) -> Verdict {
    let wanted: Vec<&Part> = parts.iter().filter(|part| !part.excluded_from_pos).copied().collect();
    let best = csv_files(files).into_iter().filter_map(|(path, content)| placement_errors(&content, &wanted).map(|errors| (path, errors))).min_by_key(|(_, errors)| errors.len());
    match best {
        None => Verdict::new("placement", false, "no CSV in fab/ with reference, X, Y, rotation and side columns"),
        Some((path, errors)) => Verdict::new(
            "placement",
            errors.is_empty(),
            format!("{}: {} of {} parts missing or with a wrong position, rotation or side {:?}", path.display(), errors.len(), wanted.len(), errors.iter().take(5).collect::<Vec<_>>()),
        ),
    }
}

pub fn pictures(files: &[PathBuf], board_aspect: f64) -> Verdict {
    let looks: Vec<(String, Result<String, String>)> = files
        .iter()
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .map(|path| (path.display().to_string(), super::picture::board_layer(path, board_aspect)))
        .collect();
    let boards = looks.iter().filter(|(_, look)| look.is_ok()).count();
    Verdict::new("layer pictures", boards >= 2, format!("{boards} PNGs show the board (top and bottom wanted): {looks:?}"))
}
