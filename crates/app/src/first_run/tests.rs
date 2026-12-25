use std::path::{Path, PathBuf};

use kelvin_engine::project::carry_over::{self};
use kelvin_engine::project::env_vars::{Environment, versioned_env_var_name};
use kelvin_engine::project::library_table::LibraryTableType;
use kelvin_engine::project::start_wizard::invalid_global_tables;

use super::FirstRun;
use crate::connect_agents::Agents;
use crate::shell::State;
use crate::shell::keymap::Preset;

fn environment(base: &Path) -> Environment {
    let templates = base.join("templates");
    std::fs::create_dir_all(&templates).unwrap();
    std::fs::write(templates.join("sym-lib-table"), "(sym_lib_table\n)\n").unwrap();
    std::fs::write(templates.join("fp-lib-table"), "(fp_lib_table\n)\n").unwrap();
    std::fs::write(templates.join("design-block-lib-table"), "(design_block_lib_table\n)\n").unwrap();
    let mut environment = Environment::new();
    environment.set(&versioned_env_var_name("TEMPLATE_DIR"), &templates.to_string_lossy());
    environment
}

fn open(name: &str) -> (State, PathBuf, Environment) {
    let base = crate::test_ref::scratch(name);
    let dir = base.join("settings");
    let environment = environment(&base);
    let mut s = State::blank();
    let first_run = FirstRun::new(dir.clone(), environment.clone(), Agents::default()).expect("an empty settings folder needs the first run");
    s.open_first_run(first_run);
    (s, dir, environment)
}

#[test]
fn start_fresh_leaves_a_valid_settings_folder_so_the_screen_does_not_return() {
    let (mut s, dir, environment) = open("first-run-fresh");
    s.first_run_start_fresh();
    assert!(s.first_run.is_none(), "Start fresh closes the screen");
    assert_eq!(invalid_global_tables(&dir), Vec::<LibraryTableType>::new());
    assert!(FirstRun::new(dir, environment, Agents::default()).is_none(), "the next launch does not ask again");
    let (mut s, dir, environment) = open("first-run-unticked");
    s.first_run_improve();
    s.first_run_start_fresh();
    assert!(!crate::usage::choices(&dir).1, "Help improve Kelvin stays off for a user who unticked it");
    s.open_first_run(FirstRun::new_forced(dir.clone(), environment, Agents::default(), true));
    assert!(!s.first_run.as_ref().unwrap().improve, "setup opened again shows the saved choice");
    s.first_run_improve();
    s.first_run_start_fresh();
    assert!(crate::usage::choices(&dir).1, "and ticking it there turns it on");
}

#[test]
fn showing_the_screen_again_keeps_the_keymap_preset_and_the_agent_bar_of_a_set_up_user() {
    let (mut s, dir, environment) = open("shown-again");
    s.first_run_start_fresh();
    s.keymap.preset = Preset::KiCad;
    s.agent_bar.edit = rune::TextEdit::new("mine");
    s.open_first_run(FirstRun::new_forced(dir, environment, Agents::default(), false));
    let source = crate::test_ref::scratch("shown-again-kicad").join("kicad").join("10.0");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("kicad_common.json"), "{\"meta\":{\"version\":4}}").unwrap();
    s.first_run.as_mut().unwrap().take_found(vec![carry_over::look(&source).expect("a KiCad folder")]);
    s.first_run_primary(false);
    s.first_run_start_fresh();
    assert!(s.first_run.is_none());
    assert_eq!(s.keymap.preset, Preset::KiCad, "a preset the user chose is not reset");
    assert_eq!(s.agent_bar.edit.text, "mine", "the sample conversation does not replace the user's");
}
