// Port of KiCad 10.0.8 eeschema/sim/sim_library.cpp, eeschema/sim/sim_library_spice.cpp and
// eeschema/sim/spice_library_parser.cpp.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::io_error::IoError;
use super::model::SimModel;
use super::spice_grammar::{Rule, parse_source};
use super::{Reporter, Severity, files};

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
}

pub type PathResolver<'a> = &'a mut dyn FnMut(&str, &str, &mut Reporter) -> String;

impl SimLibrary {
    pub fn create(file_path: &str, reporter: &mut Reporter, resolver: PathResolver) -> Result<SimLibrary, IoError> {
        let kind = if file_path.ends_with("ibs") { LibraryKind::Ibis } else { LibraryKind::Spice };
        let mut library = SimLibrary { kind, file_path: file_path.to_string(), model_names: Vec::new(), models: Vec::new() };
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
        let mut queue = Vec::new();
        parse_file(&self.file_path.clone(), reporter, resolver, &mut queue, &mut Vec::new());
        self.model_names = queue.iter().map(|(name, _)| name.clone()).collect();
        self.models = vec![None; queue.len()];
        for (ii, (_, source)) in queue.iter().enumerate() {
            self.models[ii] = SimModel::create_spice(self, source, true)?.map(Arc::new);
        }
        for (ii, (_, source)) in queue.iter().enumerate() {
            if self.models[ii].is_none() {
                self.models[ii] = SimModel::create_spice(self, source, false)?.map(Arc::new);
            }
        }
        Ok(())
    }
}

pub fn safe_read_file(file_path: &str) -> Result<String, IoError> {
    if !files::is_file(Path::new(file_path)) {
        return Err(IoError::new(format!("File '{file_path}' does not exist.")));
    }
    let bytes = files::read(Path::new(file_path)).map_err(|_| IoError::new(format!("Cannot open file '{file_path}'.")))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(if cfg!(windows) { text.replace("\r\n", "\n") } else { text })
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

fn parse_file(file_path: &str, reporter: &mut Reporter, resolver: PathResolver, queue: &mut Vec<(String, String)>, including: &mut Vec<PathBuf>) {
    let identity = files::identity(Path::new(file_path));
    if including.contains(&identity) {
        reporter.report(&format!("File '{file_path}' includes itself."), Severity::Error);
        return;
    }
    let contents = match safe_read_file(file_path) {
        Ok(contents) => contents,
        Err(error) => {
            reporter.report(error.message(), Severity::Error);
            return;
        }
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
                queue.push((name.to_string(), node.text(&contents).to_string()));
            }
            Rule::DotInclude => {
                let path = node.children.first().map_or("", |child| child.text(&contents));
                let library = resolver(path, file_path, reporter);
                parse_file(&library, reporter, resolver, queue, including);
            }
            _ => {}
        }
    }
    including.pop();
}
