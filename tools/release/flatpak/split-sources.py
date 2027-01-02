import json
from pathlib import Path
from shlex import quote

import tomlkit

# Rune and crates.io both provide tiny-skia-path 0.11.4 with different contents.
path = Path("cargo-sources.json")
sources = json.loads(path.read_text())
entry = next(s for s in sources if s.get("dest") == "cargo" and s.get("dest-filename") == "config")
config = tomlkit.parse(entry["contents"])
registry = config["source"]["crates-io"]
registry["replace-with"] = "registry-sources"
config["source"]["registry-sources"] = {"directory": "cargo/registry"}
entry["contents"] = tomlkit.dumps(config)
commands = ["mkdir -p cargo/registry"]
for item in sources:
    if item.get("dest-filename") == ".cargo-checksum.json" and json.loads(item["contents"])["package"]:
        commands.append("mv " + quote(item["dest"]) + " cargo/registry/")
sources.append({"type": "shell", "commands": commands})
path.write_text(json.dumps(sources, indent=2) + "\n")
