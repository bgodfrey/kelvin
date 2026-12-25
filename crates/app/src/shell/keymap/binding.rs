use rune::Keybind;

use super::{Action, Scope};

pub struct Binding {
    pub action: Action,
    pub id: &'static str,
    pub name: String,
    pub group: &'static str,
    pub scope: Scope,
    pub keys: Keybind,
}
