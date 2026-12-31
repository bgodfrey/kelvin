use std::collections::{HashMap, HashSet};

use kelvin_engine::action::{BoundAction, find_action};
use kelvin_engine::i18n::ABOUT_KELVIN;
use rune::KeyPlatform;

use super::{sets, Action, Area, Binding, Scope, Keymap, ROWS, Row, differs::{DIFFERENCES, lacks_kicad_key}, kicad_caps, kicad_chord};

impl Scope {
    pub fn applies(self, area: Area) -> bool {
        match self {
            Scope::Everywhere => true,
            Scope::Design => matches!(area, Area::Board | Area::Schematic),
            Scope::Board => area == Area::Board,
            Scope::BoardOrGerber => matches!(area, Area::Board | Area::Gerber),
            Scope::Schematic => matches!(area, Area::Schematic | Area::Symbol),
            Scope::Sheet => area == Area::Schematic,
            Scope::Symbol => area == Area::Symbol,
            Scope::Manager => area == Area::Manager,
            Scope::Gerber => area == Area::Gerber,
            Scope::DrawingSheet => area == Area::DrawingSheet,
            Scope::Viewer3d => area == Area::Viewer3d,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::shell) enum KeySource {
    Active,
    User,
    KiCad,
}

pub(in crate::shell) struct KeyHit {
    pub action: Action,
    pub source: KeySource,
}

pub(in crate::shell) struct Differing {
    pub id: &'static str,
    pub label: String,
    pub yours: Vec<String>,
    pub kicads: Vec<String>,
    pub reason: &'static str,
}

fn canon_chord(chord: &rune::Chord, platform: KeyPlatform) -> String {
    format!("{:?}+{:?}", chord.mods_on(platform), chord.key())
}

pub(in crate::shell) fn differing(keymap: &Keymap) -> Vec<Differing> {
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for binding in &keymap.binds {
        if !seen.insert(binding.id) {
            continue;
        }
        let platform = KeyPlatform::current();
        if !lacks_kicad_key(keymap, binding.id, platform) {
            continue;
        }
        let written = DIFFERENCES.iter().find(|(id, _)| platform == KeyPlatform::Mac && *id == binding.id);
        let reason = written.map_or("", |(_, reason)| *reason);
        rows.push(Differing { id: binding.id, label: binding.name.clone(), yours: keymap.caps(binding.action), kicads: kicad_caps(binding.id), reason });
    }
    rows
}

pub(super) fn shown_name(action: &kelvin_engine::action::Action) -> &'static str {
    if action.name == "common.SuiteControl.about" { ABOUT_KELVIN } else { action.get_friendly_name() }
}

pub(in crate::shell) fn action_named(id: &str) -> Option<Action> {
    let id = match id {
        "pcbnew.Control.zoneDisplayDisable" | "pcbnew.Control.zoneDisplayToggle" => "pcbnew.Control.zoneDisplayEnable",
        id => id,
    };
    ROWS.iter().find(|row| !id.is_empty() && row.1 == id).map(|row| row.0)
}

pub(in crate::shell) fn action_id(action: Action) -> Option<&'static str> {
    ROWS.iter().find(|row| row.0 == action && !row.1.is_empty()).map(|row| row.1)
}

pub fn pcb_action_named(id: &str) -> Option<Action> {
    let of_board = id.starts_with("pcbnew.") || id.starts_with("common.");
    of_board.then(|| action_named(id)).flatten()
}

pub(super) fn index(binds: &[Binding], bound: &[BoundAction<'static>]) -> HashMap<String, Vec<KeyHit>> {
    let platform = KeyPlatform::current();
    let mut by_chord: HashMap<String, Vec<KeyHit>> = HashMap::new();
    let add = |chord: rune::Chord, action: Action, source: KeySource, by_chord: &mut HashMap<String, Vec<KeyHit>>| {
        let hits = by_chord.entry(canon_chord(&chord, platform)).or_default();
        if !hits.iter().any(|hit| hit.action == action && hit.source == source) {
            hits.push(KeyHit { action, source });
        }
    };
    for binding in binds {
        for chord in binding.keys.chords_on(platform) {
            add(*chord, binding.action, KeySource::Active, &mut by_chord);
        }
    }
    let mut seen: HashSet<&'static str> = HashSet::new();
    for &Row(action, id, ..) in ROWS {
        if !id.is_empty() && seen.insert(id)
            && let Some(kicad_action) = find_action(id)
        {
            for code in [kicad_action.get_default_hot_key(), kicad_action.get_default_hot_key_alt()] {
                if let Some(spec) = kicad_chord(code)
                    && let Ok(chord) = spec.parse::<rune::Chord>()
                {
                    add(chord, action, KeySource::KiCad, &mut by_chord);
                }
            }
        }
    }
    for bound_action in bound {
        if let Some(action) = action_named(bound_action.action.name) {
            for code in [bound_action.hot_key, bound_action.hot_key_alt] {
                if let Some(spec) = kicad_chord(code)
                    && let Ok(chord) = spec.parse::<rune::Chord>()
                {
                    add(chord, action, KeySource::User, &mut by_chord);
                }
            }
        }
    }
    for hits in by_chord.values_mut() {
        hits.sort_by_key(|hit| hit.source);
        hits.dedup_by(|later, earlier| later.action == earlier.action);
    }
    by_chord
}

impl Keymap {
    pub fn binding(&self, action: Action) -> &Binding {
        self.binds.iter().find(|b| b.action == action).expect("every action has a row")
    }

    pub fn caps(&self, action: Action) -> Vec<String> {
        let platform = KeyPlatform::current();
        let binding = self.binding(action);
        binding.keys.chords_on(platform).first().map(|c| c.keycaps_on(platform)).or_else(|| binding.seq.first().map(|keys| vec![sets::label(*keys, platform)])).unwrap_or_default()
    }

    pub(in crate::shell) fn key_hits(&self, chord: &rune::Chord) -> &[KeyHit] {
        self.by_chord.get(&canon_chord(chord, KeyPlatform::current())).map_or(&[], Vec::as_slice)
    }
}
