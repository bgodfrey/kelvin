use rune::{Chord, Keybind};

use super::{Action, Scope};

pub struct Binding {
    pub action: Action,
    pub id: &'static str,
    pub name: String,
    pub group: &'static str,
    pub scope: Scope,
    pub keys: Keybind,
    pub seq: Vec<[Chord; 2]>,
}
