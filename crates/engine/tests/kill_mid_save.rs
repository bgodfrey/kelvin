use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kelvin_engine::atomic_file;
use kelvin_engine::vcs::{HistoryConfig, HistoryFileData, HistoryManager, LocalHistory};

const CHILD_DIR: &str = "KELVIN_KILL_DIR";
const SIZE: usize = 8 * 1024 * 1024;
const BOARD: &str = "board.kicad_pcb";
const AUTOSAVE: &str = "_autosave-board.kicad_pcb";

fn revision(n: u32) -> Vec<u8> {
    vec![b'a' + (n % 3) as u8; SIZE]
}

fn whole(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.len() == SIZE && bytes.iter().all(|byte| *byte == bytes[0]))
}

fn autosave(directory: &Path, content: Vec<u8>) {
    let config = HistoryConfig::from_settings(true, 1, 0, directory.join("settings"));
    let mut manager = HistoryManager::new(LocalHistory::with_config(directory, config));
    let file = HistoryFileData { relative_path: BOARD.into(), content, source_path: Some(directory.join(BOARD)), prettify: None };
    manager.register_saver(1, Box::new(move |_, data| data.push(file.clone())), Default::default());
    assert!(manager.run_registered_savers_as_autosave_files());
}

#[test]
fn the_child_that_writes_until_it_is_killed() {
    let Ok(directory) = std::env::var(CHILD_DIR) else { return };
    let directory = PathBuf::from(directory);
    for n in 1.. {
        autosave(&directory, revision(n));
        std::fs::write(directory.join("ready"), "").unwrap();
        atomic_file::write(&directory.join(BOARD), &revision(n + 1)).unwrap();
        atomic_file::copy(&directory.join(AUTOSAVE), &directory.join(BOARD)).unwrap();
    }
}

#[test]
fn a_process_killed_during_autosave_save_or_restore_leaves_whole_files() {
    let directory = std::env::temp_dir().join(format!("kelvin-kill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    atomic_file::write(&directory.join(BOARD), &revision(0)).unwrap();
    let mut killed_mid_write = 0;
    for trial in 0..12u64 {
        let _ = std::fs::remove_file(directory.join("ready"));
        let mut child = Command::new(std::env::current_exe().unwrap()).args(["--exact", "the_child_that_writes_until_it_is_killed"]).env(CHILD_DIR, &directory).stdout(Stdio::null()).spawn().unwrap();
        let started = Instant::now();
        while !directory.join("ready").exists() {
            assert!(started.elapsed() < Duration::from_secs(60) && child.try_wait().unwrap().is_none(), "the child did not start to write");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(trial * 13 % 71));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(whole(&directory.join(BOARD)), "trial {trial}: the board is truncated or mixed");
        assert!(whole(&directory.join(AUTOSAVE)), "trial {trial}: the auto-save copy is truncated or mixed");
        for entry in std::fs::read_dir(&directory).unwrap().filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().contains(".kicad-save-") {
                killed_mid_write += 1;
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
    }
    println!("{killed_mid_write} of 12 kills left a temporary file behind");
    assert!(killed_mid_write > 0, "no kill landed during a write, so nothing was proved");
    let _ = std::fs::remove_dir_all(&directory);
}
