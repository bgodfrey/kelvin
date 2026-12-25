use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::fs;

use kelvin_engine::gerber;

use super::compare::raster_diff;

const SHIFT_MM: f64 = 0.010;

pub fn run(args: &[&str]) -> ExitCode {
    let [source, destination, kind @ ("pad" | "track" | "drill")] = args else {
        eprintln!("usage: cargo xtask fab-mutate <source-dir> <destination-dir> pad|track|drill");
        return ExitCode::FAILURE;
    };
    let (source, destination) = (Path::new(source), Path::new(destination));
    if let Err(error) = copy_files(source, destination) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let mut files: Vec<PathBuf> = fs::read_dir(destination).expect("destination was just written").flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();
    files.sort();
    for path in files {
        let name = path.file_name().expect("a file has a name").to_string_lossy().to_ascii_lowercase();
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let result = match *kind {
            "drill" if name.ends_with(".drl") => mutate_drill(&text),
            "pad" | "track" if (name.contains("_cu") && !name.contains("edge")) || name.ends_with(".gtl") || name.ends_with(".gbl") => visible_copper_mutation(&text, *kind == "pad"),
            _ => None,
        };
        if let Some((changed, note)) = result {
            fs::write(&path, changed).expect("write mutated file");
            println!("mutated {}: {note}", path.display());
            return ExitCode::SUCCESS;
        }
    }
    eprintln!("no file in {} can take a {kind} mutation", destination.display());
    ExitCode::FAILURE
}

fn copy_files(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| format!("{}: {error}", destination.display()))?;
    for entry in fs::read_dir(source).map_err(|error| format!("{}: {error}", source.display()))?.flatten() {
        if entry.path().is_file() {
            fs::copy(entry.path(), destination.join(entry.file_name())).map_err(|error| format!("{}: {error}", entry.path().display()))?;
        }
    }
    Ok(())
}

fn mutate_drill(text: &str) -> Option<(String, String)> {
    let inch = text.contains("INCH");
    let delta = if inch { 0.002 } else { 0.05 };
    let unit = if inch { "in" } else { "mm" };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let (index, tool, old, decimals) = lines.iter().enumerate().find_map(|(index, line)| {
        let rest = line.strip_prefix('T')?;
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let diameter = rest[digits..].strip_prefix('C')?;
        let decimals = diameter.split('.').nth(1).map_or(0, str::len);
        Some((index, rest[..digits].to_string(), diameter.parse::<f64>().ok()?, decimals))
    })?;
    lines[index] = format!("T{tool}C{:.*}", decimals, old + delta);
    let mut holes = 0;
    let mut selected = false;
    for line in &lines[index + 1..] {
        if let Some(number) = line.strip_prefix('T')
            && number.chars().all(|c| c.is_ascii_digit())
            && !number.is_empty()
        {
            selected = number == tool;
        } else if selected && (line.starts_with('X') || line.starts_with('Y')) {
            holes += 1;
        }
    }
    Some((lines.join("\n") + "\n", format!("tool T{tool} diameter {old} -> {:.*} {unit}; {holes} hole(s) use that tool", decimals, old + delta)))
}

struct Format {
    decimals: i32,
    inch: bool,
}

struct Aperture {
    shape: char,
    first: f64,
    second: f64,
}

fn parse_format(text: &str) -> Option<Format> {
    let line = text.lines().find(|line| line.starts_with("%FSLAX"))?;
    let decimals = line[6..].chars().nth(1)?.to_digit(10)? as i32;
    Some(Format { decimals, inch: text.contains("%MOIN*%") })
}

fn parse_aperture(line: &str) -> Option<(i32, Aperture)> {
    let rest = line.strip_prefix("%ADD")?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let number = rest[..digits].parse().ok()?;
    let body = rest[digits..].strip_suffix("*%")?;
    let (shape, values) = body.split_once(',')?;
    let shape = shape.chars().next().filter(|_| shape.len() == 1 && matches!(shape, "C" | "R" | "O"))?;
    let mut numbers = values.split('X').map(str::parse::<f64>);
    let first = numbers.next()?.ok()?;
    let second = numbers.next().and_then(Result::ok).unwrap_or(first);
    Some((number, Aperture { shape, first, second }))
}

fn coordinate(line: &str, letter: char) -> Option<i64> {
    let start = line.find(letter)? + 1;
    let length = line[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '-').count();
    line[start..start + length].parse().ok()
}

