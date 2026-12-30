// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp (s_allowedExtensionsToList, GetFileExt, addItemToProjectTree,
// ReCreateTreePrj, onExpand), kicad/project_tree.cpp (OnCompareItems) and kicad/tree_file_type.h.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;

use super::platform::is_hidden;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    LegacyProject,
    JsonProject,
    LegacySchematic,
    SexprSchematic,
    LegacyPcb,
    SexprPcb,
    Gerber,
    GerberJobFile,
    Html,
    Pdf,
    Txt,
    Md,
    Net,
    NetSpice,
    Unknown,
    Directory,
    CmpLink,
    Report,
    FpPlace,
    Drill,
    DrillNc,
    DrillXnc,
    Svg,
    Csv,
    DrawingSheet,
    FootprintFile,
    SchematicLibfile,
    SexprSymbolLibFile,
    DesignRules,
    ZipArchive,
    JobsetFile,
}

pub fn kind_extension(kind: FileKind) -> Option<&'static str> {
    KIND_EXTENSIONS.iter().find(|(k, _)| *k == kind).map(|(_, extension)| *extension)
}

const KIND_EXTENSIONS: &[(FileKind, &str)] = &[
    (FileKind::LegacyProject, "pro"),
    (FileKind::JsonProject, "kicad_pro"),
    (FileKind::LegacySchematic, "sch"),
    (FileKind::SexprSchematic, "kicad_sch"),
    (FileKind::LegacyPcb, "brd"),
    (FileKind::SexprPcb, "kicad_pcb"),
    (FileKind::Gerber, r"(gbr|gko|pho|(g[tb][alops])|(gm?\d\d*)|(gp[tb]))"),
    (FileKind::GerberJobFile, "gbrjob"),
    (FileKind::Html, "html"),
    (FileKind::Pdf, "pdf"),
    (FileKind::Txt, "txt"),
    (FileKind::Md, "md"),
    (FileKind::Net, "net"),
    (FileKind::NetSpice, "cir"),
    (FileKind::CmpLink, "cmp"),
    (FileKind::Report, "rpt"),
    (FileKind::FpPlace, "pos"),
    (FileKind::Drill, "drl"),
    (FileKind::DrillNc, "nc"),
    (FileKind::DrillXnc, "xnc"),
    (FileKind::Svg, "svg"),
    (FileKind::Csv, "csv"),
    (FileKind::DrawingSheet, "kicad_wks"),
    (FileKind::FootprintFile, "kicad_mod"),
    (FileKind::SchematicLibfile, "lib"),
    (FileKind::SexprSymbolLibFile, "kicad_sym"),
    (FileKind::DesignRules, "kicad_dru"),
    (FileKind::ZipArchive, "zip"),
    (FileKind::JobsetFile, "kicad_jobset"),
];

const ALLOWED: &[&str] = &[
    r"^.*\.pro$",
    r"^.*\.kicad_pro$",
    r"^.*\.pdf$",
    r"^.*\.sch$",
    r"^.*\.kicad_sch$",
    r"^[^$].*\.brd$",
    r"^[^$].*\.kicad_pcb$",
    r"^[^$].*\.kicad_dru$",
    r"^[^$].*\.kicad_wks$",
    r"^[^$].*\.kicad_mod$",
    r"^.*\.net$",
    r"^.*\.cir$",
    r"^.*\.lib$",
    r"^.*\.kicad_sym$",
    r"^.*\.txt$",
    r"^.*\.md$",
    r"^.*\.pho$",
    r"^.*\.gbr$",
    r"^.*\.gbrjob$",
    r"^.*\.gb[alops]$",
    r"^.*\.gt[alops]$",
    r"^.*\.g[0-9]{1,2}$",
    r"^.*\.gm[0-9]{1,2}$",
    r"^.*\.gko$",
    r"^.*\.odt$",
    r"^.*\.htm$",
    r"^.*\.html$",
    r"^.*\.rpt$",
    r"^.*\.csv$",
    r"^.*\.pos$",
    r"^.*\.cmp$",
    r"^.*\.drl$",
    r"^.*\.nc$",
    r"^.*\.xnc$",
    r"^.*\.svg$",
    r"^.*\.ps$",
    r"^.*\.zip$",
    r"^.*\.kicad_jobset",
    r"^no KiCad files found",
];

