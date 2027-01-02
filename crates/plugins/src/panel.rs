use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::fab::house::House;
use kelvin_engine::fab::panel::{Added, Checked, Compared, Panel, Plan, Rails, Separation, Source, Spec, Weight, build, compare_drc, plan};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_render::library::board_preview;
use kelvin_render::pcb::Palette;
use kelvin_render::try_render_rgba;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use crate::picture::Image;

const PICTURE: (u32, u32) = (1600, 1100);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct PanelArgs {
    #[serde(default)]
    rows: Option<u32>,
    #[serde(default)]
    columns: Option<u32>,
    #[serde(default)]
    separation: Option<String>,
    #[serde(default)]
    rails: Option<String>,
    #[serde(default)]
    rail: Option<i32>,
    #[serde(default)]
    gap: Option<i32>,
    #[serde(default)]
    tabs: Option<u32>,
    #[serde(default)]
    tab_width: Option<i32>,
    #[serde(default)]
    bite_drill: Option<i32>,
    #[serde(default)]
    bite_pitch: Option<i32>,
    #[serde(default)]
    fiducials: Option<bool>,
    #[serde(default)]
    tooling: Option<i32>,
    #[serde(default)]
    quarters: u32,
    #[serde(default)]
    alternate: bool,
    #[serde(default)]
    house: Option<String>,
    #[serde(default)]
    also: String,
    #[serde(default)]
    also_copies: u32,
    #[serde(default)]
    output: String,
    #[serde(default)]
    drc: Option<bool>,
}

fn bad(op: &str, message: impl Into<String>) -> Failure {
    let hint = crate::reference::signature_of(op).unwrap_or_else(|| "kelvin.d.ts declares the panel options".to_owned());
    Failure::new("bad arguments", op, message, hint)
}

fn refused(op: &str, error: kelvin_engine::fab::FabError) -> Failure {
    Failure::new("the panel cannot be made", op, error.to_string(), "fix what the panel build named, then plan it again")
}

fn spec(op: &str, args: &PanelArgs) -> Result<Spec, Failure> {
    let usual = Spec::default();
    let separation = match args.separation.as_deref().unwrap_or("tabs") {
        "tabs" => Separation::Tabs,
        "v-score" => Separation::VScore,
        other => return Err(bad(op, format!("separation is \"tabs\" or \"v-score\", not {other:?}"))),
    };
    let rails = match args.rails.as_deref().unwrap_or("top-bottom") {
        "none" => Rails::None,
        "top-bottom" => Rails::TopBottom,
        "left-right" => Rails::LeftRight,
        "frame" => Rails::Frame,
        other => return Err(bad(op, format!("rails are \"none\", \"top-bottom\", \"left-right\" or \"frame\", not {other:?}"))),
    };
    let house = match args.house.as_deref().unwrap_or("jlcpcb").to_ascii_lowercase().as_str() {
        "jlcpcb" => House::Jlcpcb,
        "pcbway" => House::Pcbway,
        "oshpark" => House::Oshpark,
        other => return Err(bad(op, format!("house is JLCPCB, PCBWay or OSHPark, not {other:?}"))),
    };
    Ok(Spec {
        columns: args.columns.unwrap_or(usual.columns),
        separation,
        gap: args.gap.unwrap_or(usual.gap),
        rails,
        rail: args.rail.unwrap_or(usual.rail),
        tabs_per_side: args.tabs.unwrap_or(usual.tabs_per_side),
        tab_width: args.tab_width.unwrap_or(usual.tab_width),
        bite_drill: args.bite_drill.unwrap_or(usual.bite_drill),
        bite_pitch: args.bite_pitch.unwrap_or(usual.bite_pitch),
        fiducials: args.fiducials.unwrap_or(usual.fiducials),
        tooling_drill: args.tooling.unwrap_or(usual.tooling_drill),
        quarters: args.quarters % 4,
        alternate: args.alternate,
        house,
    })
}

struct Other {
    path: PathBuf,
    board: Board,
    project: Option<ProjectFile>,
    rules: Option<String>,
}

fn other(engine: &Engine, reach: &Reach, op: &str, named: &str) -> Result<Other, Failure> {
    let chosen = reach.reads.iter().find(|path| path.as_os_str() == named).cloned();
    let path = match chosen {
        Some(path) if path.is_absolute() => path,
        Some(path) => outputs::project_dir(engine, op)?.join(path),
        None => outputs::inside(engine, op, named)?,
    };
    let unreadable = |cause: String| Failure::new("cannot read the second board", op, format!("{}: {cause}", path.display()), "choose a .kicad_pcb file");
    let text = std::fs::read_to_string(&path).map_err(|error| unreadable(error.to_string()))?;
    let board = kelvin_engine::pcb::parse_board(&text).map_err(|error| unreadable(error.to_string()))?;
    let project = std::fs::read_to_string(path.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::parse(&text).ok());
    let rules = rules_beside(op, &path)?;
    Ok(Other { path, board, project, rules })
}

