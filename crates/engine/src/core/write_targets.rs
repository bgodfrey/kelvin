use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::design_block::FileOp;

use super::commit::Picker;
use super::design::{Design, DocId};
use super::{BatchError, Call, Diff, Engine, typed_items};

type Staged<R> = (Diff, R, Vec<PathBuf>);

fn file_of(design: &Design, doc: DocId) -> Option<PathBuf> {
    let file = match doc {
        DocId::Footprint(index) => {
            let entry = &design.library_footprints[index];
            (entry.target.in_library && !entry.target.dir.as_os_str().is_empty()).then(|| entry.file())?
        }
        DocId::SymbolLib(index) => design.libraries[index].file.clone(),
        _ => design.file(doc).to_path_buf(),
    };
    (!file.as_os_str().is_empty()).then_some(file)
}

impl Engine {
    pub(super) fn design_files(&self) -> BTreeSet<PathBuf> {
        let mut documents = self.design.documents();
        documents.retain(|doc| matches!(doc, DocId::Screen(_) | DocId::Board | DocId::DrawingSheet));
        documents.into_iter().filter_map(|doc| file_of(&self.design, doc)).collect()
    }

    pub(super) fn write_targets(&self, pickers: &[Picker], design_files: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
        let only_loaded = |picker: &Picker| matches!(picker, Picker::New { doc: DocId::Footprint(index), .. } if self.design.library_footprints[*index].on_disk.is_some());
        let mut targets: BTreeSet<PathBuf> = pickers
            .iter()
            .filter(|picker| !only_loaded(picker))
            .filter_map(Picker::doc)
            .filter_map(|doc| file_of(&self.design, doc).filter(|file| matches!(doc, DocId::Footprint(_) | DocId::SymbolLib(_)) || !design_files.contains(file)))
            .collect();
        if pickers.iter().any(|picker| matches!(picker, Picker::Distances { .. })) {
            targets.extend(super::distances::path(&self.design));
        }
        targets.into_iter().collect()
    }

    pub fn preview_batch_staged<R>(&mut self, calls: &[Call], look: impl FnOnce(&Design, &Diff) -> R) -> Result<Staged<R>, BatchError> {
        let design_files = self.design_files();
        let (pickers, _, files) = self.run(calls, typed_items::Typed::default())?;
        let mut targets = self.write_targets(&pickers, &design_files);
        targets.extend(files.iter().flat_map(FileOp::targets).cloned());
        let diff = self.diff(&pickers);
        let seen = look(&self.design, &diff);
        self.put_back(pickers);
        Ok((diff, seen, targets))
    }
}
