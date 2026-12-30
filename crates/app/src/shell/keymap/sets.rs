use std::collections::HashMap;

use kelvin_engine::action::find_action;
use rune::{Chord, KeyEvent, KeyPlatform, Keybind, Tx};

use super::{Action, Area, Binding, Keymap, Preset, Scope, kicad_chord};

type Entry = (&'static str, Option<Scope>, &'static str);

const PLATFORMS: [KeyPlatform; 3] = [KeyPlatform::Windows, KeyPlatform::Mac, KeyPlatform::Linux];
const AREAS: [Area; 7] = [Area::Board, Area::Schematic, Area::Symbol, Area::Manager, Area::Gerber, Area::DrawingSheet, Area::Viewer3d];
const BOARD: Option<Scope> = Some(Scope::Board);

pub(super) const ALTIUM: &[Entry] = &[
    ("pcbnew.InteractiveRouter.SingleTrack", None, "p t; ctrl+w"),
    ("pcbnew.InteractiveRouter.PlaceVia", None, "p v; 2"),
    ("pcbnew.InteractiveDrawing.text", None, "p s"),
    ("eeschema.InteractiveDrawing.placeSymbol", None, "p p"),
    ("eeschema.InteractiveDrawingLineWireBus.drawWires", None, "p w; ctrl+w"),
    ("pcbnew.InteractiveMove.move", None, "m m"),
    ("eeschema.InteractiveMove.move", None, "m m"),
    ("common.Control.zoomFitScreen", None, "v d; ctrl+pagedown"),
    ("common.Control.zoomFitObjects", None, "v f"),
    ("common.Interactive.unselectAll", BOARD, "x a"),
    ("kelvin.Select.similar", None, "shift+f"),
    ("pcbnew.EditorControl.boardSetup", None, "d r"),
    ("eeschema.EditorControl.annotate", None, "t a"),
    ("common.SuiteControl.openPreferences", None, "t p; mod+comma"),
    ("eeschema.EditorControl.generateBOM", None, "r i"),
    ("common.Interactive.redo", None, "mod+y; mod+shift+z"),
    ("common.Interactive.measureTool", None, "ctrl+m"),
    ("common.Control.toggleUnits", None, "q"),
    ("common.Control.zoomIn", None, "pageup; mod+plus; mod+equal"),
    ("common.Control.zoomOut", None, "pagedown; mod+minus"),
    ("common.Control.zoomCenter", None, "home"),
    ("common.Control.zoomRedraw", None, "end"),
    ("common.Control.highContrastModeCycle", None, "shift+s"),
    ("pcbnew.Control.flipBoard", None, "ctrl+f"),
    ("pcbnew.Control.showLayersManager", None, "l"),
    ("common.Control.show3DViewer", None, "3; mod+alt+3"),
    ("eeschema.EditorControl.showPcbNew", None, "mod+2"),
    ("common.Control.editGrids", None, "ctrl+g"),
    ("common.Control.gridNext", None, "g"),
    ("common.Control.gridPrev", None, "shift+g"),
    ("common.Control.toggleGrid", None, "ctrl+shift+g"),
    ("common.Control.magneticSnapToggle", None, "shift+e"),
    ("pcbnew.EditorControl.clearHighlight", None, "shift+c"),
    ("eeschema.EditorControl.clearHighlight", None, "shift+c"),
    ("pcbnew.InteractiveSelection.SelectConnection", None, "ctrl+h"),
    ("common.Interactive.findAndReplace", None, "ctrl+h"),
    ("common.Control.showProperties", None, "f11"),
    ("kelvin.Shell.selectionFilter", None, "f12"),
    ("pcbnew.Control.netColorMode", None, "f5"),
    ("common.Interactive.pasteSpecial", None, "mod+shift+v"),
    ("eeschema.InteractiveEdit.rotateCCW", None, "space"),
    ("eeschema.InteractiveEdit.rotateCW", None, "shift+space"),
    ("pcbnew.InteractiveEdit.rotateCcw", None, "space"),
    ("pcbnew.InteractiveEdit.rotateCw", None, "shift+space"),
    ("pcbnew.InteractiveRouter.CycleRouterMode", None, "shift+r"),
    ("pcbnew.EditorControl.trackWidthInc", None, "shift+w"),
    ("pcbnew.EditorControl.viaSizeInc", None, "shift+v"),
    ("pcbnew.InteractiveRouter.Autoroute", None, "shift+a"),
];

pub(super) const EAGLE: &[Entry] = &[
    ("common.SuiteControl.help", None, "f1"),
    ("common.Control.zoomFitScreen", None, "alt+f2"),
    ("common.Control.zoomRedraw", None, "f2"),
    ("common.Control.zoomIn", None, "f3"),
    ("common.Control.zoomOut", None, "f4"),
    ("common.Control.zoomCenter", None, "f5"),
    ("common.Control.toggleGrid", None, "f6"),
    ("pcbnew.InteractiveMove.move", None, "f7"),
    ("eeschema.InteractiveMove.move", None, "f7"),
    ("pcbnew.InteractiveRouter.BreakTrack", None, "f8"),
    ("common.Interactive.undo", None, "f9; alt+backspace"),
    ("common.Interactive.redo", None, "f10; shift+alt+backspace"),
];

pub(super) fn entries(preset: Preset) -> &'static [Entry] {
    match preset {
        Preset::Altium => ALTIUM,
        Preset::Eagle => EAGLE,
        Preset::Kelvin | Preset::KiCad => &[],
    }
}