fn rules_beside(op: &str, board: &Path) -> Result<Option<String>, Failure> {
    let path = board.with_extension("kicad_dru");
    match std::fs::read_to_string(&path) {
        Ok(rules) => Ok(Some(rules)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Failure::new("cannot read the custom rules", op, format!("{}: {error}", path.display()), "close the rules file in another program, or move it aside")),
    }
}

struct Job {
    path: PathBuf,
    rules: Option<String>,
    spec: Spec,
    second: Option<Other>,
    main_copies: u32,
    second_copies: u32,
}

impl Job {
    fn of(engine: &Engine, reach: &Reach, op: &str, args: &PanelArgs) -> Result<Job, Failure> {
        let spec = spec(op, args)?;
        let total = args.rows.unwrap_or(1).checked_mul(spec.columns).filter(|total| *total > 0).ok_or_else(|| bad(op, "rows and columns are at least 1"))?;
        let second = match args.also.is_empty() {
            true => None,
            false => Some(other(engine, reach, op, &args.also)?),
        };
        let second_copies = if second.is_some() { args.also_copies.max(1) } else { 0 };
        let main_copies = total.checked_sub(second_copies).filter(|copies| *copies > 0).ok_or_else(|| bad(op, format!("{second_copies} copies of the second board leave no place for this one in {total} places")))?;
        let path = outputs::board_path(engine, op)?;
        let rules = rules_beside(op, &path)?;
        Ok(Job { path, rules, spec, second, main_copies, second_copies })
    }

    fn sources<'a>(&'a self, engine: &'a Engine) -> Vec<Source<'a>> {
        let mut sources = vec![Source { name: outputs::stem(&self.path), board: engine.design().pcb(), project: engine.project.as_ref().map(|project| &project.file), rules: self.rules.as_deref(), copies: self.main_copies }];
        if let Some(second) = &self.second {
            sources.push(Source { name: outputs::stem(&second.path), board: &second.board, project: second.project.as_ref(), rules: second.rules.as_deref(), copies: self.second_copies });
        }
        sources
    }
}

fn point(at: V2) -> Value {
    json!([at.x, at.y])
}

fn rect(found: &Box2I) -> Value {
    json!([found.left(), found.top(), found.right(), found.bottom()])
}

