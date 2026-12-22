#!/usr/bin/env python3
# Usage: mutate.py apply <name> | restore
# One-line breaks of the real lock code (crates/engine/src/project/lockfile.rs). `restore` is `git checkout` of that file.
import subprocess, sys, pathlib

root = pathlib.Path(__file__).resolve().parents[3]
target = root / "crates/engine/src/project/lockfile.rs"
BREAKS = {
    "reclaim-ignores-live-holder": (
        "                Err(TryLockError::WouldBlock) => return false,\n                Err(TryLockError::Error(_)) => return self.override_lock(remove_on_release),",
        "                Err(TryLockError::WouldBlock) => {}\n                Err(TryLockError::Error(_)) => return self.override_lock(remove_on_release),",
    ),
    "creator-ignores-lost-lock": (
        "            Err(TryLockError::WouldBlock) => return None,\n            Ok(()) | Err(TryLockError::Error(_)) if replaced(path, &file) => return None,",
        "            Err(TryLockError::WouldBlock) => {}\n            Ok(()) | Err(TryLockError::Error(_)) if replaced(path, &file) => return None,",
    ),
    "creator-skips-shared-lock": (
        "        match file.try_lock_shared() {\n            Err(TryLockError::WouldBlock) => return None,",
        "        match Ok::<(), TryLockError>(()) {\n            Err(TryLockError::WouldBlock) => return None,",
    ),
    "creator-skips-identity-check": (
        "            Ok(()) | Err(TryLockError::Error(_)) if replaced(path, &file) => return None,\n",
        "",
    ),
    "reclaim-skips-identity-check": (
        "            if replaced(&self.lock_filename, stale) || std::fs::remove_file(&self.lock_filename).is_err() {",
        "            if std::fs::remove_file(&self.lock_filename).is_err() {",
    ),
    "failed-write-removes-file-without-lock": (
        "                    if file.try_lock().is_ok() && !replaced(&self.lock_filename, &file) {",
        "                    if !replaced(&self.lock_filename, &file) {",
    ),
    "unreadable-path-counts-as-ours": (
        "    !same_file::Handle::from_path(lock).is_ok_and(|named| named == ours)",
        "    same_file::Handle::from_path(lock).is_ok_and(|named| named != ours)",
    ),
    "reclaim-not-used-by-take-over": (
        "        if self.file_created || held_here().contains_key(&held_key(&self.lock_filename)) {\n            return self.override_lock(remove_on_release);\n        }\n        let stale",
        "        if true {\n            return self.override_lock(remove_on_release);\n        }\n        let stale",
    ),
}

if sys.argv[1:2] == ["restore"]:
    subprocess.run(["git", "checkout", "--", str(target)], cwd=root, check=True)
elif sys.argv[1:2] == ["apply"] and sys.argv[2] in BREAKS:
    old, new = BREAKS[sys.argv[2]]
    text = target.read_text()
    assert text.count(old) == 1, f"anchor of {sys.argv[2]} not found exactly once: the lock code changed, update mutate.py"
    target.write_text(text.replace(old, new))
else:
    sys.exit("usage: mutate.py apply <" + "|".join(BREAKS) + "> | restore")
