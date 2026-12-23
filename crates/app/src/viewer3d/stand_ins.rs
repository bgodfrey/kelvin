use std::path::Path;

use kelvin_engine::core::Stamp;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_render::model3d::synth::{self, StandIn};

use crate::shell::State;
use crate::shell::model::StandInNote;
use super::models_panel::ModelsPanel;

pub(super) struct PanelStandIn {
    key: (Vec<Model3d>, Vec<Option<String>>),
    pub(super) found: Option<(&'static str, bool)>,
}

pub(super) fn apply(adapter: &mut BoardAdapter, cache: &mut ModelCache) -> std::io::Result<Vec<StandIn>> {
    let (display, made) = synth::with_stand_ins(&adapter.board, cache)?;
    adapter.board = std::sync::Arc::new(display);
    Ok(made)
}

pub(super) fn summary(stand_ins: &[&StandIn], missing: &[(String, String)]) -> Option<(String, Vec<String>)> {
    let tried = |reference: &str| missing.iter().find(|(owner, _)| owner == reference).map(|(_, path)| path.as_str());
    let mut lines: Vec<String> = stand_ins
        .iter()
        .map(|part| {
            let height = if part.height_estimated { ", estimated height" } else { "" };
            let lost = tried(&part.reference).map(|path| format!(", not found: {path}")).unwrap_or_default();
            format!("{}: synthesized {}{height}{lost}", part.reference, part.package.label())
        })
        .collect();
    let lost: Vec<String> = missing.iter().filter(|(owner, _)| !stand_ins.iter().any(|part| part.reference == *owner)).map(|(owner, path)| format!("{owner}: {path}")).collect();
    let synthesized = match stand_ins.len() {
        0 => None,
        1 => Some("1 synthesized 3D part".to_owned()),
        count => Some(format!("{count} synthesized 3D parts")),
    };
    let not_found = match lost.len() {
        0 => None,
        1 => Some("1 3D model not found".to_owned()),
        count => Some(format!("{count} 3D models not found")),
    };
    lines.extend(lost);
    let title = [synthesized, not_found].into_iter().flatten().collect::<Vec<_>>().join(", ");
    (!title.is_empty()).then_some((title, lines))
}

impl State {
    pub fn toggle_synthesized_marks(&mut self) {
        self.viewer3d.mark_synthesized = !self.viewer3d.mark_synthesized;
    }

    pub(super) fn refresh_panel_stand_in(&mut self) {
        let Some(panel) = self.viewer3d.models_panel.as_deref() else { return };
        let Some(models) = panel.models() else { return };
        let lost: Vec<Option<String>> = models.iter().map(|model| self.model_not_found(&model.filename)).collect();
        let key = (models, lost);
        if panel.stand_in.as_ref().is_some_and(|known| known.key == key) {
            return;
        }
        let found = self.find_panel_stand_in(panel, &key.0);
        if let Some(panel) = self.viewer3d.models_panel.as_deref_mut() {
            panel.stand_in = Some(PanelStandIn { key, found });
        }
    }

    fn find_panel_stand_in(&self, panel: &ModelsPanel, models: &[Model3d]) -> Option<(&'static str, bool)> {
        let engine = self.engine.as_ref()?;
        let (path, board) = match &panel.document {
            Some(_) => (None, self.footprint_editor.board.as_ref()?),
            None => engine.design().board.as_ref().map(|(path, board)| (path.parent(), &**board))?,
        };
        let found = match &panel.document {
            Some(_) => board.footprints.first(),
            None => board.footprints.iter().find(|footprint| footprint.uuid == panel.footprint),
        };
        let mut footprint = Footprint::clone(found?);
        footprint.models = models.to_vec();
        let cache = self.model_resolution(path.unwrap_or(Path::new("")));
        synth::unresolved(board, &footprint, &cache?).map(|part| (part.package.label(), part.height_estimated))
    }

    fn model_resolution(&self, board_dir: &Path) -> Option<ModelCache> {
        let engine = self.engine.as_ref()?;
        Some(ModelCache::new(engine.project.as_ref(), board_dir).with_installed_libraries())
    }

    pub(crate) fn start_stand_in_note(&self, id: Kiid) {
        let found = self.engine.as_ref().and_then(|engine| {
            let (path, board) = engine.design().board.as_ref()?;
            Some((engine.stamp(), path.parent().unwrap_or(Path::new("")).to_path_buf(), board.clone(), engine.project.clone()))
        });
        let Some((of, directory, board, project)) = found else { return };
        let (send, result) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-stand-in", move || {
            let _ = send.send(stand_in_found(&board, &directory, project.as_ref(), id));
            if let Some(waker) = waker {
                waker();
            }
        });
        NOTE.with(|pending| *pending.borrow_mut() = Some((of, id, result)));
    }

    pub(crate) fn poll_stand_in_note(&mut self) -> bool {
        let Some(now) = self.engine.as_ref().map(|engine| engine.stamp()) else { return false };
        let received = NOTE.with(|pending| {
            let mut pending = pending.borrow_mut();
            let (of, id, result) = pending.as_ref()?;
            match result.try_recv() {
                Ok(found) => {
                    let asked_here = *of == now;
                    let id = *id;
                    *pending = None;
                    asked_here.then_some((id, found))
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    *pending = None;
                    None
                }
            }
        });
        let Some((id, found)) = received else { return false };
        let in_view = self.viewer3d.shown_parts().synthesized();
        let current = self.shown_selection();
        let Some(selection) = self.doc.selection.as_mut().filter(|_| current == [id]) else { return false };
        selection.stand_in = found.map(|(package, height_estimated, tried)| StandInNote { package, height_estimated, in_view, tried });
        selection.stand_in.is_some()
    }
}

thread_local! {
    static NOTE: std::cell::RefCell<Option<(Stamp, Kiid, std::sync::mpsc::Receiver<Option<(&'static str, bool, Option<String>)>>)>> = const { std::cell::RefCell::new(None) };
}

fn stand_in_found(board: &kelvin_engine::pcb::board::Board, directory: &Path, project: Option<&kelvin_engine::project::Project>, id: Kiid) -> Option<(&'static str, bool, Option<String>)> {
    let footprint = board.footprints.iter().find(|footprint| footprint.uuid == id)?;
    let cache = ModelCache::new(project, directory).with_installed_libraries();
    let part = synth::unresolved(board, footprint, &cache)?;
    let base_path = cache.footprint_library_path(footprint);
    let tried = footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()).find_map(|model| cache.not_found(&model.filename, &base_path));
    Some((part.package.label(), part.height_estimated, tried))
}
