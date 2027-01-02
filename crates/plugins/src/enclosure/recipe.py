import json, math, os, pathlib, re, struct, sys, tempfile, threading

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
    from cad.build123d import is_sound
    from build123d.topology.shape_core import IndexedDataMap_TopoDS_Shape_List_TopoDS_Shape_TopTools_ShapeMapHasher as Neighbours
    from OCP.BRep import BRep_Tool
    from OCP.Graphic3d import Graphic3d_HTA_CENTER, Graphic3d_VTA_CENTER
    from OCP.NCollection import NCollection_String
    from OCP.StdPrs import StdPrs_BRepFont, StdPrs_BRepTextBuilder
    from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE
    from OCP.TopExp import TopExp
    from OCP.TopoDS import TopoDS
    from OCP.gp import gp_Ax3
except (ImportError, OSError):
    sys.exit(78)

is_sound(bd.Box(2, 2, 2) - bd.Cylinder(0.5, 3))


def leave():
    runtime.cleanup()
    os._exit(0)


asleep = threading.Timer(600, leave)
asleep.daemon = True
asleep.start()
given = sys.stdin.buffer.readline()
asleep.cancel()
if not given.strip():
    leave()

FAR = 40.0
AIR = 0.4
SMOOTH = 4.0
ROUNDER = 1.8
SEAM = 0.5
SCREWS = [(5, 9.5), (4, 7.6), (3, 6.2), (2.5, 5.2), (2, 4.4), (1.6, 3.6)]
LENGTHS = [4, 5, 6, 8, 10, 12, 14, 16, 18, 20, 25, 30, 35, 40, 45, 50, 60, 70, 80]
OUTWARD = {"left": (-1, 0, 0), "right": (1, 0, 0), "front": (0, -1, 0), "back": (0, 1, 0), "top": (0, 0, 1), "bottom": (0, 0, -1)}


class Refused(Exception):
    pass


p = json.loads(given)
font = None
if p["font"]:
    font = os.path.join(runtime.name, "case.ttf")
    pathlib.Path(font).write_bytes(sys.stdin.buffer.read(p["font"]))
t = p["thickness"]
notes = []
problems = []


def near(value):
    return round(float(value), 2) + 0.0


def corners(shape):
    b = shape.bounding_box()
    return [near(v) for v in (b.min.X, b.min.Y, b.min.Z, b.max.X, b.max.Y, b.max.Z)]


def many(shapes):
    shapes = [s for s in shapes if s is not None]
    return bd.Compound(shapes) if len(shapes) > 1 else shapes[0] if shapes else None


def solid(shape):
    parts = shape.solids()
    return parts[0] if len(parts) == 1 else bd.Compound(parts)


def less(shape, tools):
    tools = [s for tool in tools if tool is not None for s in tool.solids()]
    return solid(shape.cut(*tools)) if tools else shape


def plus(shape, others):
    others = [s for other in others if other is not None for s in other.solids()]
    if shape is None:
        shape, others = others[0], others[1:]
    return solid(shape.fuse(*others).clean()) if others else shape


def size_of(shape):
    return sum(s.volume for s in shape.solids()) if shape is not None else 0.0


def sound(shape):
    try:
        return is_sound(shape)
    except Exception:
        return shape.is_valid


def watertight(shape):
    sides = Neighbours()
    TopExp.MapShapesAndAncestors_s(shape.wrapped, TopAbs_EDGE, TopAbs_FACE, sides)
    return shape.is_valid and all(sides.FindFromIndex(i).Extent() == 2 or BRep_Tool.Degenerated_s(TopoDS.Edge(sides.FindKey(i))) for i in range(1, sides.Extent() + 1))


def inside_corners(piece):
    around = [(math.cos(i * math.pi / 4 + 0.2) * 0.04, math.sin(i * math.pi / 4 + 0.2) * 0.04) for i in range(8)]
    found = []
    for part in piece.solids():
        for e in part.edges():
            if e.geom_type == bd.GeomType.LINE and e.length > 1 and abs(e.tangent_at(0.5).Z) > 0.999:
                c = e.center()
                if sum(part.is_inside((c.X + a, c.Y + b, c.Z)) for a, b in around) > 4:
                    found.append(e)
    return found


def milled(name, piece):
    def eased(edges):
        for radius in (1.0, 0.5):
            try:
                made = solid(piece.fillet(radius, edges))
                if made.volume > 0 and watertight(made):
                    return made
            except Exception:
                continue
        return None
    left = inside_corners(piece)
    whole = eased(left) if left else piece
    if whole is not None:
        return whole
    stuck = []
    while len(stuck) < 4 and (edge := next((e for e in inside_corners(piece) if not any((e.center() - at).length < 0.05 for at in stuck)), None)):
        made = eased([edge])
        if made is None:
            stuck.append(edge.center())
        else:
            piece = made
    left = inside_corners(piece)
    if left:
        c = left[0].center()
        notes.append(f"{name}: {len(left)} sharp inside corners stay, one at {[near(c.X), near(c.Y)]}. A cutter leaves a radius there")
    return piece


