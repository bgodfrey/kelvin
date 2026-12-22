#!/usr/bin/env python3
"""One-line breaks of the save, autosave and recovery code, each one a claim that a check must catch.

    mutate.py list
    mutate.py apply NAME [ROOT]    edits the files under ROOT (default: the repo of this script); every anchor must match once
    mutate.py revert [ROOT]        git checkout of the files a mutation can touch

Run it on a scratch worktree, never on the branch you commit from.
"""
import subprocess
import sys
from pathlib import Path

VCS = "crates/engine/src/vcs/"

MUTATIONS = {
    "restore-moves-head-when-it-fails": [
        (VCS + "local_history.rs", "                let _ = std::fs::remove_file(&backup.index);\n            }\n            return Err(error);", "                let _ = self.attach_backup(backup);\n            }\n            return Err(error);"),
    ],
    "baseline-not-kept": [
        (VCS + "autosave_write.rs", "baseline.or_else(|| history.kept_baseline())", "baseline"),
    ],
    "lock-ignores-a-refused-flock": [
        (VCS + "local_history.rs", "            Err(std::fs::TryLockError::WouldBlock) => return Err(LOCKED.to_string()),\n            // Forced by file systems without flock", "            Err(std::fs::TryLockError::WouldBlock) => {}\n            // Forced by file systems without flock"),
    ],
    "lock-does-not-check-its-file": [
        (VCS + "local_history.rs", "                if !is_the_file_at(&handle, &path) {\n                    return Ok(None);\n                }", ""),
    ],
}


def root_of(args):
    return Path(args[0]) if args else Path(__file__).resolve().parents[3]


def files_of():
    return sorted({file for edits in MUTATIONS.values() for file, _, _ in edits})


def apply(name, root):
    texts = {}
    for file, old, new in MUTATIONS[name]:
        text = texts.get(file) or (root / file).read_text()
        if text.count(old) != 1:
            sys.exit(f"{name}: {file}: the anchor matches {text.count(old)} times, not once:\n{old}")
        texts[file] = text.replace(old, new)
    for file, text in texts.items():
        (root / file).write_text(text)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    command, rest = sys.argv[1], sys.argv[2:]
    if command == "list":
        print("\n".join(MUTATIONS))
    elif command == "apply":
        apply(rest[0], root_of(rest[1:]))
    elif command == "revert":
        subprocess.run(["git", "checkout", "--"] + files_of(), cwd=root_of(rest), check=True)
    else:
        sys.exit(__doc__)


main()
