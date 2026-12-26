use rune::{Chord, KeyPlatform};

use super::super::State;
use super::super::keymap::differs::lacks_kicad_key;
use super::super::keymap::{Action, KeyHit, KeySource, Preset, kicad_caps};
use super::{Hit, Runnable, Target, menubar, with_reason};

const KICAD_WORDS: [(&str, Action); 71] = [
    ("Eeschema", Action::ViewSchematic),
    ("Schematic Editor", Action::ViewSchematic),
    ("Pcbnew", Action::ViewBoard),
    ("PCB Editor", Action::ViewBoard),
    ("CvPcb", Action::AssignFootprints),
    ("Assign Footprints", Action::AssignFootprints),
    ("Footprint Editor", Action::FootprintEditor),
    ("Symbol Editor", Action::SymbolEditor),
    ("Gerber Viewer", Action::ViewGerber),
    ("Gerbview", Action::ViewGerber),
    ("3D Viewer", Action::View3d),
    ("Project Manager", Action::ProjectManager),
    ("Design Rules Checker", Action::RunDrc),
    ("DRC", Action::RunDrc),
    ("Electrical Rules Checker", Action::RunErc),
    ("ERC", Action::RunErc),
    ("Update PCB from Schematic", Action::UpdatePcbFromSchematic),
    ("Fill All Zones", Action::Command("pcbnew.ZoneFiller.zoneFillAll")),
    ("Unfill All Zones", Action::Command("pcbnew.ZoneFiller.zoneUnfillAll")),
    ("Board Setup", Action::BoardSetup),
    ("Design Rules", Action::BoardSetup),
    ("Net Classes", Action::BoardSetup),
    ("Board Stackup", Action::BoardSetup),
    ("Plot", Action::Plot),
    ("Generate Drill Files", Action::GenerateDrill),
    ("Position File", Action::GeneratePosition),
    ("Footprint Position File", Action::GeneratePosition),
    ("Render Image", Action::V3dExportImage),
    ("Export STEP", Action::ExportStep),
    ("Annotate", Action::Annotate),
    ("Update Schematic from PCB", Action::UpdateSchematicFromPcb),
    ("Bill of Materials", Action::GenerateBom),
    ("Netlist", Action::ExportNetlist),
    ("Symbol Fields Table", Action::SymbolFieldsTable),
    ("Schematic Setup", Action::SchematicSetup),
    ("Symbol Library Manager", Action::ManageSymbolLibraries),
    ("Manage Symbol Libraries", Action::ManageSymbolLibraries),
    ("Manage Footprint Libraries", Action::ManageFootprintLibraries),
    ("Configure Paths", Action::ConfigurePaths),
    ("Add Symbol", Action::PlaceSymbol),
    ("Rotate", Action::Rotate),
    ("Gerber", Action::Plot),
    ("Gerbers", Action::Plot),
    ("Excellon", Action::GenerateDrill),
    ("Pick and Place", Action::GeneratePosition),
    ("Centroid", Action::GeneratePosition),
    ("CPL", Action::GeneratePosition),
    ("Clear Fills", Action::Command("pcbnew.ZoneFiller.zoneUnfillAll")),
    ("Copper Pour", Action::DrawZone),
    ("Trace", Action::RouteSingleTrack),
    ("Footprint Assignment", Action::AssignFootprints),
    ("Annotation", Action::Annotate),
    ("Forward Annotate", Action::UpdatePcbFromSchematic),
    ("Import Netlist", Action::UpdatePcbFromSchematic),
    ("Back Annotate", Action::UpdateSchematicFromPcb),
    ("Layout", Action::ViewBoard),
    ("Library Tables", Action::ManageSymbolLibraries),
    ("Shortcuts", Action::Hotkeys),
    ("Keyboard Shortcuts", Action::Hotkeys),
    ("Settings", Action::OpenPreferences),
    ("Options", Action::OpenPreferences),
    ("Layers", Action::ToggleLayers),
    ("Layer Manager", Action::ToggleLayers),
    ("Run DRC", Action::RunDrc),
    ("DRC Dialog", Action::RunDrc),
    ("Run ERC", Action::RunErc),
    ("ERC Dialog", Action::RunErc),
    ("Ruler", Action::Measure),
    ("Net Highlight", Action::HighlightNet),
    ("PCB Calculator", Action::ShowCalculator),
    ("Model", Action::View3d),
];

