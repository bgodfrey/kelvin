use std::path::{Path, PathBuf};

use super::bundle::{self, Options};
use super::checks::{Level, outline};
use super::house::House;
use super::panel::{self, Source, Spec, Weight as Gravity};
use crate::pcb::{parse_board, write_board};
use crate::project::project_file::ProjectFile;

const CHEAP_MM: f64 = 100.0;
const MOST_ON_PANEL: u32 = 20;

pub struct Made {
    pub folder: PathBuf,
    pub files: Vec<(&'static str, PathBuf)>,
    pub sheet: Vec<(String, String)>,
    pub problems: Vec<(String, String)>,
    pub grid: Option<(u32, u32)>,
}

pub fn files(board: &Path, out: &Path) -> Result<Made, String> {
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let done = bundle::build(&Options { house: House::Jlcpcb, board: board.to_owned(), out: out.to_owned(), check_zones: true, smd_only: false, drc: true }).map_err(|error| error.to_string())?;
    let sheet = std::fs::read_to_string(&done.order).map_err(|error| error.to_string())?;
    let size = outline(&bundle::load(board).map_err(|error| error.to_string())?);
    let gap = f64::from(Spec::default().gap) / 1e6;
    let fits = |length: i32, room: f64| ((room + gap) / (f64::from(length) / 1e6 + gap)).floor() as u32;
    let grid = (size.width > 0 && size.height > 0).then(|| {
        let columns = fits(size.width, CHEAP_MM).min(MOST_ON_PANEL);
        (columns, fits(size.height, CHEAP_MM - 2.0 * f64::from(Spec::default().rail) / 1e6).min(MOST_ON_PANEL / columns.max(1)))
    }).filter(|(columns, rows)| columns * rows > 1);
    Ok(Made {
        folder: out.to_owned(),
        files: vec![("Gerbers", done.zip), ("Parts list", done.bom), ("Part positions", done.cpl)],
        sheet: sheet.lines().filter_map(|line| line.split_once(": ")).map(|(label, value)| (label.to_owned(), value.to_owned())).collect(),
        problems: done.checks.into_iter().filter(|check| check.level == Level::Fail).map(|check| (check.title.to_string(), check.detail)).collect(),
        grid,
    })
}

pub fn panelled(board: &Path, out: &Path, (columns, rows): (u32, u32)) -> Result<Made, String> {
    let source = bundle::load(board).map_err(|error| error.to_string())?;
    let project = std::fs::read_to_string(board.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::load(&text).ok());
    let rules = std::fs::read_to_string(board.with_extension("kicad_dru")).ok();
    let name = board.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let spec = Spec { columns, ..Spec::default() };
    let sources = [Source { name: name.clone(), board: &source, project: project.as_ref(), rules: rules.as_deref(), copies: columns * rows }];
    let plan = panel::plan(&sources, &spec).map_err(|error| error.to_string())?;
    if let Some(problem) = plan.problems.iter().find(|problem| problem.weight == Gravity::Fail) {
        return Err(format!("This board does not fit on a panel. {}", problem.text));
    }
    let mut built = panel::build(&sources, &spec, &plan, board).map_err(|error| error.to_string())?;
    let path = out.join(format!("{name}-panel.kicad_pcb"));
    let file = path.with_extension("kicad_pro");
    built.project.set("meta.filename", serde_json::json!(file.file_name().map(|name| name.to_string_lossy())));
    let text = write_board(&built.board);
    parse_board(&text).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let rules = built.rules.map(|rules| (path.with_extension("kicad_dru"), rules));
    for (path, text) in [(path.clone(), text), (file, built.project.write())].into_iter().chain(rules) {
        crate::atomic_file::write(&path, text.as_bytes()).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    files(&path, out)
}
