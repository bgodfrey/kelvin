// Port of KiCad 10.0.8 kicad/project_template.cpp, with the template scan, sort and description of
// kicad/dialogs/dialog_template_selector.cpp and the template folders of kicad/tools/kicad_manager_control.cpp.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;

use super::env_vars::{Environment, versioned_env_var_name};
use super::lockfile::LOCK_FILE_PREFIX;
use super::platform::{dir_entries, user_templates_path};

pub const METADIR: &str = "meta";
pub const METAFILE_INFO_HTML: &str = "info.html";
pub const METAFILE_ICON: &str = "icon.png";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    User,
    System,
    Browsed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectTemplate {
    pub base_path: PathBuf,
    pub title: String,
    pub description: String,
    pub icon: Option<PathBuf>,
    pub category: Category,
    pub error: Option<String>,
}

fn is_project_ext(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "kicad_pro" || e == "pro")
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn match_wild(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

struct FileTraverser {
    files: Vec<(PathBuf, bool)>,
    exclude: PathBuf,
    git_ignores: HashMap<PathBuf, Vec<String>>,
}

impl FileTraverser {
    fn ensure_git_files(&mut self, dir: &Path) {
        if self.git_ignores.contains_key(dir) {
            return;
        }
        let gitignore = dir.join(".gitignore");
        let patterns = match std::fs::read_to_string(&gitignore) {
            Ok(text) => {
                self.files.push((gitignore, false));
                text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect()
            }
            Err(_) => Vec::new(),
        };
        self.git_ignores.insert(dir.to_path_buf(), patterns);
        let gitattributes = dir.join(".gitattributes");
        if gitattributes.is_file() {
            self.files.push((gitattributes, false));
        }
    }

    fn is_ignored(&self, dir: &Path, name: &str, is_dir: bool) -> bool {
        let Some(patterns) = self.git_ignores.get(dir) else { return false };
        patterns.iter().any(|pattern| {
            let dir_only = pattern.ends_with('/');
            let pat = if dir_only { &pattern[..pattern.len() - 1] } else { pattern.as_str() };
            (!dir_only || is_dir) && match_wild(pat, name)
        })
    }

    fn on_file(&mut self, file: &Path) {
        let dir = file.parent().unwrap_or(Path::new("")).to_path_buf();
        self.ensure_git_files(&dir);
        let full_name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.is_ignored(&dir, &full_name, false) {
            return;
        }
        let name = stem(file);
        if !name.contains("fp-info-cache") && !name.starts_with(LOCK_FILE_PREFIX) {
            self.files.push((file.to_path_buf(), false));
        }
    }

    fn on_dir(&mut self, dir: &Path) -> bool {
        let parent = dir.parent().unwrap_or(Path::new("")).to_path_buf();
        self.ensure_git_files(&parent);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name == ".git" || self.is_ignored(&parent, &name, true) || dir.starts_with(&self.exclude) || name.ends_with("-backups") {
            return false;
        }
        self.files.push((dir.to_path_buf(), true));
        self.ensure_git_files(dir);
        true
    }

    fn traverse(&mut self, dir: &Path) {
        let entries = dir_entries(dir);
        for sub in entries.iter().filter(|p| p.is_dir()) {
            if self.on_dir(sub) {
                self.traverse(sub);
            }
        }
        for file in entries.iter().filter(|p| !p.is_dir()) {
            self.on_file(file);
        }
    }
}

fn replace_all(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() { text.to_string() } else { text.replace(from, to) }
}

fn with_sep(path: &Path) -> String {
    let mut s = path.to_string_lossy().into_owned();
    if !s.ends_with(std::path::MAIN_SEPARATOR) {
        s.push(std::path::MAIN_SEPARATOR);
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TemplateCopy {
    pub from: PathBuf,
    pub to: PathBuf,
    pub is_dir: bool,
}

fn check_sources(copies: &[TemplateCopy]) -> Result<(), String> {
    let mut destinations = HashMap::new();
    for copy in copies.iter().filter(|copy| !copy.is_dir) {
        match same_file::Handle::from_path(&copy.to) {
            Ok(handle) => { destinations.insert(handle, &copy.to); }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Cannot check '{}': {error}", copy.to.display())),
        }
    }
    if !destinations.is_empty() {
        for copy in copies.iter().filter(|copy| !copy.is_dir) {
            let source = same_file::Handle::from_path(&copy.from).map_err(|error| format!("Cannot check '{}': {error}", copy.from.display()))?;
            if let Some(path) = destinations.get(&source) {
                return Err(format!("{} is the template source {}. Choose another destination.", path.display(), copy.from.display()));
            }
        }
    }
    Ok(())
}

impl ProjectTemplate {
    pub fn new(path: &Path, category: Category) -> ProjectTemplate {
        let meta = path.join(METADIR);
        let html = meta.join(METAFILE_INFO_HTML);
        let error = if !path.is_dir() {
            Some(format!("Could not open the template path '{}'", path.display()))
        } else if !meta.is_dir() {
            Some(format!("Could not find the expected 'meta' directory at '{}'", meta.display()))
        } else if !html.is_file() {
            Some(format!("Could not find the expected meta HTML file at '{}'", html.display()))
        } else {
            None
        };
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let description = error.clone().unwrap_or_else(|| extract_description(&html));
        let icon = Some(meta.join(METAFILE_ICON)).filter(|p| p.is_file());
        ProjectTemplate { base_path: path.to_path_buf(), title, description, icon, category, error }
    }

    pub fn prj_dir_name(&self) -> String {
        self.base_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn file_list(&self) -> Vec<(PathBuf, bool)> {
        let mut sink = FileTraverser { files: Vec::new(), exclude: self.base_path.join(METADIR), git_ignores: HashMap::new() };
        sink.traverse(&self.base_path);
        sink.files
    }

    fn basename(&self, files: &[(PathBuf, bool)]) -> String {
        let mut basename = String::new();
        let mut multiple = false;
        for (file, _) in files.iter().filter(|(f, d)| !d && is_project_ext(f)) {
            let name = stem(file);
            if !basename.is_empty() && basename != name {
                multiple = true;
            }
            basename = name;
        }
        if multiple { self.prj_dir_name() } else { basename }
    }

    fn dest_dir(&self, src: &Path, is_dir: bool, new_project: &Path, basename: &str) -> PathBuf {
        let sep = std::path::MAIN_SEPARATOR_STR;
        let new_name = stem(new_project);
        let new_dir = new_project.parent().unwrap_or(Path::new(""));
        let folder = if is_dir { src } else { src.parent().unwrap_or(Path::new("")) };
        let path = replace_all(&with_sep(folder), &with_sep(&self.base_path), &with_sep(new_dir));
        let path = replace_all(&path, &format!("{sep}{basename}{sep}"), &format!("{sep}{new_name}{sep}"));
        PathBuf::from(replace_all(&path, &format!("{sep}{basename}-"), &format!("{sep}{new_name}-")))
    }

    pub fn destination_files(&self, new_project: &Path) -> Vec<PathBuf> {
        self.copies(new_project).into_iter().map(|copy| copy.to).collect()
    }

    pub fn copies(&self, new_project: &Path) -> Vec<TemplateCopy> {
        let files = self.file_list();
        let basename = self.basename(&files);
        let new_name = stem(new_project);
        files
            .iter()
            .map(|(src, is_dir)| {
                let dir = self.dest_dir(src, *is_dir, new_project, &basename);
                if *is_dir {
                    return TemplateCopy { from: src.clone(), to: dir, is_dir: true };
                }
                let (name, ext) = split_name(src);
                let file_ext = src.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let in_footprint_lib = src.parent().is_some_and(|p| p.to_string_lossy().ends_with(".pretty"));
                let keep = if file_ext == "kicad_wks" {
                    true
                } else if name.ends_with("-cache") || name.ends_with("-rescue") {
                    false
                } else {
                    file_ext == "dcm" || file_ext == "lib" || in_footprint_lib
                };
                let file_name = if keep { name } else { replace_all(&name, &basename, &new_name) };
                TemplateCopy { from: src.clone(), to: dir.join(format!("{file_name}{ext}")), is_dir: false }
            })
            .collect()
    }

    pub fn create_project(&self, new_project: &Path) -> Vec<String> {
        let mut errors = Vec::new();
        let copies = self.copies(new_project);
        if let Err(error) = check_sources(&copies) {
            return vec![error];
        }
        for copy in copies {
            let folder = if copy.is_dir { copy.to.clone() } else { copy.to.parent().unwrap_or(Path::new("")).to_path_buf() };
            if !folder.is_dir() && std::fs::create_dir_all(&folder).is_err() {
                errors.push(format!("Cannot create folder '{}'.", with_sep(&folder)));
                continue;
            }
            if copy.is_dir || !copy.from.is_file() {
                continue;
            }
            if std::fs::copy(&copy.from, &copy.to).is_err() {
                errors.push(format!("Cannot copy file '{}'.", copy.to.display()));
            } else if let Ok(meta) = std::fs::metadata(&copy.to) {
                let mut permissions = meta.permissions();
                if permissions.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    let _ = std::fs::set_permissions(&copy.to, permissions);
                }
            }
        }
        errors
    }
}

fn split_name(path: &Path) -> (String, String) {
    let full = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match path.extension() {
        Some(ext) => (stem(path), format!(".{}", ext.to_string_lossy())),
        None => (full, String::new()),
    }
}

fn decode_entities(text: &str) -> String {
    text.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
}

pub fn extract_description(html: &Path) -> String {
    static RE: OnceLock<[Regex; 5]> = OnceLock::new();
    let [meta, paragraph, body, tags, space] = RE.get_or_init(|| {
        [
            Regex::new(r#"(?i)<meta[^>]*name=["']description["'][^>]*content=["']([^"']*)["']"#).expect("compiles"),
            Regex::new(r"(?i)<p[^>]*>(.*?)</p>").expect("compiles"),
            Regex::new(r"(?is)<body[^>]*>(.*)</body>").expect("compiles"),
            Regex::new(r"<[^>]*>").expect("compiles"),
            Regex::new(r"\s+").expect("compiles"),
        ]
    });
    let Ok(text) = std::fs::read_to_string(html) else { return String::new() };
    let content: String = text.lines().map(|l| format!("{l} ")).collect();
    if let Some(m) = meta.captures(&content) {
        return m[1].to_string();
    }
    let clean = |raw: &str| space.replace_all(&decode_entities(&tags.replace_all(raw, " ")), " ").trim().to_string();
    if let Some(m) = paragraph.captures(&content) {
        let desc = clean(&m[1]);
        if !desc.is_empty() {
            return desc;
        }
    }
    if let Some(m) = body.captures(&content) {
        let body = clean(&m[1]);
        if body.chars().count() > 250 {
            return format!("{}...", body.chars().take(250).collect::<String>());
        }
        return body;
    }
    String::new()
}

pub fn ensure_default_project_template(base_dir: &Path) -> Option<PathBuf> {
    let template = base_dir.join("default");
    let meta = template.join(METADIR);
    std::fs::create_dir_all(&meta).ok()?;
    let info = meta.join(METAFILE_INFO_HTML);
    if !info.is_file() {
        std::fs::write(&info, "<html><head><title>Default</title></head><body><h3>Default KiCad project template.</h3></body></html>").ok()?;
    }
    let pro = template.join("default.kicad_pro");
    if !pro.is_file() {
        crate::richio::write_text(&pro, b"{\n  \"meta\": {\n    \"version\": 1\n  }\n}\n").ok()?;
    }
    Some(template)
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct TemplateFolders {
    pub user: Option<PathBuf>,
    pub system: Option<PathBuf>,
    pub default: Option<PathBuf>,
}

impl TemplateFolders {
    pub fn resolve(environment: &Environment) -> TemplateFolders {
        let resolve = |value: &str| -> Option<PathBuf> {
            let resolved = environment.expand(value, false);
            (!resolved.is_empty() && !resolved.contains("${") && !resolved.contains("$(")).then(|| PathBuf::from(resolved))
        };
        let user = environment.get("KICAD_USER_TEMPLATE_DIR").filter(|v| !v.is_empty()).and_then(resolve);
        let system = environment.get(&versioned_env_var_name("TEMPLATE_DIR")).filter(|v| !v.is_empty()).and_then(resolve);
        let mut default = user_templates_path().and_then(|root| ensure_default_project_template(&root));
        if let Some(root) = default.as_ref().and_then(|d| d.parent()).map(Path::to_path_buf) {
            let same = |p: &Option<PathBuf>| p.as_ref().is_some_and(|p| normalize(p) == normalize(&root));
            if same(&user) || same(&system) {
                default = None;
            }
        }
        TemplateFolders { user, system, default }
    }

    pub fn templates(&self, browsed: Option<&Path>) -> Vec<ProjectTemplate> {
        let mut list = Vec::new();
        scan_directory(self.user.as_deref(), Category::User, &mut list);
        scan_directory(self.system.as_deref(), Category::System, &mut list);
        let browsed_duplicate = browsed.is_some_and(|b| [&self.user, &self.system].iter().any(|p| p.as_ref().is_some_and(|p| normalize(p) == normalize(b))));
        if !browsed_duplicate {
            scan_directory(browsed, Category::Browsed, &mut list);
        }
        scan_directory(self.default.as_deref(), Category::System, &mut list);
        list.sort_by(|a, b| {
            let (ta, tb) = (a.title.to_lowercase(), b.title.to_lowercase());
            match (ta == "default", tb == "default") {
                _ if ta == tb => std::cmp::Ordering::Equal,
                (true, _) => std::cmp::Ordering::Less,
                (_, true) => std::cmp::Ordering::Greater,
                _ => ta.cmp(&tb),
            }
        });
        list
    }
}

fn normalize(path: &Path) -> PathBuf {
    let text = path.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
    PathBuf::from(if cfg!(windows) { text.to_lowercase().replace('/', "\\") } else { text })
}

fn scan_directory(path: Option<&Path>, category: Category, list: &mut Vec<ProjectTemplate>) {
    let Some(path) = path.filter(|p| p.is_dir()) else { return };
    if path.join(METADIR).is_dir() {
        list.push(ProjectTemplate::new(path, category));
        return;
    }
    for sub in dir_entries(path).into_iter().filter(|p| p.is_dir() && p.join(METADIR).is_dir()) {
        list.push(ProjectTemplate::new(&sub, category));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_whole_names() {
        assert!(match_wild("*.bak", "board.bak"));
        assert!(match_wild("fp-info-?ache", "fp-info-cache"));
        assert!(!match_wild("*.bak", "board.bak2"));
        assert!(match_wild("build", "build"));
    }
}
