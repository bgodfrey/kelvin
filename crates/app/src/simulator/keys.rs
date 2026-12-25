use rune::{Chord, KeyEvent, Tx};

use crate::shell::State;

pub(crate) const SIMULATOR_KEYS: &[(&str, &str, &str)] = &[
    ("eeschema.Simulation.runSimulation", "Run Simulation", "r"),
    ("eeschema.Simulation.openWorkbook", "Open Workbook", "mod+o"),
    ("eeschema.Simulation.newAnalysisTab", "New Analysis Tab", "mod+n"),
    ("eeschema.Simulation.saveWorkbook", "Save Workbook", "mod+s"),
    ("eeschema.Simulation.saveWorkbookAs", "Save Workbook As", "mod+shift+s"),
];

fn text_field(focused: Option<&str>) -> bool {
    focused.is_some_and(|key| {
        key.starts_with("sim-")
            && (key.contains("input") || key.contains("command") || key.contains("digits") || key.contains("path") || key.contains("tuner-") || key.contains("analysis"))
    })
}

pub(super) fn shortcut(ev: &KeyEvent, focused_text: bool) -> Option<&'static str> {
    SIMULATOR_KEYS
        .iter()
        .find(|(id, _, spec)| !(*id == "eeschema.Simulation.runSimulation" && focused_text) && spec.parse::<Chord>().map_or(false, |chord| chord.matches(ev)))
        .map(|(id, _, _)| *id)
}

pub(super) fn keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.simulator.as_ref().is_none_or(|simulator| simulator.analysis.is_some() || simulator.format_form.is_some()) {
        return false;
    }
    let Some(id) = shortcut(ev, text_field(tx.focused())) else { return false };
    match id {
        "eeschema.Simulation.runSimulation" => s.simulator_run(),
        "eeschema.Simulation.openWorkbook" => s.simulator_open_workbook(),
        "eeschema.Simulation.newAnalysisTab" => s.simulator_analysis_open(true),
        "eeschema.Simulation.saveWorkbook" => s.simulator_save_workbook(),
        _ => {
            if let Some(simulator) = s.simulator.as_mut() {
                simulator.save_as_requested = true;
            }
            s.take_workbook_save_as(tx);
        }
    }
    true
}

pub(crate) fn full_view(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    !s.ui.palette_open && s.simulator.as_ref().is_some_and(|simulator| simulator.expanded) && keys(s, ev, tx)
}