fn parse(spec: &str) -> (Vec<Chord>, Vec<[Chord; 2]>) {
    let chord = |text: &str| text.parse::<Chord>().expect("a built-in key parses");
    let (mut single, mut double) = (Vec::new(), Vec::new());
    for keys in spec.split(';') {
        match keys.split_whitespace().collect::<Vec<_>>()[..] {
            [first] => single.push(chord(first)),
            [first, second] => double.push([chord(first), chord(second)]),
            _ => unreachable!("a built-in shortcut has one or two keys"),
        }
    }
    (single, double)
}

pub(super) fn label([first, second]: [Chord; 2], platform: KeyPlatform) -> String {
    format!("{}, {}", first.label_on(platform), second.label_on(platform))
}

pub(super) fn overlap(a: Scope, b: Scope) -> bool {
    AREAS.iter().any(|area| a.applies(*area) && b.applies(*area))
}

pub(super) fn apply(preset: Preset, mut binds: Vec<Binding>, user: Option<&HashMap<&'static str, (i32, i32)>>) -> Vec<Binding> {
    let set = entries(preset);
    if set.is_empty() {
        return binds;
    }
    let mut ranks = vec![0u8; binds.len()];
    for &(id, scope, spec) in set {
        let (single, double) = parse(spec);
        let keys = Keybind::from(&single[..]);
        match scope {
            None => {
                for (at, binding) in binds.iter_mut().enumerate().filter(|(_, binding)| binding.id == id) {
                    binding.keys = keys.clone();
                    binding.seq = double.clone();
                    ranks[at] = 1;
                }
            }
            Some(scope) => {
                let base = binds.iter().find(|binding| binding.id == id).expect("a set names a command Kelvin has");
                binds.push(Binding { action: base.action, id: base.id, name: base.name.clone(), group: base.group, scope, keys, seq: double });
                ranks.push(1);
            }
        }
    }
    if let Some(user) = user {
        for (at, binding) in binds.iter_mut().enumerate() {
            let Some(&(primary, alternate)) = user.get(binding.id) else { continue };
            if matches!(binding.action, Action::Nudge(..) | Action::EditValues) {
                if primary != 0 || alternate != 0 {
                    ranks[at] = 2;
                }
                continue;
            }
            let Some(action) = find_action(binding.id) else { continue };
            if primary == action.get_default_hot_key() && alternate == action.get_default_hot_key_alt() {
                continue;
            }
            let chords: Vec<Chord> = [primary, alternate].into_iter().filter_map(kicad_chord).filter_map(|spec| spec.parse().ok()).collect();
            binding.keys = Keybind::from(&chords[..]);
            binding.seq.clear();
            ranks[at] = 2;
        }
    }
    take_over(&mut binds, &ranks);
    binds
}

fn take_over(binds: &mut [Binding], ranks: &[u8]) {
    let claims: Vec<(u8, Action, Scope, Keybind, Vec<[Chord; 2]>)> =
        binds.iter().zip(ranks).filter(|(_, rank)| **rank > 0).map(|(binding, &rank)| (rank, binding.action, binding.scope, binding.keys.clone(), binding.seq.clone())).collect();
    for (binding, &rank) in binds.iter_mut().zip(ranks) {
        let above = || claims.iter().filter(|(by, action, scope, ..)| *by > rank && *action != binding.action && overlap(*scope, binding.scope));
        let mut kept: HashMap<usize, Vec<Chord>> = HashMap::new();
        for (slot, platform) in PLATFORMS.into_iter().enumerate() {
            let chords = binding.keys.chords_on(platform).iter().copied().filter(|chord| {
                !above().any(|(_, _, scope, keys, seq)| {
                    let same = (*scope == Scope::Everywhere || binding.scope != Scope::Everywhere) && keys.chords_on(platform).iter().any(|other| other.same_keys(chord, platform));
                    same || seq.iter().any(|[first, _]| first.same_keys(chord, platform))
                })
            });
            kept.insert(slot, chords.collect());
        }
        let platform = KeyPlatform::current();
        let seq = binding
            .seq
            .iter()
            .copied()
            .filter(|[first, _]| !above().any(|(_, _, _, keys, _)| keys.chords_on(platform).iter().any(|chord| chord.same_keys(first, platform))))
            .collect();
        binding.seq = seq;
        binding.keys = Keybind::from(&kept[&0][..]).on_chords(KeyPlatform::Mac, &kept[&1]).on_chords(KeyPlatform::Linux, &kept[&2]);
    }
}

impl Keymap {
    #[cfg(test)]
    pub fn set_ids(&self) -> Vec<&'static str> {
        entries(self.preset).iter().map(|&(id, ..)| id).collect()
    }

    pub fn starts_sequence(&self, ev: &KeyEvent, tx: &Tx, area: Area) -> Option<Chord> {
        self.binds.iter().filter(|b| b.scope.applies(area)).flat_map(|b| &b.seq).map(|[first, _]| *first).find(|first| first.matches_tx(ev, tx))
    }

    pub fn after(&self, first: Chord, area: Area) -> impl Iterator<Item = (Chord, &Binding)> {
        self.binds.iter().filter(move |b| b.scope.applies(area)).flat_map(move |b| b.seq.iter().filter(move |keys| keys[0] == first).map(move |keys| (keys[1], b)))
    }
}