def common(a, b):
    met = a.intersect(b)
    solids = [] if met is None else [s for one in (met if isinstance(met, (list, tuple)) else [met]) for s in one.solids()]
    volume = sum(s.volume for s in solids)
    return volume, (corners(bd.Compound(solids)) if volume > 1e-6 else None)


def block(x0, y0, z0, x1, y1, z1, r=0):
    if min(x1 - x0, y1 - y0, z1 - z0) < 0.01:
        raise Refused("a box needs its low corner first and its high corner last")
    at = bd.Pos((x0 + x1) / 2, (y0 + y1) / 2, z0)
    r = min(r, (x1 - x0) / 2 - 0.01, (y1 - y0) / 2 - 0.01)
    face = bd.RectangleRounded(x1 - x0, y1 - y0, r) if r > 0.01 else bd.Rectangle(x1 - x0, y1 - y0)
    return solid(bd.extrude(at * face, z1 - z0))


def tube(x, y, d, z0, z1, d2=None):
    if z1 - z0 < 0.01 or d <= 0:
        raise Refused("a cylinder needs a diameter and its lower z first")
    form = bd.Cylinder(d / 2, z1 - z0) if d2 is None or d2 == d else bd.Cone(d / 2, d2 / 2, z1 - z0)
    return solid(bd.Pos(x, y, (z0 + z1) / 2) * form)


class Outline:
    def __init__(self, given):
        self.rect = given.get("rect")
        if not self.rect and not given.get("circle"):
            wire = bd.Polyline(*[tuple(v) for v in given["points"]], close=True)
            self.face = bd.make_face(wire).face()
            if self.face.normal_at().Z < 0:
                self.face = -self.face
        self.known = {}
        self.round = given.get("circle")

    def grown(self, by):
        key = round(by, 4)
        if key not in self.known:
            if self.rect:
                w, d, r = self.rect
                r = max(0.0, r + by if by < 1e-6 or corner is None else corner - reach + by)
                w, d = w + 2 * by, d + 2 * by
                if min(w, d) <= 0.2:
                    raise Refused("the outline is too small to shrink this far")
                r = min(r, min(w, d) / 2 - 0.01)
                self.known[key] = (bd.RectangleRounded(w, d, r) if r > 0.01 else bd.Rectangle(w, d)).face()
            elif self.round:
                if self.round / 2 + by < 0.1:
                    raise Refused("the outline is too small to shrink this far")
                self.known[key] = bd.Circle(self.round / 2 + by).face()
            else:
                made = self.face if abs(by) < 1e-6 else bd.offset(self.face, by, kind=bd.Kind.ARC if by > 0 else bd.Kind.INTERSECTION)
                faces = made.faces()
                if not faces:
                    raise Refused("the outline is too small to shrink this far")
                self.known[key] = max(faces, key=lambda f: f.area)
        return self.known[key]

    def smoothed(self):
        smooth = self.grown(reach)
        def shifted(face, by):
            return max(bd.offset(face, by, kind=bd.Kind.ARC).faces(), key=lambda f: f.area)
        for soften in (True, False):
            try:
                made = shifted(shifted(self.face, reach + SMOOTH), -SMOOTH)
                if soften:
                    made = shifted(shifted(made, -reach - ROUNDER), reach + ROUNDER)
                short = less(bd.extrude(self.grown(gap + 0.8 * wall if soften else reach - 0.01), 1), [bd.extrude(made, 1)])
                if made.is_valid and size_of(short) < 0.01:
                    return made
            except Exception:
                continue
        return smooth

    def skin(self, by):
        if self.rect or self.round:
            return self.grown(by)
        key = (round(by, 4), "skin")
        if key not in self.known:
            if by == reach:
                self.known[key] = self.smoothed()
            else:
                self.known[key] = max(bd.offset(self.skin(reach), by - reach, kind=bd.Kind.ARC).faces(), key=lambda f: f.area)
        return self.known[key]

    def outer(self, by, z0, z1):
        return solid(bd.Pos(0, 0, z0) * bd.extrude(self.skin(by), z1 - z0))

    def slab(self, by, z0, z1):
        return solid(bd.Pos(0, 0, z0) * bd.extrude(self.grown(by), z1 - z0))

outline = Outline(p["outline"])
shell = p["shell"]
x0, y0, x1, y1 = p["outline"]["box"]
wall, bottom, gap = shell["wall"], shell["floor"], shell["gap"]
FIT = shell["fit"]
seat = -t
floor = seat - shell["standoff"]
base_z = floor - bottom
rim = shell["rim"]
crown = shell["crown"]
top = rim + crown + bottom
corner = shell["corner"]
soft = min(0.6, shell["edge"] / 3)
levels = {"top": top, "rim": rim, "board": 0.0, "seat": seat, "floor": floor, "bottom": base_z}
reach = gap + wall
outside = [x0 - reach, y0 - reach, base_z, x1 + reach, y1 + reach, top]


