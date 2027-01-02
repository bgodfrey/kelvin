// Port of KiCad 10.0.8 eeschema/sim/sim_library.cpp, eeschema/sim/sim_library_spice.cpp and
// eeschema/sim/spice_library_parser.cpp.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::io_error::IoError;
use super::model::SimModel;
use super::spice_grammar::{Rule, parse_source};
use super::{Reporter, Severity, files, vendor_file};

pub const LIBRARY_FIELD: &str = "Sim.Library";
pub const NAME_FIELD: &str = "Sim.Name";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    Spice,
    Ibis,
}

#[derive(Debug, Clone)]
pub struct SimLibrary {
    pub kind: LibraryKind,
    pub file_path: String,
    pub model_names: Vec<String>,
    pub models: Vec<Option<Arc<SimModel>>>,
    pub locked: BTreeSet<String>,
    pub unreadable: Option<String>,
}

pub type PathResolver<'a> = &'a mut dyn FnMut(&str, &str, &mut Reporter) -> String;

impl SimLibrary {
    pub fn create(file_path: &str, reporter: &mut Reporter, resolver: PathResolver) -> Result<SimLibrary, IoError> {
        let kind = if file_path.ends_with("ibs") { LibraryKind::Ibis } else { LibraryKind::Spice };
        let mut library = SimLibrary {
            kind,
            file_path: file_path.to_string(),
            model_names: Vec::new(),
            models: Vec::new(),
            locked: BTreeSet::new(),
            unreadable: None,
        };
        match kind {
            LibraryKind::Ibis => super::ibis::read_library(&mut library, reporter),
            LibraryKind::Spice => library.read_spice_file(reporter, resolver)?,
        }
        Ok(library)
    }

    pub fn find_model(&self, model_name: &str) -> Option<&SimModel> {
        let lower_name = model_name.to_lowercase();
        let index = self.model_names.iter().position(|name| name.to_lowercase() == lower_name)?;
        self.models[index].as_deref()
    }

    pub fn find_shared_model(&self, model_name: &str) -> Option<&Arc<SimModel>> {
        let lower_name = model_name.to_lowercase();
        let index = self.model_names.iter().position(|name| name.to_lowercase() == lower_name)?;
        self.models[index].as_ref()
    }

    fn read_spice_file(&mut self, reporter: &mut Reporter, resolver: PathResolver) -> Result<(), IoError> {
        let mut read = SpiceRead::default();
        parse_file(&self.file_path.clone(), reporter, resolver, &mut read, &mut Vec::new());
        self.locked = read.locked;
        self.unreadable = read.unreadable;
        self.model_names = read.queue.iter().map(|(name, _)| name.clone()).collect();
        self.models = vec![None; read.queue.len()];
        for (ii, (_, source)) in read.queue.iter().enumerate() {
            self.models[ii] = SimModel::create_spice(self, source, true)?.map(Arc::new);
        }
        for (ii, (_, source)) in read.queue.iter().enumerate() {
            if self.models[ii].is_none() {
                self.models[ii] = SimModel::create_spice(self, source, false)?.map(Arc::new);
            }
        }
        self.spread_locked();
        Ok(())
    }

    fn spread_locked(&mut self) {
        loop {
            let mut added = false;
            for (index, model) in self.models.iter().enumerate() {
                let Some(model) = model else { continue };
                let name = self.model_names[index].to_lowercase();
                if self.locked.contains(&name) {
                    continue;
                }
                if model.spice_code.lines().filter_map(called_subckt).any(|called| self.locked.contains(&called)) {
                    self.locked.insert(name);
                    added = true;
                }
            }
            if !added {
                return;
            }
        }
    }
}

fn called_subckt(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let instance = words.next()?;
    if !instance.as_bytes().first().is_some_and(|first| matches!(first, b'x' | b'X')) {
        return None;
    }
    let mut last = None;
    for word in words {
        if word.eq_ignore_ascii_case("params:") || word.contains('=') {
            break;
        }
        last = Some(word.trim_matches(|c| matches!(c, ',' | ';')).to_lowercase());
    }
    last.filter(|name| !name.is_empty())
}

fn read_file_bytes(file_path: &str) -> Result<Vec<u8>, IoError> {
    if !files::is_file(Path::new(file_path)) {
        return Err(IoError::new(format!("File '{file_path}' does not exist.")));
    }
    files::read(Path::new(file_path)).map_err(|_| IoError::new(format!("Cannot open file '{file_path}'.")))
}

fn lossy_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).into_owned();
    if cfg!(windows) { text.replace("\r\n", "\n") } else { text }
}

pub fn safe_read_file(file_path: &str) -> Result<String, IoError> {
    read_file_bytes(file_path).map(|bytes| lossy_text(&bytes))
}

fn library_selector(rule: Rule) -> bool {
    matches!(
        rule,
        Rule::ModelUnit
            | Rule::ModelName
            | Rule::DotInclude
            | Rule::DotIncludePathWithoutQuotes
            | Rule::DotIncludePathWithoutApostrophes
            | Rule::DotIncludePath
            | Rule::UnknownLine
    )
}

#[derive(Default)]
struct SpiceRead {
    queue: Vec<(String, String)>,
    locked: BTreeSet<String>,
    unreadable: Option<String>,
}

fn parse_file(file_path: &str, reporter: &mut Reporter, resolver: PathResolver, read: &mut SpiceRead, including: &mut Vec<PathBuf>) {
    let identity = files::identity(Path::new(file_path));
    if including.contains(&identity) {
        reporter.report(&format!("File '{file_path}' includes itself."), Severity::Error);
        return;
    }
    let bytes = match read_file_bytes(file_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            reporter.report(error.message(), Severity::Error);
            return;
        }
    };
    if let Some(unreadable) = vendor_file::unreadable(&bytes) {
        if read.unreadable.is_none() {
            read.unreadable = Some(unreadable);
        }
        return;
    }
    let contents = lossy_text(&bytes);
    let contents = match vendor_file::without_locked_blocks(&contents) {
        Some((contents, locked)) => {
            read.locked.extend(locked);
            contents
        }
        None => contents,
    };
    let root = match parse_source(&contents, file_path, library_selector) {
        Ok(root) => root,
        Err(error) => {
            reporter.report(&error.what(), Severity::Error);
            return;
        }
    };
    including.push(identity);
    for node in &root {
        match node.kind {
            Rule::ModelUnit => {
                let name = node.children.first().map_or("", |child| child.text(&contents));
                read.queue.push((name.to_string(), node.text(&contents).to_string()));
            }
            Rule::DotInclude => {
                let path = node.children.first().map_or("", |child| child.text(&contents));
                let library = resolver(path, file_path, reporter);
                parse_file(&library, reporter, resolver, read, including);
            }
            _ => {}
        }
    }
    including.pop();
}
