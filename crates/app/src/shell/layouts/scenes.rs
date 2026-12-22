use super::*;
use crate::shell::open;

const LONG: &str = "Controller for the narrow enclosure, side access, rev C";

fn copy() -> Option<PathBuf> {
    let source = PathBuf::from(std::env::var_os("KELVIN_REF")?).join("kicad/demos/pic_programmer");
    let dir = std::env::temp_dir().join(format!("kelvin-scene-layouts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).ok()?;
    for entry in fs::read_dir(&source).ok()?.flatten() {
        if entry.path().is_file() {
            fs::copy(entry.path(), dir.join(entry.file_name())).ok()?;
        }
    }
    Some(dir)
}

fn show(s: &mut State, names: &[&str], shown: &str) {
    let Some(dir) = copy() else { return };
    let first = dir.join("pic_programmer.kicad_pro");
    for name in names {
        if create(&first, &first, &dir.join(format!("{name}.kicad_pcb")), Action::Duplicate).is_err() {
            return;
        }
    }
    let Ok(opened) = open::open(&dir.join(format!("{shown}.kicad_pro")), s.look(), None) else { return };
    s.install(opened);
    s.set_view(View::Board);
}

pub(in crate::shell) fn one(s: &mut State) {
    show(s, &[], "pic_programmer");
    crate::shell::project_menu::toggle(s);
}

pub(in crate::shell) fn title(s: &mut State) {
    show(s, &["Debug", "Production"], "Debug");
}

pub(in crate::shell) fn many(s: &mut State) {
    title(s);
    crate::shell::project_menu::toggle(s);
}

pub(in crate::shell) fn long(s: &mut State) {
    show(s, &["Debug", LONG], LONG);
    crate::shell::project_menu::toggle(s);
}

pub(in crate::shell) fn long_title(s: &mut State) {
    show(s, &["Debug", LONG], LONG);
}

pub(in crate::shell) fn manage(s: &mut State) {
    title(s);
    if let Some(board) = s.engine.as_ref().and_then(|e| e.project.as_ref()).map(|p| p.path.with_file_name("Production.kicad_pcb")) {
        let _ = fs::remove_file(board);
    }
    super::menu::manage(s);
}

pub(in crate::shell) fn new_layout(s: &mut State) {
    title(s);
    choose(s, &Choose::New);
}

pub(in crate::shell) fn rename(s: &mut State) {
    title(s);
    choose(s, &Choose::Rename);
}

pub(in crate::shell) fn delete_unsaved(s: &mut State) {
    title(s);
    if let Some(engine) = s.engine.as_mut() {
        engine.mark_unsaved(kelvin_engine::core::DocId::Board);
    }
    choose(s, &Choose::Delete);
}

pub(in crate::shell) fn agent_running(s: &mut State) {
    title(s);
    s.propose_write(1, "kelvin export gerbers".into());
    crate::shell::project_menu::toggle(s);
}

pub(in crate::shell) fn palette(s: &mut State) {
    title(s);
    crate::shell::palette::scenes::query(s, "layout");
}