def spot(v):
    if not isinstance(v, list) or len(v) != 3:
        raise Refused(f"{v!r} is not a point: use [x, y, z]")
    return (float(v[0]), float(v[1]), height(v[2]))


def height(value):
    if isinstance(value, (int, float)):
        return float(value)
    found = re.fullmatch(r"\s*([a-z]+)\s*(?:([+-])\s*([\d.]+))?\s*", str(value))
    if not found or found[1] not in levels:
        raise Refused(f"{value!r} is not a height: use a number or {', '.join(levels)}, such as \"rim-2\"")
    return levels[found[1]] + (float(found[3]) if found[2] == "+" else -float(found[3]) if found[2] else 0.0)


def face_plane(side, at):
    n = OUTWARD[side]
    if side in ("top", "bottom"):
        plane = bd.Plane(origin=(at[0], at[1], outside[5] if side == "top" else outside[2]), x_dir=(1 if side == "top" else -1, 0, 0), z_dir=n)
    else:
        surface = {"left": outside[0], "right": outside[3], "front": outside[1], "back": outside[4]}[side]
        across = {"left": (0, -1, 0), "right": (0, 1, 0), "front": (1, 0, 0), "back": (-1, 0, 0)}[side]
        spot = (surface, at[0], at[1]) if side in ("left", "right") else (at[0], surface, at[1])
        plane = bd.Plane(origin=spot, x_dir=across, z_dir=n)
    return plane


def on_face(side, at, face, start, end):
    return bd.extrude(face_plane(side, at).offset(start) * face, amount=end - start, dir=OUTWARD[side])


def lettering(words, size):
    face = StdPrs_BRepFont()
    face.Init(NCollection_String(font), size, 0)
    made = StdPrs_BRepTextBuilder().Perform(face, NCollection_String(words), gp_Ax3(), Graphic3d_HTA_CENTER, Graphic3d_VTA_CENTER)
    letters = bd.Compound(TopoDS.Compound(made))
    middle = letters.bounding_box().center()
    return bd.Pos(-middle.X, -middle.Y, 0) * letters


def flared(side, at, s, turn=0.0):
    sizes = [v for key in ("circle", "slot", "rect", "hex") for v in (s.get(key) if isinstance(s.get(key), list) else [s.get(key)]) if v]
    cut = min(soft, 0.15 * min(sizes, default=0))
    if cut < 0.1:
        return None
    wide = {key: [v + 2 * cut + 0.04 for v in s[key]] if isinstance(s[key], list) else s[key] + 2 * cut + 0.04 for key in ("circle", "slot", "rect", "hex") if key in s}
    face = bd.Rot(0, 0, turn) * profile({**wide, "r": s.get("r", 0) + cut})
    return bd.extrude(face_plane(side, at).offset(0.02) * face, -(cut + 0.02), taper=45)


def profile(s):
    if "circle" in s:
        return bd.Circle(s["circle"] / 2)
    if "slot" in s:
        w, h = s["slot"]
        return bd.RectangleRounded(w, h, min(w, h) / 2 - 0.005)
    if "rect" in s:
        w, h = s["rect"]
        r = min(s.get("r", 0), w / 2 - 0.01, h / 2 - 0.01)
        return bd.RectangleRounded(w, h, r) if r > 0.01 else bd.Rectangle(w, h)
    if "hex" in s:
        return bd.RegularPolygon(s["hex"] / 2, 6, major_radius=False)
    if "text" in s:
        return lettering(s["text"], float(s.get("size", 6)))
    if "poly" in s:
        return bd.make_face(bd.Polyline(*[tuple(v) for v in s["poly"]], close=True))
    if "curve" in s:
        return bd.make_face(bd.Spline(*[tuple(v) for v in s["curve"]], periodic=True))
    raise Refused("an outline needs circle, slot, rect, hex, text, poly or curve")


def turned(s):
    return bd.Rot(0, 0, s["turn"]) * profile(s) if s.get("turn") else profile(s)


def hull(points):
    from scipy.spatial import ConvexHull
    points = [spot(v) for v in points]
    try:
        found = ConvexHull(points)
    except Exception:
        raise Refused("a hull needs four points or more that do not lie in one plane")
    flats = {}
    for corners3, plane in zip(found.simplices, found.equations):
        flats.setdefault(tuple(round(float(v), 5) + 0.0 for v in plane), set()).update(int(i) for i in corners3)
    faces = []
    for plane, members in flats.items():
        normal = bd.Vector(*plane[:3])
        middle = sum((bd.Vector(*points[i]) for i in members), bd.Vector()) / len(members)
        flat = bd.Plane(origin=middle, z_dir=normal)
        around = sorted(members, key=lambda i: math.atan2(*reversed(tuple(flat.to_local_coords(bd.Vector(*points[i])))[:2])))
        faces.append(bd.Face(bd.Wire.make_polygon([points[i] for i in around], close=True)))
    return bd.Solid(bd.Shell(faces))


