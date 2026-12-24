#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    StagesFiles,
    ExportsCsv,
    ExportsSymbolFile,
    ExportsSheetCopy,
    ExportsPictures,
    DownloadsPart,
    SearchesParts,
    ContactsLibraryServer,
    CopiesModelFiles,
    RunsSimulator,
    RunsGit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadScope {
    Board,
    Schematic,
    Both,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileArg {
    Path,
    TextPath,
    Reads,
    Target,
    Worksheet,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    const MARKS: [&str; 12] = ["fs::write(", "atomic_file::write", "fs::copy(", "fs::rename(", "File::create(", "fs::create_dir", "fs::remove_", ".stage_files(", "Command::new(", "Fetcher::", ".symbol_library(", "load_all(LibraryKind"];

    const SITES: &str = "board_project.rs 3, board_save_as.rs 4, commit.rs 1, design/libraries.rs 6, design_block.rs 5, footprint_edit/embedded.rs 1, \
        footprint_edit/libraries.rs 2, library.rs 2, parts_library.rs 3, pcb_embedded.rs 1, pcb_footprint_embedded.rs 1, pcb_route_auto/draft.rs 2, pcb_table_cells.rs 1, \
        project_import.rs 2, project_import_board.rs 10, project_import_libs.rs 1, save.rs 8, sch_create.rs 1, sch_embedded.rs 1, sch_import.rs 2, \
        sch_project.rs 3, sch_remap.rs 2, sch_rescue.rs 1, sch_rescue_legacy.rs 1, sch_save_as.rs 4, sch_sheet.rs 1, sch_table_cells.rs 1, \
        symbol_edit.rs 1, symbol_edit/embedded.rs 1, symbol_edit/files.rs 4, symbol_edit/libraries.rs 1, symbol_edit/links.rs 2";

    fn count(root: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_none_or(|name| name != "tests") {
                    count(root, &path, found);
                }
                continue;
            }
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            if path.extension().is_none_or(|extension| extension != "rs") || stem == "tests" || stem.ends_with("_tests") || stem == "effects" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            let own = text.split_once("#[cfg(test)]\nmod ").map_or(text.as_str(), |(own, rest)| if rest.lines().next().is_some_and(|line| line.ends_with('{')) { own } else { &text });
            let sites: usize = MARKS.iter().map(|mark| own.matches(mark).count()).sum();
            if sites > 0 {
                found.push(format!("{} {sites}", path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")));
            }
        }
    }

    #[test]
    fn a_new_place_that_writes_starts_or_downloads_in_core_is_noticed() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
        let mut found = Vec::new();
        count(&root, &root, &mut found);
        found.sort();
        let mut expected: Vec<&str> = SITES.split(", ").collect();
        expected.sort();
        assert_eq!(found, expected, "a command or query that writes a file, starts a program or reaches the network declares an Effect (core/effects.rs); declare it, then update SITES");
    }
}
