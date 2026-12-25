use std::path::Path;

use kelvin_engine::project::lockfile::{Lockfile, project_lock_files};

#[derive(Debug)]
pub struct Claim {
    _locks: Vec<Lockfile>,
}

pub fn take(file: &Path) -> Result<Claim, String> {
    let project = file.with_extension("kicad_pro");
    let file = if project.is_file() { project.as_path() } else { file };
    let mut locks = Vec::new();
    for path in project_lock_files(file) {
        let mut lock = Lockfile::new(&path);
        if !lock.valid() && (lock.held_by_other_process() || !lock.is_locked_by_me() || !lock.reclaim(true)) {
            return Err(refusal(&path, &lock));
        }
        locks.push(lock);
    }
    Ok(Claim { _locks: locks })
}

fn refusal(path: &Path, lock: &Lockfile) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if lock.held_by_other_process() {
        format!("{name} is open in Kelvin (locked by {} on {}). Use `kelvin mcp --attach` to work in that window, or close it first.", lock.username, lock.hostname)
    } else {
        format!("{name} is locked by {} on {}. Close it there, or delete {} if that program is no longer running.", lock.username, lock.hostname, lock.lock_filename.display())
    }
}

#[cfg(test)]
mod tests {
    use kelvin_engine::project::lockfile::{Lockfile, lock_path};

    #[test]
    fn kelvin_ax_claim_refuses_a_project_whose_lock_a_live_process_holds_and_names_attach() {
        let dir = crate::ax::tests::scratch("claim-live");
        let (project, board) = (dir.join("p.kicad_pro"), dir.join("p.kicad_pcb"));
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(&board, "(kicad_pcb)").unwrap();
        let own = Lockfile::new(&board);
        let text = std::fs::read(lock_path(&board)).unwrap();
        drop(own);
        std::fs::write(lock_path(&board), text).unwrap();
        let theirs = std::fs::File::open(lock_path(&board)).unwrap();
        theirs.try_lock_shared().unwrap();
        for asked in [&project, &board] {
            let refused = super::take(asked).unwrap_err();
            assert!(refused.contains("p.kicad_pcb is open in Kelvin") && refused.contains("kelvin mcp --attach"), "{refused}");
        }
        assert!(!lock_path(&project).exists(), "a refused claim leaves no lock behind");
        drop(theirs);
        let free = (0..200).find_map(|_| super::take(&project).inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(10))).ok());
        let claim = free.expect("the project is free soon after the other process lets go");
        assert!(lock_path(&project).is_file() && lock_path(&board).is_file());
        drop(claim);
        assert!(!lock_path(&project).exists() && !lock_path(&board).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
