// Port of KiCad 10.0.8 kicad/import_proj.cpp (IMPORT_PROJ_HELPER::AltiumProjectHandler: the [DocumentN] groups of a .PrjPcb).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::sch::hierarchy::normalize;

use super::project_variants::read_ini;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectDocuments {
    pub schematics: BTreeSet<String>,
    pub board: Option<PathBuf>,
    pub schematic_libraries: BTreeSet<String>,
    pub footprint_libraries: BTreeSet<String>,
}

const BOARD_EXTENSIONS: [&str; 4] = ["pcbdoc", "cspcbdoc", "cmpcbdoc", "swpcbdoc"];

fn absolute_document_path(path: &str, project_directory: &Path) -> PathBuf {
    let converted = PathBuf::from(path.replace('\\', "/"));
    if converted.is_absolute() { normalize(&converted) } else { normalize(&project_directory.join(converted)) }
}

// Forced by Altium: it writes projects on Windows, so a listed name may differ in case from the file.
fn on_disk(path: PathBuf) -> PathBuf {
    let (false, Some(parent), Some(name)) = (path.exists(), path.parent(), path.file_name()) else { return path };
    let parent = on_disk(parent.to_path_buf());
    let wanted = name.to_string_lossy().to_lowercase();
    let folder = if parent.as_os_str().is_empty() { Path::new(".") } else { &parent };
    let mut found = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.file_name()).filter(|entry| entry.to_string_lossy().to_lowercase() == wanted);
    match (found.next(), found.next()) {
        (Some(only), None) => parent.join(only),
        _ => parent.join(name),
    }
}

// Forced by LiChuang EDA exports: their .PrjPcb files are written in GB18030, and reading them as UTF-8 loses every non-ASCII document path, so the import would find no schematic or board.
pub(super) fn decode_ini_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::GB18030.decode(bytes).0.into_owned(),
    }
}

pub fn altium_project_parameters(project_file: &Path) -> Vec<(String, String)> {
    let Ok(bytes) = std::fs::read(project_file) else { return Vec::new() };
    read_ini(&decode_ini_bytes(&bytes))
        .iter()
        .filter(|group| group.name.strip_prefix("Parameter").is_some_and(|number| number.parse::<u32>().is_ok()))
        .map(|group| (group.read("Name").to_owned(), group.read("Value").to_owned()))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

pub fn altium_project_documents(project_file: &Path) -> ProjectDocuments {
    let mut documents = ProjectDocuments::default();
    let Ok(bytes) = std::fs::read(project_file) else { return documents };
    let project_directory = project_file.parent().unwrap_or(Path::new(""));
    for group in read_ini(&decode_ini_bytes(&bytes)) {
        let Some(number) = group.name.strip_prefix("Document") else { continue };
        if number.parse::<i64>().is_err() {
            continue;
        }
        let path = group.read("DocumentPath");
        if path.is_empty() {
            continue;
        }
        let file = on_disk(absolute_document_path(path, project_directory));
        let extension = file.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
        if documents.board.is_none() && BOARD_EXTENSIONS.contains(&extension.as_str()) {
            documents.board = Some(file.clone());
        }
        let full_path = file.display().to_string();
        match extension.as_str() {
            "schdoc" => {
                documents.schematics.insert(full_path);
            }
            "pcblib" => {
                documents.footprint_libraries.insert(full_path);
            }
            "schlib" => {
                documents.schematic_libraries.insert(full_path);
            }
            _ => {}
        }
    }
    documents
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus(relative: &str) -> PathBuf {
        PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data").join(relative)
    }

        #[test]
    fn altium_project_files() {
        let cases: &[(&str, fn())] = &[
            ("a_project_lists_its_schematics_and_its_board", || {
        let project = corpus("pcbnew/plugins/altium/eDP_adapter_dvt1_source/eDP_adapter_dvt1.PrjPcb");
        let documents = altium_project_documents(&project);
        let directory = project.parent().expect("the project has a folder");
        let expected: BTreeSet<String> = ["it6251_core.SchDoc", "power.SchDoc"].iter().map(|name| normalize(&directory.join(name)).display().to_string()).collect();
        assert_eq!(documents.schematics, expected);
        assert_eq!(documents.board, Some(normalize(&directory.join("eDP_adapter_dvt1.PcbDoc"))));
        assert!(documents.schematic_libraries.is_empty() && documents.footprint_libraries.is_empty());
    }),
            ("a_relative_document_path_with_backslashes_is_resolved_from_the_project_folder", || {
        let directory = crate::test_ref::scratch("prjpcb");
        let project = directory.join("A.PrjPcb");
        std::fs::write(&project, "[Document1]\r\nDocumentPath=sub\\..\\One.SCHDOC\r\n[Document2]\r\nDocumentPath=lib\\Parts.PcbLib\r\n[DocumentX]\r\nDocumentPath=Skip.SchDoc\r\n").expect("the project is written");
        let documents = altium_project_documents(&project);
        assert_eq!(documents.schematics, BTreeSet::from([normalize(&directory.join("One.SCHDOC")).display().to_string()]));
        assert_eq!(documents.footprint_libraries, BTreeSet::from([normalize(&directory.join("lib").join("Parts.PcbLib")).display().to_string()]));
        let _ = std::fs::remove_dir_all(&directory);
    }),
        ];
        crate::test_ref::run_cases(cases);
    }

}
