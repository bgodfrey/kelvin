#!/usr/bin/env python3
"""Reads the files cargo opens while it resolves, so that they are in the OS file cache before cargo takes the package-cache lock.

Usage: warm-cargo-home.py   (CARGO_HOME from the environment)
Cargo holds an exclusive lock on $CARGO_HOME/.package-cache while it resolves. On a busy hard disk the resolution of this
workspace is almost only waiting for these small files (measured on the PC: `cargo metadata --offline` 442 s wall, 2.5 s CPU,
cold; 3.3 s warm), and every other cargo waits behind it. Reading them first, without a lock, keeps the lock short.
"""
import glob
import os
import time
from pathlib import Path


def locked_crates():
    try:
        import tomllib
    except ModuleNotFoundError:
        return None
    lock = Path("Cargo.lock")
    if not lock.is_file():
        lock = Path(__file__).resolve().parents[1] / "Cargo.lock"
    try:
        with lock.open("rb") as handle:
            packages = tomllib.load(handle).get("package", [])
    except (OSError, tomllib.TOMLDecodeError):
        return None
    return [(p["name"], p["version"]) for p in packages if p.get("source", "").startswith("registry+")]


def index_path(name):
    if len(name) <= 2:
        return f"{len(name)}/{name}"
    if len(name) == 3:
        return f"3/{name[0]}/{name}"
    return f"{name[:2]}/{name[2:4]}/{name}"


home = os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")
start = time.time()
roots = glob.glob(f"{home}/registry/src/*/*")
crates = locked_crates()
if crates is None:
    files = glob.glob(f"{home}/registry/index/*/.cache/**/*", recursive=True)
else:
    versions = {f"{name}-{version}" for name, version in crates}
    roots = [root for root in roots if os.path.basename(root) in versions]
    index = {index_path(name.lower()) for name, _ in crates if name and all(c.isalnum() or c in "-_" for c in name)}
    files = [os.path.join(root, path) for root in glob.glob(f"{home}/registry/index/*/.cache") for path in sorted(index)]
roots += glob.glob(f"{home}/git/checkouts/*/*") + glob.glob(f"{home}/git/checkouts/*/*/crates/*")
files += [os.path.join(root, "Cargo.toml") for root in roots]
read = total = 0
for path in files:
    try:
        with open(path, "rb") as handle:
            total += len(handle.read())
            read += 1
    except OSError:
        pass
for root in roots:
    for sub in ("src", "tests", "examples", "benches"):
        try:
            list(os.scandir(os.path.join(root, sub)))
        except OSError:
            pass
print(f"warm-cargo-home: {read} files, {total / 1e6:.0f} MB in {time.time() - start:.1f} s")
