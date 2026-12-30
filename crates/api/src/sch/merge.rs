// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (rebaseStale) for an open commit:
// there the commit changes the live items, here its copies are merged with them when it ends.

use std::collections::BTreeSet;

use kelvin_engine::core::Engine;
use kelvin_engine::core::checks::top_names;
use kelvin_engine::core::design::Design;
use kelvin_engine::core::sch_typed::{SchEdit, SchematicDraft};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::screen::SchItem;

use super::backplane::Sheets;
use super::{SchHandler, edit};
use crate::editor::{MergedItem, Versions};
use crate::kiapi::common::ApiResponseStatus;
use crate::kiapi::common::commands as cmd;
use crate::proto_merge::three_way;
use crate::server::bad_request;

fn on(design: &Design, screen: usize, id: Kiid) -> Option<&SchItem> {
    design.schematic().screens.get(screen)?.screen.items.iter().find(|item| item.uuid() == id)
}

impl SchHandler {
    pub(super) fn merge_with_live(&mut self, engine: &Engine, connection: u64, client: &str) -> Result<Vec<MergedItem>, ApiResponseStatus> {
        let Some(draft) = self.commits.draft(connection, client) else { return Ok(Vec::new()) };
        let live = |screen: usize, id: Kiid| on(engine.design(), screen, id);
        let mut added = BTreeSet::new();
        let moved = draft.edits().iter().any(|edit| match edit {
            SchEdit::Add { item, .. } => {
                added.insert(item.uuid());
                false
            }
            SchEdit::Replace { screen, item, .. } => !added.contains(&item.uuid()) && live(*screen, item.uuid()) != draft.base(item.uuid()),
            SchEdit::Remove { screen, id } => !added.contains(id) && live(*screen, *id).is_none(),
        });
        if !moved {
            return Ok(Vec::new());
        }
        let names = top_names(engine);
        let (sheets, drafted) = (Sheets::of(engine.design(), names.clone()), Sheets::of(draft.design(), names.clone()));
        let (mut fresh, mut merged) = (SchematicDraft::new(engine), Vec::new());
        let (mut added, mut done) = (BTreeSet::new(), BTreeSet::new());
        for change in draft.edits() {
            let (screen, id, base) = match change {
                SchEdit::Add { item, .. } => {
                    added.insert(item.uuid());
                    (0, item.uuid(), None)
                }
                SchEdit::Replace { screen, item, .. } => (*screen, item.uuid(), draft.base(item.uuid())),
                SchEdit::Remove { screen, id } => (*screen, *id, None),
            };
            let now = if added.contains(&id) { None } else { live(screen, id) };
            let Some(base) = base.filter(|base| !added.contains(&id) && now != Some(base)) else {
                if added.contains(&id) || now.is_some() {
                    fresh.apply(change.clone()).map_err(|error| bad_request(error.to_string()))?;
                }
                continue;
            };
            if !done.insert(id) {
                continue;
            }
            let Some(now) = now else {
                merged.push(MergedItem { id, versions: None });
                continue;
            };
            let Some(staged) = on(draft.design(), screen, id) else { continue };
            let mut versions = None;
            for (sheet, _) in engine.design().schematic().hierarchy.iter().enumerate().filter(|(_, entry)| entry.screen == screen) {
                let (Some(old), Some(agent)) = (sheets.pack(base, sheet)?, drafted.pack(staged, sheet)?) else { continue };
                if versions.is_none() || old != agent {
                    versions = Some((sheet, old.clone(), agent.clone()));
                }
                if old != agent {
                    break;
                }
            }
            let Some((sheet, old, agent)) = versions else { continue };
            let Some(mine) = sheets.pack(now, sheet)? else { continue };
            let agent_wins = engine.coedit().log().person_changed_after(&[id], draft.since()).is_none();
            let Some(mut result) = three_way(&old, &mine, &agent, agent_wins) else { continue };
            let (status, _) = edit::create_or_update(&mut fresh, names.clone(), false, sheet, &[result.item])?.remove(0);
            if status.code() != cmd::ItemStatusCode::IscOk {
                return Err(bad_request(status.error_message));
            }
            if agent_wins {
                result.from_agent.append(&mut result.kept_from_person);
            }
            merged.push(MergedItem { id, versions: Some(Versions { base: old, agent, from_agent: result.from_agent, kept_from_person: result.kept_from_person }) });
        }
        self.commits.current(connection, client).schematic = Some(fresh);
        Ok(merged)
    }
}
