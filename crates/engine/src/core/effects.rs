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
