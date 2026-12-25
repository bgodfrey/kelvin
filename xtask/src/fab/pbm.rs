use std::fs;
use std::path::Path;
use std::process::ExitCode;

use kelvin_engine::gerber::{self, Viewport};

use super::compare::Regions;

const IU_PER_MM: f64 = 1e5;

struct Raster {
    width: u32,
    rows: Vec<Vec<u64>>,
}

fn read_pbm(path: &Path) -> Result<Raster, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let header_end = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n').nth(1).map(|(index, _)| index + 1).ok_or("PBM header is incomplete")?;
    let header = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
    let mut fields = header.split_whitespace();
    if fields.next() != Some("P4") {
        return Err("not a raw PBM".into());
    }
    let width: u32 = fields.next().and_then(|text| text.parse().ok()).ok_or("PBM width")?;
    let height: u32 = fields.next().and_then(|text| text.parse().ok()).ok_or("PBM height")?;
    let row_bytes = (width as usize).div_ceil(8);
    let words = (width as usize).div_ceil(64);
    let rows = (0..height as usize)
        .map(|row| {
            let mut out = vec![0u64; words];
            for x in 0..width as usize {
                if bytes[header_end + row * row_bytes + x / 8] >> (7 - x % 8) & 1 == 1 {
                    out[x / 64] |= 1 << (x % 64);
                }
            }
            out
        })
        .collect();
    Ok(Raster { width, rows })
}

fn dilate(raster: &Raster) -> Vec<Vec<u64>> {
    let horizontal: Vec<Vec<u64>> = raster
        .rows
        .iter()
        .map(|row| {
            (0..row.len())
                .map(|index| {
                    let carry_in = if index > 0 { row[index - 1] >> 63 } else { 0 };
                    let carry_out = if index + 1 < row.len() { row[index + 1] << 63 } else { 0 };
                    row[index] | (row[index] << 1 | carry_in) | (row[index] >> 1 | carry_out)
                })
                .collect()
        })
        .collect();
    (0..horizontal.len())
        .map(|y| {
            let mut out = horizontal[y].clone();
            for neighbour in [y.checked_sub(1), Some(y + 1)].into_iter().flatten().filter(|&n| n < horizontal.len()) {
                for (word, other) in out.iter_mut().zip(&horizontal[neighbour]) {
                    *word |= other;
                }
            }
            out
        })
        .collect()
}

pub fn run(args: &[&str]) -> ExitCode {
    let [gerber_path, pbm_path, x_mm, y_mm, width_mm] = args else {
        eprintln!("usage: cargo xtask fab-vs-pbm <gerber> <pbm> <window-x-mm> <window-y-mm> <window-width-mm>");
        return ExitCode::FAILURE;
    };
    let (Ok(x_mm), Ok(y_mm), Ok(width_mm)) = (x_mm.parse::<f64>(), y_mm.parse::<f64>(), width_mm.parse::<f64>()) else {
        eprintln!("window values must be numbers");
        return ExitCode::FAILURE;
    };
    let (image, reference) = match (gerber::read_file(Path::new(gerber_path)), read_pbm(Path::new(pbm_path))) {
        (Ok((_, image)), Ok(reference)) => (image, reference),
        (Err(error), _) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
        (_, Err(error)) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let pitch_um = width_mm * 1000.0 / f64::from(reference.width);
    let view = Viewport { origin_x: x_mm * IU_PER_MM, origin_y: y_mm * IU_PER_MM, pitch: pitch_um * 100.0, width: reference.width, height: reference.rows.len() as u32 };
    let bitmap = image.scene().render(&view);
    let mine = Raster { width: view.width, rows: (0..view.height).map(|row| bitmap.row_words(row).to_vec()).collect() };
    let (mine_dilated, reference_dilated) = (dilate(&mine), dilate(&reference));
    let (mut mine_ones, mut reference_ones, mut raw, mut intersection) = (0u64, 0u64, 0u64, 0u64);
    let mut hard = Regions::default();
    let mut hard_pixels = 0u64;
    for y in 0..mine.rows.len() {
        let hard_row: Vec<u64> = (0..mine.rows[y].len())
            .map(|index| {
                let (a, b) = (mine.rows[y][index], reference.rows[y][index]);
                mine_ones += u64::from(a.count_ones());
                reference_ones += u64::from(b.count_ones());
                raw += u64::from((a ^ b).count_ones());
                intersection += u64::from((a & b).count_ones());
                (a & !reference_dilated[y][index]) | (b & !mine_dilated[y][index])
            })
            .collect();
        hard_pixels += hard_row.iter().map(|word| u64::from(word.count_ones())).sum::<u64>();
        hard.add_row(&hard_row, view.width);
    }
    let union = mine_ones + reference_ones - intersection;
    let result = hard.finish(view.width, view.height);
    println!(
        "window {}x{} px at {pitch_um:.3} um/px: kelvin ink {mine_ones}, reference ink {reference_ones}, raw mismatch {raw} ({:.3} % of union), IoU {:.5}, mismatch beyond 1 px {hard_pixels} in {} regions, largest {:.1} um2",
        view.width,
        view.height,
        100.0 * raw as f64 / union.max(1) as f64,
        intersection as f64 / union.max(1) as f64,
        result.regions,
        result.largest_pixels as f64 * pitch_um * pitch_um
    );
    if hard_pixels == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