def swept(s):
    points = [spot(v) for v in s["path"]]
    closed = bool(s.get("closed"))
    if len(points) < 2 or closed and len(points) < 3:
        raise Refused("a path needs two points or more, a closed one three or more")
    if s.get("smooth"):
        return along_path(s, bd.Spline(*points, periodic=closed))
    if not closed:
        return along_path(s, bd.Polyline(*points))
    half = len(points) // 2
    between = lambda a, b: tuple((v + w) / 2 for v, w in zip(a, b))
    first, second = between(points[-1], points[0]), between(points[half - 1], points[half])
    return plus(None, [along_path(s, bd.Polyline(first, *points[:half], second)), along_path(s, bd.Polyline(second, *points[half:], first))])


def along_path(s, path):
    along = path % 0
    across = bd.Vector(0, 0, 1).cross(along)
    if across.length < 1e-3:
        across = bd.Vector(1, 0, 0)
    start = bd.Plane(origin=path @ 0, x_dir=across, z_dir=along)
    return bd.sweep(start * turned(s), path=path, transition=bd.Transition.TRANSFORMED if s.get("smooth") else bd.Transition.RIGHT)


def lofted(s):
    sections = [bd.Pos(*one.get("at", (0, 0)), height(one["z"])) * turned(one) for one in s["loft"]]
    if len(sections) < 2:
        raise Refused("a loft needs two sections or more")
    return bd.loft([one.faces()[0] for one in sections], ruled=not s.get("smooth"))


def spun(s):
    points = [(float(a), height(b)) for a, b in s["spin"]]
    if len(points) < 3 or min(a for a, _ in points) < -1e-9:
        raise Refused("spin needs three [radius, z] points or more, and no radius below 0")
    face = bd.Plane.XZ * profile({"curve" if s.get("smooth") else "poly": points})
    return bd.Pos(*s.get("at", (0, 0)), 0) * bd.revolve(face, axis=bd.Axis.Z, revolution_arc=s.get("angle", 360))


def stretched(made, by):
    if max(by) - min(by) < 1e-9:
        return made.scale(by[0])
    return made.transform_geometry(bd.Matrix([[by[0], 0, 0, 0], [0, by[1], 0, 0], [0, 0, by[2], 0]]))


def posed(made, s, about):
    if "rotate" in s:
        middle = spot(s["about"]) if "about" in s else about
        made = bd.Pos(*middle) * bd.Rot(*s["rotate"]) * bd.Pos(*[-v for v in middle]) * made
    if "move" in s:
        made = bd.Pos(*s["move"]) * made
    return made


cutters = {}


def shape(s, adding):
    if "on" in s:
        side = s["on"]
        at = list(s.get("at", [0, 0]))
        if side not in ("top", "bottom"):
            at[1] = height(at[1])
        face = profile(s)
        if s.get("turn"):
            face = bd.Rot(0, 0, s["turn"]) * face
        thick = {"top": bottom + crown, "bottom": bottom}.get(side, wall)
        deep = s.get("depth", 0.6 if "text" in s else None)
        if adding:
            made = on_face(side, at, face, -min(0.4, thick / 2), 1.0 if deep is None else deep)
        else:
            key = json.dumps({**s, "at": None}, sort_keys=True)
            if key not in cutters:
                made = on_face(side, (0, 0), face, -(thick + 0.05 if deep is None else deep), 5.0)
                rim_cut = flared(side, (0, 0), s, s.get("turn", 0)) if deep is None or deep >= thick else None
                cutters[key] = solid(made) if rim_cut is None else plus(solid(made), [rim_cut])
            a, b = at
            made = bd.Pos(*{"left": (0, a, b), "right": (0, a, b), "front": (a, 0, b), "back": (a, 0, b)}.get(side, (a, b, 0))) * cutters[key]
    elif "box" in s:
        a, b, c, d, e, f = s["box"]
        made = block(a, b, height(c), d, e, height(f), s.get("r", 0))
    elif "cyl" in s:
        z = s["z"]
        made = tube(*s["cyl"], s["d"], height(z[0]), height(z[1]), s.get("d2"))
    elif "ball" in s:
        d = s["d"]
        made = bd.Sphere(0.5)
        made = stretched(made, d if isinstance(d, list) else [d] * 3)
        made = bd.Pos(*spot(s["ball"])) * made
    elif "hull" in s:
        made = hull(s["hull"])
    elif "loft" in s:
        made = lofted(s)
    elif "path" in s:
        made = swept(s)
    elif "spin" in s:
        made = spun(s)
    elif "piece" in s:
        made = pieces.get(s["piece"])
        if made is None:
            raise Refused(f"there is no piece {s['piece']}")
    elif "outline" in s:
        z = [height(v) for v in s["z"]]
        made = outline.slab(s["outline"], *z)
    elif "z" in s:
        z = [height(v) for v in s["z"]]
        made = bd.Pos(*s.get("at", (0, 0)), z[0]) * bd.extrude(turned(s), z[1] - z[0], taper=s.get("taper", 0))
    else:
        raise Refused("a shape needs on, box, cyl, ball, hull, loft, path, spin, piece or outline, or a flat outline with z")
    made = made if isinstance(made, bd.Solid) else solid(made)
    if "mirror" in s:
        made = solid(made.mirror({"x": bd.Plane.YZ, "y": bd.Plane.XZ, "z": bd.Plane.XY}[s["mirror"]]))
    return posed(made, s, tuple(made.bounding_box().center()))


