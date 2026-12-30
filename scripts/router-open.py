"""Restore the public router benchmarks into an empty arena."""

import argparse
import hashlib
import json
import tempfile
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen


def restore(row, root):
    source = Path(row["path"])
    board = root / row["board"]
    board.parent.mkdir()
    digest = hashlib.sha256()
    for extension in row["files"]:
        name = quote(source.with_suffix(f".{extension}").as_posix())
        url = f"https://raw.githubusercontent.com/{row['repo']}/{row['revision']}/{name}"
        with urlopen(url, timeout=60) as response:
            data = response.read()
        digest.update(f"{extension} {hashlib.sha256(data).hexdigest()}\n".encode())
        board.with_suffix(f".{extension}").write_bytes(data)
    if digest.hexdigest() != row["source_sha256"]:
        raise ValueError(f"Source digest mismatch for {row['name']}")
    print(f"Verified {row['name']}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arena", type=Path, help="Parent directory of the new open set")
    arena = parser.parse_args().arena
    dest = arena / "open"
    if dest.exists():
        parser.error(f"{dest} already exists")
    arena.mkdir(exist_ok=True, parents=True)
    manifest = Path(__file__).resolve().parents[1] / "docs/progress/040-finish-public.json"
    with tempfile.TemporaryDirectory(dir=arena) as tmp:
        root = Path(tmp) / "open"
        root.mkdir()
        for row in json.loads(manifest.read_bytes()):
            restore(row, root)
        (root / "boards.json").write_bytes(manifest.read_bytes())
        root.rename(dest)


if __name__ == "__main__":
    main()
