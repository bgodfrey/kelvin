use std::path::{Path, PathBuf};

use kelvin_engine::core::design::Item;
use kelvin_engine::core::{Call, DocId, Editor, Engine};
use kelvin_engine::sch::screen::SchItem;
use serde_json::{Value, json};

const STEPS: usize = 100;

fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().filter_map(Result::ok).filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

fn rendered(engine: &Engine) -> Vec<(PathBuf, String)> {
    let design = engine.design();
    design.documents().into_iter().map(|doc| (design.file(doc).to_path_buf(), design.render(doc))).collect()
}

fn on_disk(state: &[(PathBuf, String)]) -> Vec<(PathBuf, String)> {
    state.iter().map(|(file, _)| (file.clone(), std::fs::read_to_string(file).unwrap().replace("\r\n", "\n"))).collect()
}

fn differing(a: &[(PathBuf, String)], b: &[(PathBuf, String)]) -> Vec<PathBuf> {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).filter(|(a, b)| a != b).map(|(a, _)| a.0.clone()).collect()
}

fn random(seed: &mut u64, below: usize) -> usize {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 33) as usize % below
}

fn symbols(engine: &Engine) -> Vec<String> {
    let design = engine.design();
    design
        .documents()
        .into_iter()
        .filter(|doc| matches!(doc, DocId::Screen(_)))
        .flat_map(|doc| design.entries(doc).into_iter().filter(move |(slot, _, _)| matches!(design.get(doc, *slot), Item::Sch(SchItem::Symbol(_)))))
        .map(|(_, id, _)| id.to_string())
        .collect()
}

fn edit(engine: &Engine, seed: &mut u64, number: usize) -> (&'static str, Value) {
    let pcb = engine.design().pcb();
    let footprint = pcb.footprints[random(seed, pcb.footprints.len())].uuid.to_string();
    let step = (random(seed, 9) as i64 - 4) * 1_270_000 + 635_000;
    match random(seed, 6) {
        0 => ("item.move", json!({ "ids": [footprint], "dx": step, "dy": -step })),
        1 => ("board_item.rotate", json!({ "ids": [footprint], "angle": 90.0 })),
        2 => ("item.delete", json!({ "ids": [pcb.tracks[random(seed, pcb.tracks.len())].uuid().to_string()] })),
        3 => ("board.add_line", json!({ "layer": "F.Cu", "start": [1_000_000, 1_000_000 + number * 100_000], "end": [9_000_000, 1_000_000 + number * 100_000] })),
        4 => {
            let symbols = symbols(engine);
            ("item.move", json!({ "ids": [symbols[random(seed, symbols.len())]], "dx": 12_700, "dy": 0 }))
        }
        _ => ("schematic.set_page_settings", json!({ "title": format!("revision {number}") })),
    }
}

#[test]
fn a_random_walk_of_edits_undos_redos_and_saves_loses_nothing() {
    let Ok(reference) = std::env::var("KELVIN_REF") else {
        eprintln!("KELVIN_REF is not set: skipping");
        return;
    };
    let directory = std::env::temp_dir().join(format!("kelvin-save-walk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    copy_files(&Path::new(&reference).join("kicad/demos/pic_programmer"), &directory);
    let project = directory.join("pic_programmer.kicad_pro");

    let mut engine = Engine::open(&project).unwrap();
    if let Some(later) = engine.save_board_later(Editor::Schematic).unwrap().1 {
        later.write().unwrap();
    }
    let opened = rendered(&engine);
    assert_eq!(differing(&opened, &on_disk(&opened)), Vec::<PathBuf>::new(), "the saved files are the open documents");

    let mut seed = 0x4B45_4C56_494E_u64;
    let mut states = vec![opened.clone()];
    let mut at = 0;
    let (mut edits, mut undos, mut redos, mut saves) = (0, 0, 0, 0);
    for number in 0..STEPS {
        match random(&mut seed, 10) {
            0..=4 => {
                let (command, args) = edit(&engine, &mut seed, number);
                let depth = engine.undo_depth();
                engine.apply_batch(&[Call { command: command.into(), args: args.clone() }]).unwrap_or_else(|error| panic!("step {number}: {command} {args}: {error:?}"));
                if engine.undo_depth() > depth {
                    states.truncate(at + 1);
                    states.push(rendered(&engine));
                    at += 1;
                    edits += 1;
                }
            }
            5 | 6 if at > 0 => {
                engine.undo().unwrap();
                at -= 1;
                undos += 1;
            }
            7 | 8 if at + 1 < states.len() => {
                engine.redo().unwrap();
                at += 1;
                redos += 1;
            }
            _ => {
                engine.save().unwrap();
                saves += 1;
                assert_eq!(differing(&states[at], &on_disk(&states[at])), Vec::<PathBuf>::new(), "step {number}: a save left the disk behind the editor");
                if saves % 4 == 0 {
                    assert_eq!(differing(&states[at], &rendered(&Engine::open(&project).unwrap())), Vec::<PathBuf>::new(), "step {number}: the reopened project differs");
                }
            }
        }
        assert_eq!(differing(&states[at], &rendered(&engine)), Vec::<PathBuf>::new(), "step {number}: undo or redo did not give the state back");
    }

    while engine.undo().is_some() {}
    engine.save().unwrap();
    assert_eq!(differing(&opened, &on_disk(&opened)), Vec::<PathBuf>::new(), "undoing everything and saving gives the opened files back");
    println!("{edits} edits, {undos} undos, {redos} redos, {saves} saves");
    assert!(edits > 20 && undos > 8 && redos > 2 && saves > 10);
    let _ = std::fs::remove_dir_all(&directory);
}