struct Patterns {
    allowed: Vec<Regex>,
    kinds: Vec<(FileKind, Regex)>,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        allowed: ALLOWED.iter().map(|p| Regex::new(&format!("(?i){p}")).expect("a tree filter compiles")).collect(),
        kinds: KIND_EXTENSIONS.iter().map(|(k, e)| (*k, Regex::new(&format!(r"(?i)^.*\.{e}$")).expect("a tree extension compiles"))).collect(),
    })
}

pub fn file_kind(path: &Path) -> Option<FileKind> {
    let name = path.to_string_lossy();
    let p = patterns();
    if !p.allowed.iter().any(|re| re.is_match(&name)) {
        return None;
    }
    Some(p.kinds.iter().find(|(_, re)| re.is_match(&name)).map_or(FileKind::Unknown, |(k, _)| *k))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeItem {
    pub name: String,
    pub path: PathBuf,
    pub kind: FileKind,
    pub root_file: bool,
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn projects_in(entries: &[PathBuf]) -> Vec<String> {
    entries.iter().filter(|p| p.extension().is_some_and(|e| e == "pro" || e == "kicad_pro")).map(|p| stem_of(p)).collect()
}

fn compare(a: &TreeItem, b: &TreeItem) -> Ordering {
    let dir = |i: &TreeItem| i.kind != FileKind::Directory;
    dir(a).cmp(&dir(b)).then((!a.root_file).cmp(&!b.root_file)).then_with(|| a.path.to_string_lossy().to_lowercase().cmp(&b.path.to_string_lossy().to_lowercase()))
}

pub fn list_dir(dir: &Path, project_file: &Path, show_all_schematics: bool) -> Vec<TreeItem> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    let projects = projects_in(&entries);
    let project_name = stem_of(project_file);
    let canonical_project = std::fs::canonicalize(project_file).ok();
    let mut items: Vec<TreeItem> = Vec::new();
    for path in entries {
        let is_project = canonical_project.is_some() && std::fs::canonicalize(&path).ok() == canonical_project;
        if (is_project && crate::vcs::is_project_file(&path)) || is_hidden(&path) {
            continue;
        }
        let kind = if path.is_dir() {
            FileKind::Directory
        } else {
            match file_kind(&path) {
                Some(kind) => kind,
                None => continue,
            }
        };
        let name = stem_of(&path);
        if kind == FileKind::LegacyProject && name.eq_ignore_ascii_case(&project_name) {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        if !show_all_schematics && (ext == "sch" || ext == "kicad_sch") && !projects.contains(&name) {
            continue;
        }
        let same_name = |i: &TreeItem| stem_of(&i.path).eq_ignore_ascii_case(&name);
        match kind {
            FileKind::LegacyProject if items.iter().any(|i| same_name(i) && i.kind == FileKind::JsonProject) => continue,
            FileKind::LegacySchematic if items.iter().any(|i| same_name(i) && i.kind == FileKind::SexprSchematic) => continue,
            FileKind::JsonProject => items.retain(|i| !(same_name(i) && i.kind == FileKind::LegacyProject)),
            FileKind::SexprSchematic => items.retain(|i| !(same_name(i) && i.kind == FileKind::LegacySchematic)),
            _ => {}
        }
        let lower = name.to_lowercase();
        let project_lower = project_name.to_lowercase();
        let root_file = lower == project_lower || lower.starts_with(&format!("{project_lower}-"));
        items.push(TreeItem { name: name_of(&path), path, kind, root_file });
    }
    items.sort_by(compare);
    items
}

pub fn in_git_repository(project_file: &Path) -> bool {
    project_file.ancestors().skip(1).any(|dir| dir.join(".git").exists())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectTree {
    pub root: String,
    pub project_file: PathBuf,
    pub exists: bool,
    pub items: Vec<TreeItem>,
}

pub fn project_tree(project_file: &Path, show_all_schematics: bool) -> ProjectTree {
    let mut exists = project_file.is_file();
    if !exists {
        exists = project_file.with_extension("pro").is_file();
    }
    let dir = project_file.parent().unwrap_or(Path::new(""));
    let items = if exists { list_dir(dir, project_file, show_all_schematics) } else { Vec::new() };
    ProjectTree { root: name_of(project_file), project_file: project_file.to_path_buf(), exists, items }
}
