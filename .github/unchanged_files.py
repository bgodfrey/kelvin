"""Lets cargo trust a restored build directory.

Cargo decides by modification time what to build again, and a fresh checkout makes every file new.
`record` stores the content hash of every tracked file beside the build. `apply` gives each file that
still has that content an old time, and each other file the present time.
"""

import json
import os
import subprocess
import sys
import time

OLD = 1_000_000_000


def tracked():
    listed = subprocess.run(["git", "ls-files", "-s", "-z"], check=True, capture_output=True).stdout.decode()
    entries = (entry.split("\t", 1) for entry in listed.split("\0") if entry)
    return {path: meta.split()[1] for meta, path in entries}


def parents(path):
    while path := os.path.dirname(path):
        yield path


def apply(manifest):
    now, tree = time.time(), tracked()
    before = tree
    if os.path.exists(manifest):
        with open(manifest, encoding="utf-8") as file:
            before = json.load(file)
    folders = {folder: OLD for path in tree for folder in parents(path)}
    for path in before.keys() ^ tree.keys():
        folders.update({folder: now for folder in parents(path)})
    changed = [path for path, content in tree.items() if before.get(path) != content]
    for path in tree:
        if os.path.isfile(path):
            os.utime(path, (OLD, OLD))
    for path in changed:
        if os.path.isfile(path):
            os.utime(path, (now, now))
    for folder, stamp in folders.items():
        if os.path.isdir(folder):
            os.utime(folder, (stamp, stamp))
    print(f"{len(tree) - len(changed)} files unchanged, {len(changed)} new or changed since the restored build")


def record(manifest):
    with open(manifest, "w", encoding="utf-8") as file:
        json.dump(tracked(), file)


if __name__ == "__main__":
    {"apply": apply, "record": record}[sys.argv[1]](sys.argv[2])