const EAGLE_WORDS: [(&str, Action); 13] = [
    ("ADD", Action::PlaceSymbol),
    ("ADD", Action::PlaceFootprint),
    ("ROUTE", Action::RouteSingleTrack),
    ("RIPUP", Action::Command("pcbnew.InteractiveSelection.unrouteSegment")),
    ("RATSNEST", Action::Command("pcbnew.ZoneFiller.zoneFillAll")),
    ("WIRE", Action::DrawWires),
    ("NET", Action::DrawWires),
    ("SHOW", Action::HighlightNet),
    ("INFO", Action::Properties),
    ("SPLIT", Action::BreakTrack),
    ("POLYGON", Action::DrawZone),
    ("AUTO", Action::RouteAutoroute),
    ("MIRROR", Action::MirrorH),
];

struct TypedKey {
    chord: Chord,
    forced: bool,
}

pub(super) struct Keyed {
    forced: bool,
    hits: Vec<Hit>,
}

fn typed_key(query: &str) -> Option<TypedKey> {
    let (marked, text) = query.strip_prefix('?').map_or((false, query), |rest| (true, rest));
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let single = text.chars().count() == 1 && text.chars().next().is_some_and(|c| c.is_alphanumeric());
    let mut norm = String::new();
    for c in text.chars() {
        match c {
            '\u{2318}' => norm.push_str("mod+"),
            '\u{2303}' => norm.push_str("ctrl+"),
            '\u{2325}' => norm.push_str("alt+"),
            '\u{21e7}' => norm.push_str("shift+"),
            _ => norm.push(c),
        }
    }
    let norm = norm
        .split('+')
        .map(|part| {
            let part = part.trim().to_lowercase();
            match part.as_str() {
                "cmd" | "command" | "meta" => "mod".to_owned(),
                _ => part,
            }
        })
        .collect::<Vec<_>>()
        .join("+");
    let chord: Chord = norm.parse().ok()?;
    let forced = marked || norm.contains('+');
    (forced || single).then_some(TypedKey { chord, forced })
}

pub(super) fn key_note(s: &State, action: Action) -> Option<String> {
    if s.keymap.preset != Preset::Kelvin {
        return None;
    }
    let id = s.keymap.binding(action).id;
    let kicads = kicad_caps(id);
    (!kicads.is_empty() && lacks_kicad_key(&s.keymap, id, KeyPlatform::current())).then(|| format!("KiCad: {}", kicads.join("+")))
}

pub(super) fn command_meta(s: &State, action: Action, fallback: &str) -> String {
    let Some(mut meta) = menubar::path_of(s, action) else { return fallback.to_owned() };
    if let Some(note) = key_note(s, action) {
        meta.push_str(" · ");
        meta.push_str(&note);
    }
    meta
}

fn key_hit(s: &State, runnable: &Runnable, hit: &KeyHit, chord: &Chord, score: i32) -> Hit {
    let label = chord.label_on(KeyPlatform::current());
    let mut meta = match hit.source {
        KeySource::Active => format!("Key {label}"),
        KeySource::User => format!("Your key {label}"),
        KeySource::KiCad => format!("KiCad key {label}"),
    };
    if let Target::Command(action) = runnable.target
        && let Some(path) = menubar::path_of(s, action)
    {
        meta.push_str(" · ");
        meta.push_str(&path);
    }
    with_reason(s, Hit { target: runnable.target.clone(), label: runnable.label.clone(), matched: Vec::new(), meta, score, disabled: None })
}

pub(super) fn words_of(target: &Target) -> impl Iterator<Item = &'static str> {
    KICAD_WORDS.iter().chain(&EAGLE_WORDS).filter(move |(_, action)| *target == Target::Command(*action)).map(|(word, _)| *word)
}

pub(super) fn keyed(s: &State, query: &str, all: &[Runnable]) -> Option<Keyed> {
    let typed = typed_key(query)?;
    let base = if typed.forced { 5_000 } else { -100 };
    let hits = s
        .keymap
        .key_hits(&typed.chord)
        .iter()
        .filter_map(|hit| all.iter().find(|r| r.target == Target::Command(hit.action)).map(|r| (r, hit)))
        .enumerate()
        .map(|(at, (runnable, hit))| key_hit(s, runnable, hit, &typed.chord, base - at as i32))
        .collect();
    Some(Keyed { forced: typed.forced, hits })
}

pub(super) fn merged(keyed: Option<Keyed>, name_hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    let Some(keyed) = keyed else { return name_hits };
    let (first, second) = if keyed.forced {
        (keyed.hits, name_hits)
    } else {
        (name_hits, keyed.hits.into_iter().take(4).collect())
    };
    let mut hits: Vec<Hit> = Vec::new();
    for hit in first.into_iter().chain(second) {
        if !hits.iter().any(|held| held.target == hit.target) {
            hits.push(hit);
        }
    }
    if keyed.forced {
        hits.truncate(limit);
    }
    hits
}