def picked(piece, where):
    edges = piece.edges()
    box = piece.bounding_box()
    if where in ("top", "bottom"):
        z = box.max.Z if where == "top" else box.min.Z
        level = [e for e in edges if abs(e.bounding_box().min.Z - z) < 1e-3 and abs(e.bounding_box().max.Z - z) < 1e-3]
        faces = [f for f in piece.faces() if abs(f.bounding_box().min.Z - z) < 1e-3 and abs(f.bounding_box().max.Z - z) < 1e-3]
        rims = [e for f in faces for e in f.outer_wire().edges()]
        return [e for e in level if any(e.is_same(r) for r in rims)]
    if where == "all":
        return edges
    if where == "upright":
        return [e for e in edges if e.geom_type == bd.GeomType.LINE and abs(e.tangent_at(0.5).Z) > 0.999
                and (abs(e.center().X - box.min.X) < 1e-2 or abs(e.center().X - box.max.X) < 1e-2)
                and (abs(e.center().Y - box.min.Y) < 1e-2 or abs(e.center().Y - box.max.Y) < 1e-2)]
    a, b, c, d, e, f = where
    c, f = height(c), height(f)
    def inside(edge):
        g = edge.bounding_box()
        return g.min.X >= a - 1e-3 and g.min.Y >= b - 1e-3 and g.min.Z >= c - 1e-3 and g.max.X <= d + 1e-3 and g.max.Y <= e + 1e-3 and g.max.Z <= f + 1e-3
    return [edge for edge in edges if inside(edge)]


def finish(piece, size, where, bevel=False):
    chosen = picked(piece, where)
    if not chosen:
        raise Refused(f"no edges match {where!r}")
    for part in (1.0, 0.6, 0.3):
        try:
            made = piece.chamfer(size * part, None, chosen) if bevel else piece.fillet(size * part, chosen)
            if made.volume > 0 and sound(made):
                if part < 1:
                    notes.append(f"the edge at {where} is {near(size * part)} mm, not {near(size)}: more does not fit")
                return solid(made)
        except Exception:
            continue
    raise Refused(f"an edge of {near(size)} mm does not fit at {where}")


def hollowed(piece, wall, open_side):
    openings = []
    if open_side:
        faces = piece.faces().sort_by(bd.Axis.Z)
        level = faces[-1] if open_side == "top" else faces[0]
        openings = [f for f in faces if abs(f.center().Z - level.center().Z) < 1e-3 and abs(f.normal_at().Z) > 0.99]
    try:
        inner = bd.offset(piece, -wall, openings=openings, kind=bd.Kind.INTERSECTION)
        made = solid(inner) if openings else less(piece, [inner])
        if 0 < made.volume < piece.volume and watertight(made):
            return made
    except Exception:
        pass
    b = piece.bounding_box()
    size = (b.size.X, b.size.Y, b.size.Z)
    if min(size) <= 2.5 * wall:
        raise Refused(f"a wall of {near(wall)} mm leaves no room inside")
    c = b.center()
    level = {"top": b.max.Z, "bottom": b.min.Z}.get(open_side, c.Z)
    by = [(v - 2 * wall) / v for v in size[:2]] + [(size[2] - wall) / size[2] if open_side else (size[2] - 2 * wall) / size[2]]
    inner = bd.Pos(c.X, c.Y, level) * solid(stretched(bd.Pos(-c.X, -c.Y, -level) * piece, by))
    tools = [inner]
    if open_side:
        tools.append(bd.Pos(0, 0, 0.01 if open_side == "top" else -0.01) * inner)
    notes.append(f"the {near(wall)} mm wall is a smaller copy of the shape, so it is thinner where the sides lean")
    return less(piece, tools)


def keepouts(z_low=None, z_high=None, only=None):
    found = []
    for name, a, b, c, d, e, f in p["parts"]:
        if only and not only(a, b, c, d, e, f):
            continue
        low, high = c if z_low is None else z_low, f if z_high is None else z_high
        if high - low > 0.02:
            found.append(block(a - AIR, b - AIR, low, d + AIR, e + AIR, high))
    return many(found)


