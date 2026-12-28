use kelvin_engine::pcb::footprint::Footprint;
use rune::{El, col, el, text};

use crate::shell::chrome::{Weight, button_caps};
use crate::shell::feedback::Kind;
use crate::shell::keymap::Action;
use crate::shell::stage::slot;
use crate::shell::{FOOTPRINT, State, View};
use crate::theme::{space, text as ty};

impl State {
    pub fn toggle_footprint_3d(&mut self) {
        if self.footprint_editor.open.is_none() {
            self.say(Kind::Refusal { near: None }, "3D view", "Open a footprint first.");
            return;
        }
        if !self.commit_footprint_text() {
            return;
        }
        self.footprint_editor.show_3d = !self.footprint_editor.show_3d;
        if self.footprint_editor.show_3d {
            crate::shell::tools::end_active(self);
        }
        self.refresh_footprint_editor_3d();
    }

    pub(crate) fn footprint_3d_shown(&self) -> bool {
        self.ui.view == View::Footprint && self.footprint_editor.show_3d && self.viewer3d.models_panel.is_none()
    }

    fn preview_borrowed(&self) -> bool {
        self.footprint_viewer.as_ref().is_some_and(|viewer| viewer.tab3d)
            || self.chooser.as_ref().is_some_and(|chooser| chooser.footprints && chooser.tab3d)
            || self.assign.as_ref().is_some_and(|assign| assign.tab3d)
    }

    pub(crate) fn refresh_footprint_editor_3d(&mut self) {
        if !self.footprint_3d_shown() || self.preview_borrowed() {
            return;
        }
        let Some(key) = preview_key(self) else { return };
        if self.viewer3d.preview.lib_id == key {
            return;
        }
        let footprint = self.footprint_editor.board.as_ref().and_then(|board| board.footprints.first()).map(|footprint| Ok(Footprint::clone(footprint)));
        self.start_preview(&key, footprint);
    }
}

fn preview_key(s: &State) -> Option<String> {
    Some(format!("editor:{}:{:?}", s.footprint_editor.open.as_deref()?, s.engine.as_ref()?.stamp()))
}

fn model_view(s: &State) -> El {
    let c = &s.theme.c;
    let preview = &s.viewer3d.preview;
    let shows = preview.built.is_some() && preview_key(s).is_some_and(|key| preview.lib_id == key);
    let note = (!shows).then(|| {
        let words = preview.failed.clone().unwrap_or_else(|| "Building the 3D view".to_owned());
        text(words).font(ty::LABEL).color(c.ink_muted).wrap()
    });
    col().key("fp-3d").w_full().h_full().items_center().justify_center().fill(c.well).children(note).children(shows.then(crate::shell::footprint_3d_slot))
}

pub(super) fn stage(s: &State) -> El {
    let c = &s.theme.c;
    let shown = s.footprint_editor.show_3d;
    let content = if shown { model_view(s) } else { slot(s, FOOTPRINT) };
    let label = if shown { "2D" } else { "3D" };
    let switch = button_caps(&s.theme.kit, c, "fp-3d-switch", label, s.keymap.caps(Action::View3d), Weight::Secondary).on_press(State::toggle_footprint_3d);
    el().key("fp-stage").w_full().h_full().child(content).child(el().pin(None, Some(space::ROW_PAD), Some(space::ROW_PAD), None).child(switch))
}
