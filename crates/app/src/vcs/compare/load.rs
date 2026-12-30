use std::path::PathBuf;

use kelvin_engine::core::{VcsProject, vcs_call};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::vcs::diff::{Diff, DocKind, Pair, layer_name, resolve_pair};
use kelvin_render::Scene;
use kelvin_render::diff::{BoardViews, DiffColors, Overlay, bring_forward, buried_layers, inputs, sheet_views, view_options};
use kelvin_render::pcb::{BoardScene, ViewOptions};
use kelvin_render::sch::SheetScene;
use kelvin_app::canvas::{GpuParts, Prepared};
use serde_json::json;

const COMMITS: u32 = 40;

pub struct Request {
    pub kind: DocKind,
    pub dir: PathBuf,
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub colors: DiffColors,
    pub dark: bool,
    pub sheet_palette: Vec<(i32, Color4d)>,
    pub gpu: [Option<GpuParts>; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub id: String,
    pub title: String,
    pub when: String,
}

pub struct Detail {
    board: Board,
    view: ViewOptions,
}

pub enum Drawing {
    Board(Box<BoardScene>),
    Sheet(Box<SheetScene>),
    Missing(Box<Scene>),
}

impl Drawing {
    pub fn scene(&mut self) -> &mut Scene {
        match self {
            Drawing::Board(board) => &mut board.scene,
            Drawing::Sheet(sheet) => &mut sheet.scene,
            Drawing::Missing(scene) => scene,
        }
    }
}

pub struct Page {
    pub sheet: usize,
    pub title: String,
    pub file: String,
    pub extent: (V2, V2),
    pub drawings: [Drawing; 3],
    pub overlay: Overlay,
}

pub struct Built {
    pub before: String,
    pub after: String,
    pub diff: Diff,
    pub pages: Vec<Page>,
    pub detail: Option<Box<Detail>>,
    pub uploads: Vec<(usize, Prepared)>,
    pub commits: Vec<Commit>,
}

impl Detail {
    pub fn show(&self, drawing: &mut BoardScene, side: usize, entries: &[usize], diff: &Diff) {
        bring_forward(drawing, &self.view, buried_layers(&self.board, entries, diff)[side]);
    }

    pub fn front(&self, side: usize, entry: usize, diff: &Diff) -> Option<String> {
        buried_layers(&self.board, &[entry], diff)[side].map(|layer| layer_name(&self.board, layer))
    }
}

fn commits(project: &VcsProject) -> Vec<Commit> {
    let Ok(log) = vcs_call(Some(project), "vcs.log", &json!({ "limit": COMMITS })) else { return Vec::new() };
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    log["commits"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|commit| Commit { id: text(&commit["hash"]), title: text(&commit["first_line"]), when: text(&commit["date_text"]) })
        .collect()
}

fn pair(request: &Request) -> Result<Pair, String> {
    let file = request.dir.join(format!("{}.{}", request.name, request.kind.extension()));
    let file = file.to_string_lossy().into_owned();
    let from = request.from.clone().unwrap_or_else(|| "HEAD".to_owned());
    let args = match &request.to {
        Some(to) => vec![from, to.clone(), file],
        None => vec![from, file],
    };
    resolve_pair(request.kind, &args, &request.dir).map_err(|error| error.to_string())
}

fn board(request: &Request, pair: &Pair) -> Result<(Diff, Vec<Page>, Option<Box<Detail>>), String> {
    let before = pair.before.board().map_err(|error| error.to_string())?;
    let after = pair.after.board().map_err(|error| error.to_string())?;
    let diff = kelvin_engine::vcs::diff::diff_boards(&before, &after);
    let (old, new) = std::thread::scope(|scope| {
        let old = scope.spawn(|| inputs(&before));
        let new = inputs(&after);
        (old.join().expect("connectivity builds"), new)
    });
    let view = view_options(request.dark);
    let views = BoardViews::build((&before, &old), (&after, &new), &diff, &view, request.colors, 1600.0 / 100_000_000.0);
    let page = Page {
        sheet: 0,
        title: String::new(),
        file: format!("{}.kicad_pcb", request.name),
        extent: views.extent,
        drawings: [Drawing::Board(Box::new(views.changes)), Drawing::Board(Box::new(views.before)), Drawing::Board(Box::new(views.after))],
        overlay: views.overlay,
    };
    Ok((diff, vec![page], Some(Box::new(Detail { board: after, view }))))
}

fn schematic(request: &Request, pair: &Pair) -> Result<(Diff, Vec<Page>, Option<Box<Detail>>), String> {
    let before = pair.before.schematic().map_err(|error| error.to_string())?;
    let after = pair.after.schematic().map_err(|error| error.to_string())?;
    let diff = kelvin_engine::vcs::diff::diff_schematics(&before, &after).map_err(|error| error.to_string())?;
    let pages = sheet_views(&before, &after, &diff, request.colors, &request.sheet_palette)
        .into_iter()
        .map(|view| {
            let size = view.changes.page_size;
            let ground = view.changes.scene.background;
            let drawing = |sheet: Option<SheetScene>| sheet.map_or_else(|| Drawing::Missing(Box::new(Scene::new(ground))), |sheet| Drawing::Sheet(Box::new(sheet)));
            let file = diff.sheets[view.sheet].file.file_name().map_or_else(|| format!("{}.kicad_sch", request.name), |name| name.to_string_lossy().into_owned());
            Page { sheet: view.sheet, title: view.title, file, extent: (V2::ZERO, size), drawings: [Drawing::Sheet(Box::new(view.changes)), drawing(view.before), drawing(view.after)], overlay: view.overlay }
        })
        .collect();
    Ok((diff, pages, None))
}

pub fn build(request: Request) -> Result<Box<Built>, String> {
    let project = VcsProject { dir: request.dir.clone(), name: request.name.clone(), view_only: false };
    let pair = pair(&request)?;
    let (diff, mut pages, detail) = match request.kind {
        DocKind::Board => board(&request, &pair)?,
        DocKind::Schematic => schematic(&request, &pair)?,
    };
    let mut uploads = Vec::new();
    if let Some(page) = pages.first_mut() {
        for (slot, (gpu, drawing)) in request.gpu.iter().zip(&mut page.drawings).enumerate() {
            if let Some(gpu) = gpu {
                uploads.push((slot, gpu.clone().uploaded(gpu.renderer(), drawing.scene())));
            }
        }
    }
    Ok(Box::new(Built { before: pair.before.label(), after: pair.after.label(), diff, pages, detail, uploads, commits: commits(&project) }))
}
