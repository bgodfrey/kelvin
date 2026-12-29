import os
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

root = Path("python").resolve()
packages = root / "packages"
os.environ["PIP_CONFIG_FILE"] = os.devnull
subprocess.run([
    sys.executable, "-I", "-B", "-m", "pip", "--disable-pip-version-check",
    "install", "--no-index", "--no-deps", "--no-cache-dir", "--no-compile",
    "--only-binary=:all:", "--target", str(packages), *sys.argv[2:]
], check=True)

prefix = sys.argv[1] + "/packages/cad/"
with zipfile.ZipFile("cad.zip") as source:
    for entry in source.infolist():
        if entry.is_dir() or not entry.filename.startswith(prefix):
            continue
        name = entry.filename[len(prefix):]
        if name == "pyproject.toml":
            target = root / name
        elif name == "LICENSE":
            target = root / "cad-LICENSE"
        elif name.startswith("src/cad/"):
            target = packages / name[4:]
        else:
            continue
        if not target.resolve().is_relative_to(root):
            raise ValueError(name)
        target.parent.mkdir(parents=True, exist_ok=True)
        with source.open(entry) as src, target.open("xb") as dst:
            shutil.copyfileobj(src, dst)

sys.path.insert(0, str(packages))
import cad
import build123d
from cad.build123d import is_sound, overlap_volume

if cad.__version__ != "0.11.30" or not is_sound(build123d.Box(1, 1, 1)):
    sys.exit("Case tool self-check failed.")

import compileall

compileall.compile_dir(str(root), quiet=2, workers=0)
