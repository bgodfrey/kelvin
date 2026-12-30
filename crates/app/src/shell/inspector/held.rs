use kelvin_engine::kiid::Kiid;
use kelvin_engine::core::Stamp;

use super::super::{State, View};

const KEPT_MAX: usize = 32;

#[derive(Clone, PartialEq, Eq)]
pub struct Scope {
    nonce: u64,
    view: View,
    sheet: Option<usize>,
    ids: Vec<Kiid>,
}

pub struct Kept {
    scope: Scope,
    pub name: String,
    pub text: String,
    original: String,
    stamp: Option<Stamp>,
    pub error: Option<String>,
    pub changed: bool,
}

#[derive(Default)]
pub struct Held {
    kept: Vec<Kept>,
    scope: Option<Scope>,
}

impl Held {
    pub fn pending(&self, name: &str) -> Option<&Kept> {
        let scope = self.scope.as_ref()?;
        self.kept.iter().find(|k| k.name == name && k.scope == *scope)
    }

    pub fn take(&mut self, scope: &Scope, name: &str) -> Option<Kept> {
        let at = self.kept.iter().position(|k| k.name == name && k.scope == *scope)?;
        Some(self.kept.remove(at))
    }

    pub fn forget(&mut self, scope: &Scope, name: &str) {
        self.kept.retain(|k| !(k.name == name && k.scope == *scope));
    }

    pub fn committed(&mut self, scope: &Scope, name: &str, text: &str) {
        self.kept.retain(|k| !(k.name == name && k.scope == *scope && k.text == text));
    }

    pub fn moved_on(&mut self, scope: &Scope, name: &str, current: &str, stamp: Stamp) -> bool {
        let Some(kept) = self.kept.iter_mut().find(|k| k.name == name && k.scope == *scope) else { return false };
        kept.changed = kept.original != current || (scope.ids.len() > 1 && kept.stamp.as_ref() != Some(&stamp));
        if kept.changed {
            kept.original = current.to_owned();
            kept.stamp = Some(stamp);
        }
        kept.changed
    }

    fn keep(&mut self, kept: Kept) {
        self.kept.retain(|k| !(k.name == kept.name && k.scope == kept.scope));
        self.kept.push(kept);
        if self.kept.len() > KEPT_MAX {
            self.kept.remove(0);
        }
    }

    fn outdated(&self, nonce: u64, view: View, sheet: Option<usize>) -> bool {
        !self.kept.is_empty() && self.scope.as_ref().is_none_or(|s| s.nonce != nonce || s.view != view || s.sheet != sheet)
    }
}

impl State {
    fn draft_sheet(&self) -> Option<usize> {
        self.sheets.as_ref().filter(|_| self.ui.view == View::Schematic).map(|sheets| sheets.current)
    }

    pub(in crate::shell) fn draft_scope(&self, ids: &[Kiid]) -> Scope {
        let mut ids = ids.to_vec();
        ids.sort();
        Scope { nonce: self.engine_nonce, view: self.ui.view, sheet: self.draft_sheet(), ids }
    }

    fn surface_drafts(&mut self) {
        let nonce = self.engine_nonce;
        self.ui.inspect_held.kept.retain(|k| k.scope.nonce == nonce);
        self.ui.inspect_held.scope = (!self.ui.inspect_held.kept.is_empty()).then(|| self.draft_scope(&self.inspected_selection()));
    }

    pub(in crate::shell) fn park_stale_draft(&mut self) -> bool {
        let Some(scope) = self.ui.inspect.scope.clone() else { return false };
        if scope == self.draft_scope(&self.inspected_selection()) {
            return false;
        }
        let mut draft = std::mem::take(&mut *self.ui.inspect);
        if let Some(name) = draft.row
            && draft.popup.is_none()
            && draft.field.text != draft.original
        {
            self.ui.inspect_held.keep(Kept { scope, name, text: std::mem::take(&mut draft.field.text), original: draft.original, stamp: draft.stamp, error: draft.error, changed: false });
        }
        self.surface_drafts();
        true
    }

    pub(in crate::shell) fn sync_inspector_drafts(&mut self) -> bool {
        let parked = self.park_stale_draft();
        if !parked {
            self.surface_drafts();
        }
        parked
    }

    pub(in crate::shell) fn follow_inspector_drafts(&mut self) -> bool {
        if self.ui.inspect_held.outdated(self.engine_nonce, self.ui.view, self.draft_sheet()) {
            self.surface_drafts();
            return true;
        }
        false
    }

    pub(in crate::shell) fn discard_held(&mut self, name: &str) -> bool {
        let Some(scope) = self.ui.inspect_held.scope.clone() else { return false };
        let had = self.ui.inspect_held.pending(name).is_some();
        self.ui.inspect_held.forget(&scope, name);
        if had {
            self.surface_drafts();
        }
        had
    }
}
