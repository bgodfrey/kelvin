use super::*;

pub(super) fn repeat_layout_scene(s: &mut State) {
    multichannel_scene(s, "pcbnew.Multichannel.repeatLayout", true);
}

pub(super) fn generate_rule_areas_scene(s: &mut State) {
    multichannel_scene(s, "pcbnew.Multichannel.generatePlacementRuleAreas", false);
}

fn multichannel_scene(s: &mut State, action: &'static str, select_reference: bool) {
    let source = std::path::Path::new(crate::test_ref::corpus("kicad/qa/data/pcbnew/issue21184"));
    let dir = std::env::temp_dir().join(format!("kelvin-scene-repeat-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for name in ["issue21184.kicad_pcb", "issue21184.kicad_pro", "issue21184.kicad_sch", "Test.kicad_sch"] {
        let _ = std::fs::copy(source.join(name), dir.join(name));
    }
    let Ok(opened) = open::open(&dir.join("issue21184.kicad_pro"), s.look(), None) else { return };
    s.install(opened);
    s.set_view(View::Board);
    let reference = s.engine.as_ref().and_then(|engine| engine.design().pcb().zones.iter().find(|zone| zone.is_rule_area && zone.name == "Test1").map(|zone| zone.uuid));
    s.set_selection(reference.into_iter().filter(|_| select_reference).collect());
    s.run(Action::Command(action));
    let _ = std::fs::remove_dir_all(&dir);
}
