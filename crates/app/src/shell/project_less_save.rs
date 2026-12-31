use kelvin_engine::core::{CREATE_PROJECT_CALL, Call, Editor};

use super::State;
use super::confirm::{self, Dialog, Icon, Reply};

pub(super) fn save(s: &mut State) {
    super::dock::properties::reveal_refused(s);
    if !s.commit_title_text_to_leave() {
        return;
    }
    let editor = editor(s);
    s.once_back(move |s| {
        if s.title_draft.is_none() || s.commit_title_text_to_leave() {
            s.request_save(editor);
        }
    });
}

pub(super) fn editor(s: &State) -> Editor {
    if s.ui.view == super::View::Schematic || s.bom_shown() { Editor::Schematic } else { Editor::Board }
}

pub(super) fn drops_bus_aliases(s: &State) -> bool {
    s.engine.as_ref().is_some_and(|engine| !engine.save_drops_bus_aliases(Editor::Board).is_empty())
}

pub(super) fn save_then(s: &mut State, editor: Editor, save: impl FnOnce(&mut State) + 'static) {
    let lost = s.engine.as_ref().map(|engine| engine.save_drops_bus_aliases(editor)).unwrap_or_default();
    if lost.is_empty() {
        save(s);
        return;
    }
    let count = if lost.len() == 1 { "1 bus alias".to_string() } else { format!("{} bus aliases", lost.len()) };
    let message = format!("This schematic has no project file, and only a project file keeps bus aliases. Saving without one drops {count}: {}.", lost.join(", "));
    let dialog = Dialog::new("Save without a project file?", &message, move |s, answer| match answer.reply {
        Reply::Ok => {
            if create_project(s) {
                save(s);
            }
        }
        Reply::No => save(s),
        Reply::Yes | Reply::Cancel => {}
    })
    .icon(Icon::Warning)
    .buttons(&[(Reply::Ok, "Create project file"), (Reply::No, "Save without them"), (Reply::Cancel, "Cancel")], Some(Reply::Ok))
    .destructive(Reply::No);
    confirm::show(s, dialog);
}

fn create_project(s: &mut State) -> bool {
    let Some(engine) = s.engine.as_mut() else { return false };
    match engine.apply_batch(&[Call { command: CREATE_PROJECT_CALL.into(), args: serde_json::json!({}) }]) {
        Ok(_) => true,
        Err(error) => {
            confirm::display_save_error(s, &format!("The project file could not be created: {}", error.error));
            false
        }
    }
}
