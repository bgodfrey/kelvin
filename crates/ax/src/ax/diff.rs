use std::path::{Path, PathBuf};

use kelvin_engine::ax::{AxError, Compared, DEFAULT_LIMIT, DiffPicture, DiffReport, DocumentDiff, diff_fault, diff_targets};
use kelvin_engine::vcs::diff::{DocKind, named_design};
use kelvin_render::diff::StripOptions;
use serde::Deserialize;
use serde_json::{Value, json};

use super::shell::{find_project, save_picture};
use super::{Out, parse};
use crate::diff::compare;

const DEFAULT_STRIP: &str = "kelvin-diff.png";
const MOST_CROPS: usize = 40;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiffArgs {
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    view: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    out: Option<PathBuf>,
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    crops: Option<usize>,
}

pub(super) struct Answer {
    pub(super) text: String,
    pub(super) undrawn: bool,
}

pub(super) fn diff(args: Value, project: Option<&str>, cwd: &Path, out: Out) -> Result<Answer, AxError> {
    let args: DiffArgs = parse("diff", args)?;
    let view = match args.view.as_deref() {
        None => None,
        Some("board") => Some(DocKind::Board),
        Some("schematic") => Some(DocKind::Schematic),
        Some(other) => return Err(AxError::argument("view", format!("{other:?} is not a view"), "pass board or schematic, or leave it out for both")),
    };
    let limit = match args.limit {
        Some(0) => return Err(AxError::argument("limit", "the limit is 1 or more", format!("leave it out for {DEFAULT_LIMIT}"))),
        limit => limit.unwrap_or(DEFAULT_LIMIT),
    };
    let dark = match args.theme.as_deref() {
        None | Some("light") => false,
        Some("dark") => true,
        Some(other) => return Err(AxError::argument("theme", format!("{other:?} is not a theme"), "pass light or dark")),
    };
    let strip = StripOptions { dark, crops: args.crops.map_or(StripOptions::default().crops, |crops| crops.min(MOST_CROPS)), longest: None };
    let given = [
        (!args.versions.is_empty()).then(|| ("versions", json!(args.versions))),
        project.map(|path| ("project", json!(path))),
        args.view.as_ref().map(|view| ("view", json!(view))),
        args.out.as_ref().map(|path| ("out", json!(path))),
        args.theme.as_ref().map(|theme| ("theme", json!(theme))),
        args.crops.map(|crops| ("crops", json!(crops))),
    ];
    let recall: Vec<(&'static str, Value)> = given.into_iter().flatten().collect();
    let mut sources = args.versions;
    let named = sources.iter().any(|source| named_design(source, cwd).is_some());
    match project {
        Some(_) if named => return Err(AxError::argument("project", "the files to compare are named already", "leave --project out")),
        Some(path) => sources.push(path.to_owned()),
        None if named => {}
        None => sources.push(find_project(cwd)?.to_string_lossy().into_owned()),
    }
    let targets = diff_targets(&sources, view, cwd)?;
    let strips = targets.iter().filter(|target| matches!(target, Compared::Both(_))).count();
    let keep = args.out.is_none();
    let base = args.out.unwrap_or_else(|| PathBuf::from(DEFAULT_STRIP));
    let mut report = DiffReport { compared: String::new(), documents: Vec::new(), limit, pictures: Vec::new(), picture_error: None };
    for target in targets {
        let document = match target {
            Compared::OneSided { kind, file, absent } => DocumentDiff { kind, file, outcome: Err(absent) },
            Compared::Both(pair) => {
                let (diff, picture) = compare(&pair, |diff| (!diff.is_empty()).then_some(strip)).map_err(diff_fault)?;
                report.compared = format!("{} \u{2192} {}", pair.before.label(), pair.after.label());
                match picture {
                    Some(Ok(png)) => {
                        let path = save_picture(cwd, strip_path(&base, pair.kind, strips), keep, &png)?;
                        report.pictures.push(DiffPicture { view: pair.kind.noun(), png: path.display().to_string() });
                    }
                    Some(Err(failure)) => report.picture_error = Some(format!("no GPU device for rendering: {failure}")),
                    None => {}
                }
                DocumentDiff { kind: pair.kind, file: pair.name(), outcome: Ok(diff) }
            }
        };
        report.documents.push(document);
    }
    if report.compared.is_empty() {
        report.compared = sources.join(" ");
    }
    Ok(Answer { text: out.text(&report, &report.next(&recall)), undrawn: report.picture_error.is_some() })
}

fn strip_path(base: &Path, kind: DocKind, strips: usize) -> PathBuf {
    if strips < 2 {
        return base.to_owned();
    }
    let stem = base.file_stem().unwrap_or_default().to_string_lossy();
    let extension = base.extension().map_or("png".into(), |extension| extension.to_string_lossy());
    base.with_file_name(format!("{stem}-{}.{extension}", kind.noun()))
}
