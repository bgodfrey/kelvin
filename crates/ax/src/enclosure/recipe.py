import json, os, pathlib, struct, sys, tempfile

out = os.fdopen(os.dup(1), "wb")
os.dup2(2, 1)
runtime = tempfile.TemporaryDirectory(prefix="kelvin-case-")
os.environ.update(dict.fromkeys(("HOME", "USERPROFILE", "XDG_CACHE_HOME", "XDG_CONFIG_HOME",
                                "TEMP", "TMP", "TMPDIR", "LOCALAPPDATA", "APPDATA"), runtime.name))
tempfile.tempdir = runtime.name
sys.path.insert(0, str(pathlib.Path.cwd() / "packages"))
try:
    import cad
    if cad.__version__ != "0.11.30":
        sys.exit(78)
    import build123d as bd
    from cad.build123d import is_sound, overlap_volume
except (ImportError, OSError):
    sys.exit(78)

p = json.load(sys.stdin)
d = p["board"]
x, y = d["center"]
w = p["wall"]
a = d["width"] + 2*p["clearance"]
b = d["depth"] + 2*p["clearance"]
seat = -d["thickness"]/2
floor = seat - p["standoff"]
rim = -seat + p["above"] + p["headroom"]

def box(dx, dy, z0, z1):
    return bd.Pos(x, y, (z0+z1)/2) * bd.Box(dx, dy, z1-z0)

base = box(a+2*w, b+2*w, floor-w, rim) - box(a, b, floor, rim+1)
for h in p["holes"]:
    def post(diameter, z0, z1):
        return bd.Pos(h["x"], h["y"], (z0+z1)/2) * bd.Cylinder(diameter/2, z1-z0)
    base += post(p["post_diameter"], floor-w/2, seat)
    base -= post(p["bore"], floor-w/2, seat+1)
for o in p["openings"]:
    sign = -1 if o["edge"].startswith("min") else 1
    if o["edge"].endswith("x"):
        u, v, dx, dy = x+sign*(a+w)/2, o["along"], w+0.2, o["width"]
    else:
        u, v, dx, dy = o["along"], y+sign*(b+w)/2, o["width"], w+0.2
    base -= bd.Pos(u, v, o["z"]) * bd.Box(dx, dy, o["height"])
lid = box(a+2*w, b+2*w, rim, rim+w)
lip = min(1.5, p["headroom"]*0.75, a/5, b/5)
lid += box(a-0.4, b-0.4, rim-lip, rim+w/2) - box(a-0.4-2*lip, b-0.4-2*lip, rim-lip-1, rim+w)
if any(len(s.solids()) != 1 or s.volume <= 0 or not is_sound(s) for s in (base, lid)):
    sys.exit(1)
if overlap_volume(base, lid) > 1e-6:
    sys.exit(1)
with tempfile.TemporaryDirectory() as tmp:
    for name, shape in (("base", base), ("lid", lid)):
        for ext, export in (("step", bd.export_step), ("stl", bd.export_stl)):
            path = pathlib.Path(tmp) / (name + "." + ext)
            if not export(shape, str(path)):
                sys.exit(1)
            data = path.read_bytes()
            out.write(struct.pack("<I", len(data)))
            out.write(data)
out.close()