def openings():
    cuts, slots, tabs, lips = [], [], [], []
    for o in p["openings"]:
        side, (along, z), (w, h) = o["side"], o["at"], o["size"]
        low, high = max(z - h / 2, floor), z + h / 2
        horizontal = side in ("front", "back")
        start = o["from"]
        end = {"left": outside[0], "right": outside[3], "front": outside[1], "back": outside[4]}[side] + (FAR if side in ("right", "back") else -FAR)
        def through(width, z0, z1, r=0.0, a=start, b=end):
            a, b = sorted((a, b))
            if not r:
                return block(along - width / 2, a, z0, along + width / 2, b, z1) if horizontal else block(a, along - width / 2, z0, b, along + width / 2, z1)
            face = bd.RectangleRounded(width, z1 - z0, min(r, width / 2 - 0.01, (z1 - z0) / 2 - 0.01))
            middle = (z0 + z1) / 2
            plane = bd.Plane(origin=(along, a, middle), x_dir=(1, 0, 0), z_dir=(0, 1, 0)) if horizontal else bd.Plane(origin=(a, along, middle), x_dir=(0, 1, 0), z_dir=(1, 0, 0))
            return solid(bd.extrude(plane * face, b - a))
        rounding = o.get("r", 0.8)
        if o["open"] or high > rim - 0.8:
            slots.append(through(w, low, rim + 1))
            if high < rim - 0.4:
                tabs.append(through(w - 2 * FIT, high, rim + 0.1))
        else:
            cuts.append(through(w, low, high, rounding))
            straight = (outside[3] if horizontal else outside[4]) - (corner or 0)
            if outline.rect and abs(along) + w / 2 + soft <= straight:
                rim_cut = flared(side, (along, (low + high) / 2), {"rect": [w, high - low], "r": rounding})
                if rim_cut is not None:
                    cuts.append(rim_cut)
        lips.append(through(w + 1.0, low, min(high + 0.5, rim - 0.01)))
    return cuts, slots, tabs, lips


def made_shell():
    base = outline.outer(reach, base_z, rim)
    lid = outline.outer(reach, rim, top)
    edge = shell["edge"]
    if edge > 0.05:
        for piece, where in ((0, "bottom"), (1, "top")):
            try:
                if piece:
                    lid = finish(lid, min(edge, bottom + crown - 0.8), where)
                else:
                    base = finish(base, min(edge * 0.6, bottom * 0.7), where, True)
            except Refused as why:
                notes.append(f"the outside {where} edge stays sharp: {why}")
    if edge > 0.05 and crown > 0:
        lid = less(lid, [less(outline.outer(reach + 1, rim - 1, rim + SEAM), [outline.outer(reach - SEAM, rim - 2, rim + SEAM + 1)])])
    base = less(base, [outline.outer(gap, floor, rim + 1)])
    cuts, slots, tabs, lips = openings()
    under = keepouts(z_low=floor, only=lambda a, b, c, d, e, f: c < seat - 0.05)
    over = keepouts(z_high=rim, only=lambda a, b, c, d, e, f: f > 0.05)
    holes = p["holes"]
    join = shell["join"]
    lip = min(3.0, max(1.2, rim - 1.0))
    thin = 1.2
    ring = outline.outer(gap - FIT, rim - lip, rim + 0.1)
    ring = less(ring, [outline.outer(gap - FIT - thin, rim - lip - 1, rim + 1)])
    if crown > 0:
        lid = less(lid, [outline.outer(gap - FIT - thin, rim - 1, rim + crown)])
    stands, bores, presses, taps = [], [], [], []
    screws = []
    for index, (x, y, d) in enumerate(holes):
        lower, upper, existing = p["mounts"][index] if p["mounts"] else (seat, 0, None)
        size, head = next((s for s in SCREWS if s[0] <= d - 0.1), (None, None))
        wide = d + 3.0
        stands.append(tube(x, y, wide, floor - 0.1, lower))
        if existing:
            thread, length, diameter, cap = existing
            if join == "screws":
                problems.append(f"the screw at [{near(x)}, {near(y)}] already holds the board. Use a snap lid or remove that screw.")
            if upper - length < base_z + 0.8 or upper + cap > rim:
                problems.append(f"the screw at [{near(x)}, {near(y)}] needs more standoff or headroom")
            bores.append(tube(x, y, thread * 0.84, max(base_z + 0.6, upper - length - 0.4), lower + 1))
            continue
        if join == "screws" and size:
            sunk = base_z + max(0.0, min(size + 0.2, bottom + shell["standoff"] - 1.5))
            shoulder = min(sunk + 1.2, lower)
            if shoulder > floor:
                stands.append(tube(x, y, max(wide, head + 2.4), floor - 0.1, shoulder))
            bores += [tube(x, y, size + 0.4, base_z - 1, lower + 1), tube(x, y, head, base_z - 1, sunk)]
            presses.append(tube(x, y, wide, upper + 0.05, rim + crown + 0.1))
            depth = min(top - 1.0, upper + 0.05 + size * 4)
            taps.append(tube(x, y, size * 0.84, upper - 0.5, depth))
            fits = [n for n in LENGTHS if n <= depth - sunk - 0.5 and n >= upper - sunk + 1.2 * size]
            if fits:
                screws.append([size, fits[-1]])
                if p["mounts"]:
                    report.setdefault("hardware", []).append([index, size, fits[-1], head - 0.4, size, sunk])
            else:
                problems.append(f"no stock M{size} screw holds the lid at [{near(x)}, {near(y)}]: change standoff or headroom")
        else:
            stands.append(tube(x, y, d - 0.3, lower - 0.1, upper + 0.8))
            presses.append(tube(x, y, wide, upper + 0.1, rim + crown + 0.1))
            taps.append(tube(x, y, d + 0.3, upper - 0.5, min(upper + 1.6, rim)))
    def fence(board, lower, upper):
        def offset(by, start, end):
            face = bd.offset(board.grown(0), by, kind=bd.Kind.ARC)
            return bd.Pos(0, 0, start) * bd.extrude(face, end - start)
        rail = offset(0.75, lower - 0.1, lower + min(0.8, (upper - lower) * 0.6))
        inner = offset(max(FIT, 0.25), lower - 0.2, upper + 0.1)
        ways = keepouts(z_low=lower - 0.2, z_high=upper + 0.1,
                        only=lambda a,b,c,d,e,f: c < upper and f > lower)
        return less(rail, [inner, ways])
    for name, points, lower, upper, count in p["plates"]:
        if count:
            continue
        board = Outline({"points": points})
        ledge = less(board.slab(0.75, floor - 0.1, lower), [board.slab(-1.2, floor - 1, lower + 1)])
        clamp = less(board.slab(0.75, upper + 0.1, rim + crown + 0.1), [board.slab(-1.0, upper, top)])
        stands.extend([ledge, fence(board, lower, upper)])
        presses.append(clamp)
    if not holes and not p["plates"]:
        stands.append(fence(outline, seat, 0))
        stands.append(less(outline.outer(gap + 0.1, floor - 0.1, seat), [outline.slab(-1.2, floor - 1, seat + 1)]))
        presses.append(less(outline.outer(gap - FIT, 0.1, rim - lip + 0.1), [outline.slab(-1.0, 0, rim)]))
    pads = []
    if join == "snap":
        pads = [block(a - 0.3, b - 0.3, floor, d + 0.3, e + 0.3, rim)
                for a,b,d,e in p["pads"] if any(not row[4] for row in p["plates"]) or a < x0 + 2 or b < y0 + 2 or d > x1 - 2 or e > y1 - 2
                or any(a - r/2 - 2 < x < d + r/2 + 2 and b - r/2 - 2 < y < e + r/2 + 2 for x,y,r in holes)]
    stand = less(plus(None, stands), [under] + pads)
    press = plus(None, presses) if presses else None
    inside = [less(ring, lips + [over])]
    if press is not None:
        inside.append(less(press, lips + [over] + pads))
    if join == "snap":
        base, inside = snaps(base, inside)
    base = less(plus(base, [stand]), bores + cuts + slots)
    fixed = [less(tab_piece, [outline.outer(gap, base_z - 1, rim)]) for tab_piece in (solid(tab & outline.outer(reach, base_z, rim + 1)) for tab in tabs)]
    lid = less(plus(lid, inside + fixed), taps)
    if screws:
        sizes = sorted(set(map(tuple, screws)))
        report["screws"] = [f"{sum(1 for s in screws if tuple(s) == one)} × M{one[0]:g}×{one[1]}" for one in sizes]
    for name, piece in (("base", base), ("lid", lid)):
        if not sound(piece):
            problems.append(f"{name} is not a sound solid")
    return {"base": base, "lid": lid}