fn replace_coordinate(line: &str, letter: char, value: i64) -> String {
    let start = line.find(letter).expect("the coordinate exists") + 1;
    let length = line[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '-').count();
    format!("{}{}{}", &line[..start], value, &line[start + length..])
}

fn visible_copper_mutation(text: &str, pad: bool) -> Option<(String, String)> {
    let before = gerber::read_gerber(text.as_bytes()).ok()?;
    (0..500).find_map(|skip| {
        let (changed, note) = mutate_copper(text, pad, skip)?;
        (raster_diff(&before, &gerber::read_gerber(changed.as_bytes()).ok()?, 2.0).diff_pixels > 0).then_some((changed, note))
    })
}

fn mutate_copper(text: &str, pad: bool, skip: usize) -> Option<(String, String)> {
    let mut skipped = 0;
    let format = parse_format(text)?;
    let scale = 10f64.powi(format.decimals);
    let unit_mm = if format.inch { 25.4 } else { 1.0 };
    let shift_units = (SHIFT_MM / unit_mm * scale).round() as i64;
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut apertures = std::collections::BTreeMap::new();
    let (mut current, mut in_region, mut linear) = (None::<i32>, false, true);
    let (mut x, mut y, mut previous_was_move) = (0i64, 0i64, false);
    for index in 0..lines.len() {
        let line = &lines[index];
        if let Some((number, aperture)) = parse_aperture(&line) {
            apertures.insert(number, aperture);
            continue;
        }
        match line.as_str() {
            "G36*" => in_region = true,
            "G37*" => in_region = false,
            "G01*" => linear = true,
            "G02*" | "G03*" => linear = false,
            _ => {}
        }
        if let Some(number) = line.strip_prefix('D').and_then(|rest| rest.strip_suffix('*')).and_then(|digits| digits.parse::<i32>().ok()).filter(|number| *number >= 10) {
            current = Some(number);
            continue;
        }
        if !(line.starts_with('X') || line.starts_with('Y')) || !line.ends_with('*') {
            continue;
        }
        let (new_x, new_y) = (coordinate(&line, 'X').unwrap_or(x), coordinate(&line, 'Y').unwrap_or(y));
        let aperture = current.and_then(|number| apertures.get(&number));
        if pad && line.ends_with("D03*") && !in_region {
            if let Some(aperture) = aperture.filter(|_| {
                skipped += 1;
                skipped > skip
            }) {
                let along_x = coordinate(&line, 'X').is_some();
                lines[index] = if along_x { replace_coordinate(&line, 'X', new_x + shift_units) } else { replace_coordinate(&line, 'Y', new_y + shift_units) };
                let shift = SHIFT_MM;
                let across = if along_x { aperture.second } else { aperture.first } * unit_mm;
                let expected = match aperture.shape {
                    'C' => {
                        let radius = aperture.first * unit_mm / 2.0;
                        let lens = 2.0 * radius * radius * (shift / (2.0 * radius)).acos() - shift / 2.0 * (4.0 * radius * radius - shift * shift).sqrt();
                        2.0 * (std::f64::consts::PI * radius * radius - lens)
                    }
                    _ => 2.0 * shift * across,
                };
                return Some((lines.join("\n") + "\n", format!("flash at ({new_x},{new_y}) moved {} units ({SHIFT_MM} mm) along {}; expected symmetric difference {:.0} um2 (less where other copper covers it)", shift_units, if along_x { "x" } else { "y" }, expected * 1e6)));
            }
        } else if !pad && line.ends_with("D01*") && !in_region && linear && previous_was_move && !line.contains('I') && !line.contains('J') {
            if let Some(aperture) = aperture.filter(|aperture| {
                aperture.shape == 'C' && {
                    skipped += 1;
                    skipped > skip
                }
            }) {
                let length = (((new_x - x) as f64).hypot((new_y - y) as f64)) / scale * unit_mm;
                let width = aperture.first * unit_mm;
                let area = length * width + std::f64::consts::PI * width * width / 4.0;
                lines[index] = format!("{}D02*", line.trim_end_matches("D01*"));
                return Some((lines.join("\n") + "\n", format!("segment ({x},{y})-({new_x},{new_y}) turned into a move; length {length:.4} mm, width {width:.4} mm, expected up to {:.0} um2 (less where other copper covers it)", area * 1e6)));
            }
        }
        previous_was_move = line.ends_with("D02*");
        x = new_x;
        y = new_y;
    }
    None
}
