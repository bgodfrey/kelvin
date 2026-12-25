// Port of KiCad 10.0.8 cvpcb/auto_associate.cpp (GetQuotedText, sortListbyCmpValue, buildEquivalenceList) and GetLine of
// common/string_utils.cpp.

use std::path::{Path, PathBuf};

use crate::project::env_vars::Environment;
use crate::sch::std_sort;

#[derive(Debug, Clone, PartialEq)]
pub struct FootprintEquivalence {
    pub component_value: String,
    pub footprint_fpid: String,
}

fn quoted_text(text: &mut String) -> String {
    let Some(open) = text.find('\'') else { return String::new() };
    let rest = text[open + 1..].to_string();
    let Some(close) = rest.find('\'') else { return String::new() };
    *text = rest[close + 1..].to_string();
    rest[..close].to_string()
}

pub fn build_equivalence_list(files: &[String], environment: &Environment, search: &[PathBuf]) -> (Vec<FootprintEquivalence>, Vec<String>) {
    let mut list = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        let name = PathBuf::from(environment.expand(file, true));
        let path = if name.is_absolute() || name.is_file() { Some(name.clone()) } else { search.iter().map(|dir| dir.join(&name)).find(|path| path.is_file()) };
        let full_name = name.file_name().map_or(String::new(), |name| name.to_string_lossy().into_owned());
        let Some(path) = path else {
            errors.push(format!("Equivalence file '{full_name}' could not be found."));
            continue;
        };
        match read_file(&path) {
            Some(equivalences) => list.extend(equivalences),
            None => errors.push(format!("Error opening equivalence file '{}'.", path.display())),
        }
    }
    (list, errors)
}

fn read_file(path: &Path) -> Option<Vec<FootprintEquivalence>> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut list = Vec::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with(['#', '\n', '\r']) {
            continue;
        }
        let mut line = line.split(['\n', '\r']).next().unwrap_or_default().to_string();
        let value = quoted_text(&mut line);
        if value.is_empty() {
            continue;
        }
        let footprint = quoted_text(&mut line);
        if footprint.is_empty() {
            continue;
        }
        list.push(FootprintEquivalence { component_value: value.replace(' ', "_"), footprint_fpid: footprint });
    }
    Some(list)
}

pub fn sort_by_component_value(list: &mut [FootprintEquivalence]) {
    std_sort::sort_by(list, |reference, test| reference.component_value.cmp(&test.component_value).is_gt());
}