def loose(name, piece):
    if name in p["bought"]:
        return piece
    solids = sorted(piece.solids(), key=lambda s: -s.volume)
    if not solids:
        problems.append(f"{name} is empty")
        return None
    crumbs = [s for s in solids[1:] if s.volume < 3.0]
    for s in solids[1:]:
        if s.volume >= 3.0:
            problems.append(f"{name} is in {len(solids) - len(crumbs)} pieces: a loose one at {corners(s)}")
            break
    kept = [s for s in solids if s.volume >= 3.0] or solids[:1]
    return solid(bd.Compound(kept)) if len(kept) > 1 else kept[0]


report = {}
try:
    pieces = made_shell() if shell["on"] else {}
    def ready(name, seen=()):
        if name in seen:
            raise Refused(f"the pieces {' and '.join(seen)} are made from each other")
        if name in finished or name not in p["pieces"]:
            return
        for step in p["pieces"][name]:
            for one in (one for verb in ("add", "cut", "keep") for one in step.get(verb, [])):
                if isinstance(one, dict) and one.get("piece") not in (None, name):
                    ready(one["piece"], (*seen, name))
        finished.append(name)

    finished = []
    for name in p["pieces"]:
        ready(name)
    for name, steps in ((name, p["pieces"][name]) for name in finished):
        made = pieces.get(name)
        for number, step in enumerate(steps, 1):
            try:
                if "add" in step:
                    made = plus(made, [shape(s, True) for s in step["add"]])
                elif made is None:
                    raise Refused("a new piece starts with add")
                elif "cut" in step:
                    made = less(made, [shape(s, False) for s in step["cut"]])
                elif "keep" in step:
                    made = solid(made & plus(None, [shape(s, True) for s in step["keep"]]))
                elif "hollow" in step:
                    made = hollowed(made, step["hollow"], step.get("open"))
                elif "round" in step:
                    made = finish(made, step["round"], step.get("where", "top"))
                elif "bevel" in step:
                    made = finish(made, step["bevel"], step.get("where", "top"), True)
            except Refused as why:
                raise Refused(f"{name}, step {number}: {why}")
            except Exception as why:
                raise Refused(f"{name}, step {number} cannot be made: {type(why).__name__} {str(why)[:160]}")
        if made is not None:
            pieces[name] = made
    pieces = {name: made for name, made in ((name, loose(name, made)) for name, made in pieces.items()) if made is not None}
    if not pieces:
        raise Refused("nothing to build: leave shell on, or add shapes to a piece")
    pieces.update({name: milled(name, pieces[name]) for name in pieces if name in p["machined"]})
    names = list(pieces)
    placed = [(name, posed(pieces[name], one, (0, 0, 0))) for name in names for one in p["place"].get(name, [{}])]
    for name in names:
        if not watertight(pieces[name]):
            problems.append(f"{name} is not a sound solid")
    spans = [corners(made) for _, made in placed]
    met = {}
    for i, (a, one) in enumerate(placed):
        for j in range(i + 1, len(placed)):
            if any(spans[i][k] >= spans[j][k + 3] or spans[j][k] >= spans[i][k + 3] for k in range(3)):
                continue
            volume, where = common(one, placed[j][1])
            if volume > 0.05 and (a, placed[j][0]) not in met:
                met[(a, placed[j][0])] = True
                problems.append(f"{a} and {placed[j][0]} overlap by {near(volume)} mm³ at {where}")
    ways = []
    for o in p["openings"]:
        if not o.get("part"):
            continue
        (along, z), (w, h) = o["at"], o["plug"]
        a, b = o["face"], {"left": outside[0], "right": outside[3], "front": outside[1], "back": outside[4]}[o["side"]] + (20 if o["side"] in ("right", "back") else -20)
        a, b = sorted((a, b))
        way = block(along - w / 2, a, z - h / 2, along + w / 2, b, z + h / 2) if o["side"] in ("front", "back") else block(a, along - w / 2, z - h / 2, b, along + w / 2, z + h / 2)
        for name, one in placed:
            volume, where = common(one, way)
            if volume > 0.05:
                problems.append(f"{name} blocks the plug of {o['part']} at {where}")
    if "base" in pieces and p["drops"]:
        path = []
        start = 0
        for name, points, lower, upper, count in p["plates"] or [("the board", None, seat, 0, len(p["holes"]))]:
            plate = Outline({"points": points}) if points else outline
            drills = [tube(x, y, d, seat - 1, rim + 2) for x, y, d in p["holes"][start:start + count]]
            path.append((name, less(plate.slab(0, lower + 0.01, rim + 1), drills)))
            start += count
        path += [(name, block(a + 0.05, b + 0.05, max(c, floor), d - 0.05, e - 0.05, rim + 1)) for name, a, b, c, d, e, f in p["parts"] if a < x0 or b < y0 or d > x1 or e > y1]
        for name, way in path:
            volume, where = common(pieces["base"], way)
            if volume > 0.5:
                problems.append(f"{name} cannot be lowered into the base: it hits {where}")
