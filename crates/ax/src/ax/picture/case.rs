use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use kelvin_engine::jobs::PcbRender;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::{BoardFile, Reporter};
use kelvin_engine::pcb::footprint::Model3d;
use kelvin_engine::project::Project;
use kelvin_render::export::{case_photos, CasePiece, CaseShot, Input};
use kelvin_render::model3d::encode_png;
use kelvin_render::model3d::pbr::Preset;

const SAMPLES: u32 = 24;
const SHOTS: [(f64, f64, bool); 3] = [(-58.0, 28.0, false), (-118.0, 208.0, false), (-58.0, 15.0, true)];

pub(super) fn with_case(path: &Path, models: Option<&Path>, board: &Board, portrait: bool, edge: u32) -> Result<(Vec<u8>, (u32, u32)), String> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let case = crate::enclosure::opened(folder).ok_or("This project has no case yet.")?;
    let opens = case.iter().any(|(_, lift)| *lift > 0.0);
    let gap = edge / 100;
    let small = if opens { ((edge - gap) / 2, edge * 2 / 5) } else { (edge, edge * 13 / 25) };
    let shots: Vec<CaseShot> = SHOTS[..if opens { 3 } else { 2 }].iter().enumerate().map(|(i, &(tilt, turn, open))| CaseShot {
        tilt_degrees: tilt as f32,
        turn_degrees: turn as f32 + if portrait { 90.0 } else { 0.0 },
        open,
        size: if i == 0 { (edge, edge * 3 / 5) } else { small },
    }).collect();
    let photos = catch_unwind(AssertUnwindSafe(|| photos(path, models, board, &case, &shots))).ok().flatten()
        .or_else(|| shots.iter().map(|shot| traced(path, models, board, &case, shot)).collect()).ok_or("Could not render the case.")?;
    let height = shots[0].size.1 + gap + small.1;
    let mut sheet = vec![u8::MAX; (edge * height * 4) as usize];
    for (i, (shot, photo)) in shots.iter().zip(&photos).enumerate() {
        let (left, top) = if i == 0 { (0, 0) } else { ((i as u32 - 1) * (small.0 + gap), shots[0].size.1 + gap) };
        for (row, line) in photo.chunks_exact(shot.size.0 as usize * 4).enumerate() {
            let start = ((top + row as u32) * edge + left) as usize * 4;
            sheet[start..start + line.len()].copy_from_slice(line);
        }
    }
    Ok((encode_png(&sheet, (edge, height)), (edge, height)))
}

fn photos(path: &Path, models: Option<&Path>, board: &Board, case: &[(PathBuf, f64)], shots: &[CaseShot]) -> Option<Vec<Vec<u8>>> {
    let project = Project::open(&path.with_extension("kicad_pro")).ok();
    let finishes = crate::enclosure::finishes(path.parent()?);
    let pieces: Vec<CasePiece> = case.iter().zip(finishes).map(|((file, lift), (_, made))| CasePiece { file: file.clone(), lift: *lift, made }).collect();
    let name = path.file_stem()?.to_string_lossy();
    case_photos(&Input { board, project: project.as_ref(), file: path, name: &name }, models, &pieces, shots, Preset::Porcelain, SAMPLES, &mut Reporter::default()).ok()
}

fn traced(path: &Path, models: Option<&Path>, board: &Board, case: &[(PathBuf, f64)], shot: &CaseShot) -> Option<Vec<u8>> {
    let around: Vec<_> = case.iter().map(|(file, lift)| Model3d {
        filename: file.to_string_lossy().into_owned(), offset: [0.0, 0.0, if shot.open { *lift } else { 0.0 }], scale: [1.0; 3], rotation: [0.0; 3], opacity: 1.0, show: true,
    }).collect();
    let job = PcbRender {
        zoom: 0.4,
        pivot_z: around.iter().map(|model| model.offset[2]).fold(0.0, f64::max) / 20.0,
        rotation_x: shot.tilt_degrees.into(),
        rotation_z: shot.turn_degrees.into(),
        width: shot.size.0 as i32,
        height: shot.size.1 as i32,
        perspective: true,
        light_top_intensity: [0.3; 3],
        light_bottom_intensity: [0.3; 3],
        light_side_intensity: [0.35; 3],
        light_camera_intensity: [0.15; 3],
        ..PcbRender::default()
    };
    let picture = crate::cli::pcb_render::trace_reply(&job, board.clone(), &BoardFile::new(path), models, &around)?;
    let mut rgba = vec![0; (shot.size.0 * shot.size.1 * 4) as usize];
    let traced = picture.top_down_rgba();
    let (from, to) = (picture.size[0] as usize * 4, shot.size.0 as usize * 4);
    for (line, row) in rgba.chunks_exact_mut(to).zip(traced.chunks_exact(from)) {
        let width = from.min(to);
        line[..width].copy_from_slice(&row[..width]);
    }
    Some(rgba)
}