fn geometry(planned: &Plan, spec: &Spec) -> Value {
    let rings = |set: &kelvin_engine::geom::shape_poly_set::ShapePolySet| -> Vec<Value> {
        set.cpolygons().iter().flatten().map(|chain| Value::Array(chain.cpoints().iter().map(|&at| point(at)).collect())).collect()
    };
    let boards: Vec<Value> = planned.placements.iter().map(|placement| json!({ "source": placement.source, "rings": rings(&placement.outline), "box": rect(&placement.bbox) })).collect();
    let problems: Vec<Value> = planned
        .problems
        .iter()
        .map(|problem| {
            let level = if problem.weight == Weight::Fail { "error" } else { "warn" };
            match problem.at {
                Some(at) => json!({ "level": level, "text": problem.text, "at": point(at) }),
                None => json!({ "level": level, "text": problem.text }),
            }
        })
        .collect();
    json!({
        "panel": rect(&planned.panel),
        "size": [planned.panel.width(), planned.panel.height()],
        "boards": boards,
        "rails": planned.frame.iter().map(rect).collect::<Vec<_>>(),
        "tabs": planned.tabs.iter().map(|tab| json!({ "box": rect(&tab.rect), "bites": tab.bites.iter().map(|&at| point(at)).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "material": rings(&planned.material),
        "scores": planned.scores.iter().map(|&(from, to)| json!([point(from), point(to)])).collect::<Vec<_>>(),
        "fiducials": planned.fiducials.iter().map(|&at| point(at)).collect::<Vec<_>>(),
        "tooling": planned.tooling.iter().map(|&at| point(at)).collect::<Vec<_>>(),
        "biteDrill": spec.bite_drill,
        "toolingDrill": spec.tooling_drill,
        "problems": problems,
    })
}

pub(crate) fn planned(engine: &Engine, reach: &Reach, args: PanelArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.panel.plan";
    let job = Job::of(engine, reach, OP, &args)?;
    let found = plan(&job.sources(engine), &job.spec).map_err(|error| refused(OP, error))?;
    Ok(geometry(&found, &job.spec))
}

fn target(engine: &Engine, op: &str, job: &Job, args: &PanelArgs) -> Result<PathBuf, Failure> {
    let name = match args.output.is_empty() {
        true => format!("{}-panel.kicad_pcb", outputs::stem(&job.path)),
        false if args.output.ends_with(".kicad_pcb") => args.output.clone(),
        false => format!("{}.kicad_pcb", args.output),
    };
    let path = outputs::inside(engine, op, &name)?;
    let second = job.second.as_ref().map(|second| second.path.as_path());
    let same = |other: &Path| std::fs::canonicalize(other).ok().is_some_and(|other| std::fs::canonicalize(&path).ok() == Some(other));
    if path == job.path || same(&job.path) || second.is_some_and(same) {
        return Err(bad(op, "the panel is written beside the boards it holds, under its own name"));
    }
    if path.exists() {
        let ours = std::fs::read_to_string(&path).ok().and_then(|text| kelvin_engine::pcb::parse_board(&text).ok()).is_some_and(|board| board.properties.contains_key("KELVIN_PANEL"));
        if !ours {
            return Err(Failure::new("the file exists", op, format!("{} is not a panel Kelvin wrote", path.display()), "choose another name"));
        }
    }
    Ok(path)
}

fn checked(job: &Job, engine: &Engine, path: &Path, panel: &Panel) -> Compared {
    let sources: Vec<Checked> = job
        .sources(engine)
        .iter()
        .zip(std::iter::once(&job.path).chain(job.second.as_ref().map(|second| &second.path)))
        .map(|(source, path)| Checked { path, board: source.board, project: source.project, rules: source.rules, copies: source.copies })
        .collect();
    compare_drc(&Checked { path, board: &panel.board, project: Some(&panel.project), rules: panel.rules.as_deref(), copies: 1 }, &sources)
}

fn picture(path: &Path) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| {
        let preview = board_preview(path, Palette::Kelvin, PICTURE)?;
        let image = Image { size: PICTURE, rgba: try_render_rgba(&preview.scene, &preview.camera, PICTURE).ok()? };
        crate::picture::stack(&image, &[]).ok()
    })
    .ok()
    .flatten()
}

pub(crate) fn write(engine: &mut Engine, reach: &Reach, written: &mut Outputs, args: PanelArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.panel.write";
    let job = Job::of(engine, reach, OP, &args)?;
    let path = target(engine, OP, &job, &args)?;
    let sources = job.sources(engine);
    let found = plan(&sources, &job.spec).map_err(|error| refused(OP, error))?;
    let mut report = geometry(&found, &job.spec);
    if reach.dry {
        report["board"] = json!(path.display().to_string());
        return Ok(report);
    }
    let mut panel = build(&sources, &job.spec, &found, &job.path).map_err(|error| refused(OP, error))?;
    drop(sources);
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    panel.project.set("meta.filename", json!(name(&path.with_extension("kicad_pro"))));
    panel.board = kelvin_engine::pcb::parse_board(&kelvin_engine::pcb::write_board(&panel.board)).map_err(|error| Failure::new("the panel cannot be made", OP, format!("it does not read back: {error}"), "this is a fault in Kelvin and nothing was written; report it with the panel options"))?;
    panel.board.file_name = path.display().to_string();
    let mut files = vec![path.clone(), path.with_extension("kicad_pro")];
    if panel.rules.is_some() {
        files.push(path.with_extension("kicad_dru"));
    }
    let replacing = path.exists();
    for file in &files[1..] {
        outputs::confined(engine, OP, file)?;
        if !replacing || file.is_symlink() {
            let writes = file.extension().map_or_else(String::new, |extension| extension.to_string_lossy().into_owned());
            outputs::replaceable(engine, OP, file, &writes)?;
        }
    }
    written.write_text(OP, &path, &kelvin_engine::pcb::write_board(&panel.board))?;
    written.write_text(OP, &path.with_extension("kicad_pro"), &panel.project.write())?;
    if let Some(rules) = &panel.rules {
        written.write(OP, &path.with_extension("kicad_dru"), rules.as_bytes())?;
    }
    if args.drc.unwrap_or(true) {
        let compared = checked(&job, engine, &path, &panel);
        let rows = |list: &[Added]| list.iter().map(|row| json!({ "title": row.title, "count": row.count, "example": row.example })).collect::<Vec<_>>();
        report["drc"] = json!({ "panel": compared.panel, "inherited": compared.inherited, "new": compared.new_violations(), "added": rows(&compared.added), "lost": compared.lost_violations(), "missing": rows(&compared.lost) });
    }
    written.picture = picture(&path);
    report["board"] = json!(path.display().to_string());
    report["files"] = json!(files.iter().map(|file| file.display().to_string()).collect::<Vec<_>>());
    report["notes"] = json!(panel.notes);
    report["dropped"] = json!(panel.dropped);
    if let Some(object) = report.as_object_mut() {
        for key in ["boards", "material", "tabs", "rails", "scores"] {
            if let Some(list) = object.remove(key) {
                object.insert(format!("{key}Count"), json!(list.as_array().map_or(0, Vec::len)));
            }
        }
    }
    Ok(report)
}