except Refused as why:
    out.write(struct.pack("<I", 0) + json.dumps({"error": str(why)}).encode())
    out.close()
    sys.exit(0)

files = []
blobs = []
report.update({
    "pieces": {name: {"box": corners(many([one for other, one in placed if other == name])), "grams": near(made.volume * p["densities"].get(name, 1.24) * 1e-3), **({"copies": len(p["place"][name])} if name in p["place"] else {})} for name, made in pieces.items()},
    "levels": {name: near(z) for name, z in levels.items()} if shell["on"] else None,
    "notes": notes, "problems": problems,
})
cx, cy = p["center"]
colors = {name: bd.Color(*(int(tone[i:i + 2], 16) / 255 for i in (1, 3, 5))) for name, tone in p["colors"].items()}
with tempfile.TemporaryDirectory() as folder:
    for name, made in pieces.items():
        shown = [bd.Pos(cx, cy, p.get("world_z", t / 2)) * one for other, one in placed if other == name]
        tone = colors.get(name, bd.Color(0.93, 0.45, 0.20))
        for one in shown:
            one.color = tone
            one.label = name
        shown = bd.Compound(label=name, children=shown) if len(shown) > 1 else shown[0]
        flat = bd.Rot(180, 0, 0) * made if name == "lid" else made
        b = flat.bounding_box()
        flat = bd.Pos(-b.center().X, -b.center().Y, -b.min.Z) * flat
        for ext, export, item in (("step", bd.export_step, shown), ("stl", bd.export_stl, flat)):
            if ext == "stl" and name in p["bought"]:
                continue
            path = pathlib.Path(folder) / f"{name}.{ext}"
            if not export(item, str(path)):
                sys.exit(1)
            files.append([f"{name}.{ext}", path.stat().st_size])
            blobs.append(path.read_bytes())
report["files"] = files
head = json.dumps(report).encode()
out.write(struct.pack("<I", len(head)) + head)
for blob in blobs:
    out.write(blob)
out.close()
