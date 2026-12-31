// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/api/api_handler_editor.cpp (rebaseStale) for an open commit:
// there the commit changes the live items, here its copies are merged with them when it ends.

use std::collections::BTreeSet;

use kelvin_engine::core::Engine;
use kelvin_engine::core::checks::top_names;
use kelvin_engine::core::design::Design;
use kelvin_engine::core::sch_typed::{SchEdit, SchematicDraft};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::common::KiidPath;
use kelvin_engine::sch::screen::SchItem;
use prost_types::Any;

use super::backplane::Sheets;
use super::{SchHandler, edit, pack};
use crate::editor::{MergedItem, Versions};
use crate::kiapi::common::ApiResponseStatus;
use crate::kiapi::common::commands as cmd;
use crate::proto_merge::{Merged, three_way};
use crate::server::bad_request;

const OF_ONE_INSTANCE: [&str; 2] = ["reference_field", "unit"];

fn same_screen(from: &Design, screen: usize, to: &Design) -> Option<usize> {
    let file = &from.schematic().screens.get(screen)?.file;
    to.schematic().screens.iter().position(|entry| entry.file == *file)
}

fn on(design: &Design, screen: usize, id: Kiid) -> Option<&SchItem> {
    design.schematic().screens.get(screen)?.screen.items.iter().find(|item| item.uuid() == id)
}

fn sheet_path(engine: &Engine, sheet: usize) -> KiidPath {
    engine.design().schematic().hierarchy[sheet].path.clone()
}

impl SchHandler {
    pub(crate) fn follow_the_person(&mut self, engine: &Engine, connection: u64, client: &str) {
        let _ = self.merge_with_live(engine, connection, client, true);
    }

    pub(super) fn merge_with_live(&mut self, engine: &Engine, connection: u64, client: &str, renew: bool) -> Result<(), ApiResponseStatus> {
        let Some(draft) = self.commits.draft(connection, client) else { return Ok(()) };
        let live = |screen: usize, id: Kiid| on(engine.design(), same_screen(draft.design(), screen, engine.design())?, id);
        let shifted = draft.design().schematic().screens.iter().zip(&engine.design().schematic().screens).any(|(old, now)| old.file != now.file);
        let mut added = BTreeSet::new();
        let moved = draft.edits().iter().any(|edit| match edit {
            SchEdit::Add { item, .. } => {
                added.insert(item.uuid());
                false
            }
            SchEdit::Replace { screen, item, .. } => !added.contains(&item.uuid()) && live(*screen, item.uuid()) != draft.base(item.uuid()),
            SchEdit::Remove { screen, id } => !added.contains(id) && live(*screen, *id).is_none(),
        });
        if !moved && !shifted && !renew {
            return Ok(());
        }
        let names = top_names(engine);
        let (sheets, drafted) = (Sheets::of(engine.design(), names.clone()), Sheets::of(draft.design(), names.clone()));
        let (mut fresh, mut merged) = (SchematicDraft::new(engine), Vec::new());
        let (mut added, mut done) = (BTreeSet::new(), BTreeSet::new());
        for change in draft.edits() {
            let (screen, id, base) = match change {
                SchEdit::Add { screen, item, .. } => {
                    added.insert(item.uuid());
                    (*screen, item.uuid(), None)
                }
                SchEdit::Replace { screen, item, .. } => (*screen, item.uuid(), draft.base(item.uuid())),
                SchEdit::Remove { screen, id } => (*screen, *id, None),
            };
            let now = if added.contains(&id) { None } else { live(screen, id) };
            let Some(there) = same_screen(draft.design(), screen, fresh.design()) else {
                merged.push(MergedItem { id, versions: None });
                continue;
            };
            let Some(base) = base.filter(|base| !added.contains(&id) && now != Some(base)) else {
                if added.contains(&id) || now.is_some() {
                    fresh.apply(change.clone().on_screen(there)).map_err(|error| bad_request(error.to_string()))?;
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
            let mut versions = Vec::new();
            for (sheet, _) in engine.design().schematic().hierarchy.iter().enumerate().filter(|(_, entry)| entry.screen == there) {
                let Some(before) = draft.design().schematic().hierarchy.iter().position(|old| old.path == sheet_path(engine, sheet)) else { continue };
                let (Some(old), Some(agent)) = (drafted.pack(base, before)?, drafted.pack(staged, before)?) else { continue };
                versions.push((sheet, old, agent));
            }
            if versions.iter().any(|(_, old, agent)| old != agent) {
                versions.retain(|(_, old, agent)| old != agent);
            } else {
                versions.truncate(1);
            }
            if versions.is_empty() {
                merged.push(MergedItem { id, versions: None });
                continue;
            }
            let agent_wins = engine.coedit().log().person_changed_after(&[id], draft.since()).is_none();
            let (mut told, mut others): (Option<Versions>, Vec<Versions>) = (None, Vec::new());
            for (sheet, old, agent) in versions {
                let Some(mine) = sheets.pack(now, sheet)? else { continue };
                let Some(mut result) = three_way(&old, &mine, &agent, agent_wins) else { continue };
                let (status, _) = edit::create_or_update(&mut fresh, names.clone(), false, sheet, &[result.item])?.remove(0);
                if status.code() != cmd::ItemStatusCode::IscOk {
                    return Err(bad_request(status.error_message));
                }
                if agent_wins {
                    result.from_agent.append(&mut result.kept_from_person);
                }
                let here = Some(pack::sheet_path(&sheet_path(engine, sheet), String::new()));
                if told.as_ref().is_some_and(|told| !told.kept_from_person.is_empty()) && result.kept_from_person.iter().any(|field| OF_ONE_INSTANCE.contains(&field.split('.').next().unwrap_or_default())) {
                    let Merged { from_agent, kept_from_person, .. } = result;
                    others.push(Versions { sheet: here, base: old, agent, from_agent, kept_from_person });
                    continue;
                }
                let told = told.get_or_insert_with(|| Versions { sheet: None, base: Any::default(), agent: Any::default(), from_agent: Vec::new(), kept_from_person: Vec::new() });
                if told.kept_from_person.is_empty() {
                    (told.base, told.agent) = (old, agent);
                    told.sheet = here;
                }
                told.from_agent.extend(result.from_agent.into_iter().filter(|field| !told.from_agent.contains(field)).collect::<Vec<_>>());
                told.kept_from_person.extend(result.kept_from_person.into_iter().filter(|field| !told.kept_from_person.contains(field)).collect::<Vec<_>>());
            }
            merged.extend(told.into_iter().chain(others).map(|versions| MergedItem { id, versions: Some(versions) }));
        }
        let pending = self.commits.current(connection, client);
        pending.schematic = Some(fresh);
        pending.followed = engine.coedit().log().last();
        self.commits.note_merged(merged);
        Ok(())
    }
}
