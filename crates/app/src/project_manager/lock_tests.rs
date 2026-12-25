use std::path::PathBuf;

use super::{TEST_LOCKING, open};
use crate::shell::workspace::close_active as close;
use crate::shell::State;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = crate::test_ref::scratch(&format!("lock-{name}"));
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_project_owns_its_lock_when_it_is_announced_and_releases_it_when_it_is_closed() {
    TEST_LOCKING.set(true);
    let scratch = Scratch::new("owns");
    let project = scratch.0.join("unversioned.kicad_pro");
    std::fs::write(&project, "{}").unwrap();
    let lock = scratch.0.join("~unversioned.kicad_pro.lck");
    let mut s = State::blank();

    open(&mut s, &project, false);

    assert_eq!(s.manager.project(), Some(project.as_path()), "the project is the one that the shell opens");
    assert_eq!(s.manager.locks.len(), 1, "the manager holds the lock of the announced project");
    assert!(s.manager.locks[0].valid());
    assert!(lock.is_file(), "the lock file stands next to the project");

    close(&mut s);
    assert!(s.manager.locks.is_empty() && !lock.exists(), "closing the project releases the lock");
    TEST_LOCKING.set(false);
}
