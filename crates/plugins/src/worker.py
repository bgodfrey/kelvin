import os
import sys

CACHES = ()
if getattr(sys, "pycache_prefix", None) and sys.implementation.cache_tag:
    tagged = os.path.join(sys.pycache_prefix, sys.implementation.cache_tag)
    CACHES = (sys.pycache_prefix, tagged)
    sys.pycache_prefix = os.environ["PYTHONPYCACHEPREFIX"] = tagged

import importlib.abc
import importlib.util
import io
import json
import queue
import shutil
import struct
import tempfile
import threading
import time
import traceback

LIMIT = 64 * 1024 * 1024

to_host = os.fdopen(os.dup(1), "wb")
sending = threading.Lock()
from_host = os.dup(0)
inbox = queue.SimpleQueue()
os.dup2(2, 1)
sys.stdin = open(os.devnull)
os.dup2(sys.stdin.fileno(), 0)


def plain(value):
    if isinstance(value, (set, tuple, frozenset)):
        return list(value)
    if hasattr(value, "tolist"):
        return value.tolist()
    if hasattr(value, "item"):
        return value.item()
    raise TypeError(f"a {type(value).__name__} is not plain data")


def send(message):
    data = json.dumps(message, default=plain, allow_nan=False).encode()
    if len(data) > LIMIT:
        raise ValueError(f"a message of {len(data)} bytes is above the limit of {LIMIT}")
    with sending:
        to_host.write(struct.pack(">I", len(data)) + data)
        to_host.flush()


def read(size):
    data = bytearray()
    while len(data) < size:
        part = os.read(from_host, size - len(data))
        if not part:
            os._exit(0)
        data += part
    return bytes(data)


def listen():
    while True:
        inbox.put(read(struct.unpack(">I", read(4))[0]))


def receive():
    return json.loads(inbox.get())


class Log(io.TextIOBase):
    def __init__(self):
        self.pending = ""

    def write(self, text):
        start = 0
        while True:
            end = text.find("\n", start)
            stop = len(text) if end < 0 else end
            self.pending += text[start:min(stop, start + 2000 - len(self.pending))]
            if end < 0:
                break
            send({"log": self.pending})
            self.pending = ""
            start = end + 1
        return len(text)

    def finish(self):
        if self.pending:
            send({"log": self.pending})
            self.pending = ""


class KelvinError(Exception):
    def __init__(self, failure):
        self.error = failure.get("error", "")
        self.target = failure.get("target", "")
        self.cause = failure.get("cause", "")
        self.hint = failure.get("hint", "")
        for key in ("reason", "operation", "effects", "problems", "total", "candidates", "next", "stop"):
            setattr(self, key, failure.get(key))
        target = f" ({self.target})" if self.target else ""
        super().__init__(f"{self.error}{target}: {self.cause}")


def length(name, value, unit, scale):
    nanometres = round(value * scale)
    if abs(nanometres) > 2147483647:
        raise KelvinError({
            "error": "bad arguments", "target": f"kelvin.{name}",
            "cause": f"{value} {unit} is outside the coordinate range of ±2147483647 nm",
            "hint": f"{name} takes {unit}; a value that is in nanometres already needs no conversion",
        })
    return nanometres


def mm(value):
    return length("mm", value, "mm", 1_000_000)


def mil(value):
    return length("mil", value, "mil", 25_400)


def to_mm(value):
    return value / 1_000_000


def to_mil(value):
    return value / 25_400


class Drc:
    path = "kelvin.drc"

    def __init__(self, call):
        self._call = call

    def __call__(self, **options):
        return self._call("report", {"check": "drc", "options": options})

    def local(self, **options):
        return self._call("drc_local", options)


class Board:
    path = "kelvin.board"

    def __init__(self, call):
        self._call = call

    def outline(self):
        return self._call("outline")

    def zones_at(self, points):
        return self._call("zones_at", {"points": points})

    def stitch_plan(self, **options):
        return self._call("stitch_plan", options)

    def opens(self, net=None, *, nets=None, start=0, limit=12):
        if isinstance(net, (tuple, list)) and nets is None:
            net, nets = None, net
        args = {"from": start, "limit": limit}
        if net is not None:
            args["net"] = net
        if nets is not None:
            args["nets"] = nets
        result = self._call("query", {"name": "board.ratsnest", "args": args})
        for edge in result["edges"]:
            del edge["visible"]
            for end in (edge["source"], edge["target"]):
                end["at_mm"] = [v / 1e6 for v in end.pop("at")]
                if end.get("pad"):
                    del end["id"]
        return result

    def pours(self, net):
        return self._call("pours", {"net": net})


class Export:
    path = "kelvin.export"

    def __init__(self, call):
        self._call = call

    def fab(self, **options):
        return self._call("export_fab", options)

    def ibom(self, **options):
        return self._call("export_ibom", options)

    def model(self, **options):
        return self._call("export_model", options)

    def render3d(self, **options):
        return self._call("export_render3d", options)

    def layers(self, **options):
        if isinstance(options.get("layers"), str):
            options["layers"] = [options["layers"]]
        return self._call("export_layers", options)


class Fab:
    path = "kelvin.fab"

    def __init__(self, call):
        self._call = call

    def __call__(self, **options):
        return self._call("export_fab", {"house": "kicad", **options})

    def check(self, **options):
        return self._call("fab_check", options)


class Lib:
    path = "kelvin.lib"

    def __init__(self, call):
        self._call = call

    def find(self, text, **options):
        return self._call("lib_find", {"text": text, **options})

    def symbol(self, id, **options):
        return self._call("lib_symbol", {"id": id, **options})

    def footprint(self, id):
        return self._call("lib_footprint", {"id": id})

    def pick(self, need):
        return self._call("lib_pick", {"need": need})

    def libraries(self, match=None, **options):
        return self._call("lib_libraries", options if match is None else {"match": match, **options})


class Measure:
    path = "kelvin.measure"

    def __init__(self, call):
        self._call = call

    def __call__(self, a, b, **options):
        return self._call("measure", {"a": a, "b": b, **options})

    def neck(self, net, **options):
        return self._call("measure_neck", {"net": net, **options})

    def coverage(self, **options):
        return self._call("measure_coverage", options)


class Sim:
    path = "kelvin.sim"

    def __init__(self, call):
        self._call = call

    def run(self, **options):
        return self._call("sim_run", options)


class Blender:
    path = "kelvin.blender"

    def __init__(self, call):
        self._call = call

    def open(self, **options):
        return self._call("blender_open", options)


class Parts:
    path = "kelvin.parts"

    def __init__(self, call):
        self._call = call

    def search(self, query, limit=None):
        args = {"query": query} if limit is None else {"query": query, "limit": limit}
        return self._call("query", {"name": "part.search", "args": args})

    def import_(self, **options):
        return self._call("part_import", options)

    def import_zip(self, **options):
        return self._call("part_zip", options)

    def spec_from_datasheet(self, **options):
        return self._call("datasheet", options)

    datasheet = spec_from_datasheet

    def create(self, **options):
        return self._call("part_create", options)


class Panel:
    path = "kelvin.panel"

    def __init__(self, call):
        self._call = call

    def plan(self, **options):
        return self._call("panel_plan", options)

    def write(self, **options):
        return self._call("panel_write", options)


class Kelvin:
    path = "kelvin"
    KelvinError = KelvinError
    mm = staticmethod(mm)
    mil = staticmethod(mil)
    to_mm = staticmethod(to_mm)
    to_mil = staticmethod(to_mil)

    def __init__(self):
        self.board = Board(self._call)
        self.export = Export(self._call)
        self.blender = Blender(self._call)
        self.parts = Parts(self._call)
        self.panel = Panel(self._call)
        self.drc = Drc(self._call)
        self.fab = Fab(self._call)
        self.lib = Lib(self._call)
        self.measure = Measure(self._call)
        self.sim = Sim(self._call)

    def _call(self, op, args=None):
        send({"call": op, "args": args or {}})
        reply = receive()
        if "err" in reply:
            raise KelvinError(reply["err"])
        return reply["ok"]

    def query(self, name, args=None, **named):
        return self._call("query", {"name": name, "args": {**(args or {}), **named}})

    def apply(self, calls, args=None, preview=False):
        if isinstance(calls, str):
            calls = [{"command": calls, "args": args or {}}]
        elif isinstance(calls, dict):
            calls = [calls]
        return self._call("apply", {"calls": list(calls), "preview": preview})

    def attempt(self, body):
        mark = self._call("mark")
        try:
            value = body()
        except KelvinError as error:
            self._call("rewind", {"mark": mark})
            return {"ok": False, "error": error}
        except BaseException:
            self._call("rewind", {"mark": mark})
            raise
        if value is False:
            self._call("rewind", {"mark": mark})
            return {"ok": False, "value": value}
        self._call("release", {"mark": mark})
        return {"ok": True, "value": value}

    def summary(self, of=None):
        return self._call("summary", {} if of is None else {"of": of})

    def find(self, kind=None, **query):
        return self._call("find", query if kind is None else {"kind": kind, **query})

    def connections(self, **options):
        return self._call("connections", options)

    def item(self, id):
        if isinstance(id, (list, tuple)):
            return [self.item(one) for one in id]
        return self._call("item", {"id": id})

    def rules(self):
        return self._call("rules")

    def review(self, **options):
        return self._call("review", options)

    def datasheet(self, **options):
        return self._call("datasheet_read", options)

    def checkpoint(self, name):
        return self._call("checkpoint", {"name": name})

    def changes(self, since=None):
        return self._call("changes", {} if since in (None, "disk") else {"since": since})

    def try_copper(self, **request):
        return self._call("try_copper", request)

    def try_labels(self, candidates=None, labels=None, **options):
        """try_labels(candidates=[[{"layer": "F.SilkS", "text": "IN", "at": [kelvin.mm(1), kelvin.mm(2)]}]])
        or try_labels(labels=[{"text": "OUT", "layer": "F.SilkS", "positions_mm": [[10, 5], [10, 8]]}])"""
        def add(arguments):
            return {"command": "board.add_text", "args": arguments}

        def bad(cause):
            return KelvinError({"error": "bad arguments", "target": "kelvin.try_labels", "cause": cause, "hint": Kelvin.try_labels.__doc__})

        if (candidates is None) == (labels is None):
            raise bad("give candidates (complete layouts) or labels (positions per label), one of the two")
        if labels is None:
            return self._call("try_labels", {**options, "candidates": [[add(arguments) for arguments in layout] for layout in candidates]})
        choices = []
        for label in labels:
            arguments = dict(label)
            positions = arguments.pop("positions_mm", None)
            if not positions or "at" in arguments:
                raise bad("each label needs positions_mm instead of at")
            choices.append([add({**arguments, "at": [mm(x), mm(y)]}) for x, y in positions])
        return self._call("label_positions", {**options, "candidates": choices})

    def near(self, place, **options):
        return self._call("near", {**options, "place": place})

    def documents(self):
        return self.query("summary")["documents"]

    def items(self, **filter):
        return self._call("items", filter)

    def footprints(self, refs=None):
        return self._call("parts", {"kind": "footprint", "refs": refs})

    def symbols(self, refs=None):
        return self._call("parts", {"kind": "symbol", "refs": refs})

    def footprint(self, ref):
        hits = self.footprints(ref)
        if len(hits) != 1:
            raise KelvinError({"error": "bad arguments", "target": "kelvin.footprint", "cause": f"{ref!r} names {len(hits)} footprints"})
        return hits[0]

    def nets(self):
        return self.query("nets")["nets"]

    def layers(self):
        return self.query("layers")

    def pads(self, refs=None):
        return self._call("pads", {"refs": refs})

    def properties(self, id):
        return self._call("properties", {"id": id})

    def erc(self, **options):
        return self._call("report", {"check": "erc", "options": options})

    def selection(self):
        return self._call("selection")

    def plugins(self):
        return self._call("plugins")

    def plugin(self, id, params=None):
        return self._call("plugin", {"id": id, "params": params})

    def commands(self, filter=""):
        return self._call("commands", {"filter": filter})

    def help(self, name):
        return self._call("help", {"name": name})

    def log(self, *values):
        print(*values)


kelvin = Kelvin()


def offline():
    import socket

    def refused(*args, **named):
        target = next((str(arg) for arg in args if isinstance(arg, (tuple, str))), "")
        send({"refused": target})
        raise OSError("network access is off (KELVIN_OFFLINE=1 or a scene run)")

    socket.socket.connect = refused
    socket.socket.connect_ex = refused
    socket.socket.sendto = refused
    socket.create_connection = refused
    socket.getaddrinfo = refused


SCHEMATIC = 1
UNIMPLEMENTED = 8
ON_THE_SERVER_ONLY = {
    "GetSelection", "AddToSelection", "RemoveFromSelection", "ClearSelection", "GetVisibleLayers", "SetVisibleLayers",
    "GetActiveLayer", "SetActiveLayer", "GetBoardEditorAppearanceSettings", "SetBoardEditorAppearanceSettings",
}


def changed(kind, path):
    if preview_root and os.path.normcase(os.path.realpath(path)).startswith(preview_root):
        return
    send({kind: os.fsencode(path).decode("utf-8", "replace")})


def no_effect(client, command, reply, error):
    name = command.DESCRIPTOR.name
    header = getattr(command, "header", None)
    schematic = header is not None and header.document.type == SCHEMATIC
    if error is not None:
        if name == "HitTest" and schematic and getattr(error, "code", None) is not None:
            return "HitTest on a schematic tested nothing: it always answers that the item is not there"
        if getattr(error, "code", None) != UNIMPLEMENTED:
            return None
        if name == "RefillZones" and len(command.zones):
            return "RefillZones with a zone list filled nothing; send it without zones to refill every zone"
        if name in ("RunAction", "InteractiveMoveItems"):
            return f"{name} did nothing: this server has no editor"
        return None
    if name == "ParseAndCreateItemsFromString" and not len(reply.created_items):
        return f"{name} created nothing (KiCad 10.0.8 does not implement it); use CreateItems"
    if name == "DeleteItems" and schematic:
        return "DeleteItems on a schematic deleted nothing and answered that each item does not exist"
    if name in ON_THE_SERVER_ONLY and getattr(client, "kelvin_headless", False):
        return f"{name}: this run has no editor, so selection and view state exist only in the memory of its `kelvin api serve`"
    return None


def watch_requests(module):
    client = module.KiCadClient
    request = client.send
    told = set()

    def tell(*seen):
        try:
            line = no_effect(*seen)
            if line and line not in told:
                told.add(line)
                send({"warning": line})
        except Exception:
            traceback.print_exc()

    def watched(self, command, *args, **named):
        try:
            reply = request(self, command, *args, **named)
        except Exception as error:
            tell(self, command, None, error)
            raise
        tell(self, command, reply, None)
        return reply

    client.send = watched


def watch_sessions(module):
    session = module.Session
    start = session.__init__

    def started(self, *args, **named):
        start(self, *args, **named)
        if self.process is not None:
            self.client.kelvin_headless = True

    session.__init__ = started


class Watch(importlib.abc.MetaPathFinder):
    hooks = {
        "pcbnew._files": lambda module: module.listen(changed),
        "pcbnew._session": watch_sessions,
        "kipy.client": watch_requests,
    }

    def find_spec(self, name, path=None, target=None):
        hook = self.hooks.get(name)
        if hook is None:
            return None
        others = (finder.find_spec(name, path, target) for finder in sys.meta_path if finder is not self and hasattr(finder, "find_spec"))
        spec = next((found for found in others if found is not None), None)
        if spec is None or not hasattr(spec.loader, "exec_module"):
            return spec
        execute = spec.loader.exec_module

        def executed(module):
            execute(module)
            if module.__name__ == name:
                try:
                    hook(module)
                except Exception:
                    traceback.print_exc()

        spec.loader.exec_module = executed
        return spec


def forget_cached(directory):
    for folder in {os.path.abspath(directory), os.path.realpath(directory)}:
        if folder[1:2] == ":":
            folder = folder[2:]
        for cache in CACHES:
            mirrored = os.path.join(cache, folder.lstrip(os.sep + (os.altsep or "")))
            if mirrored.startswith(os.path.join(cache, "")):
                shutil.rmtree(mirrored, ignore_errors=True)


def load(directory, entry):
    forget_cached(directory)
    path = os.path.join(directory, entry)
    spec = importlib.util.spec_from_file_location("kelvin_plugin", path)
    if spec is None:
        raise ImportError(f"{entry} is not a Python file")
    module = importlib.util.module_from_spec(spec)
    module.kelvin = kelvin
    with open(path, "rb") as source:
        exec(compile(source.read(), path, "exec"), module.__dict__)
    return module


JS_ONLY = {
    "kelvin.setup": 'read with kelvin.rules() and kelvin.query("board.setup"); write with kelvin.apply',
    "kelvin.inspect": "call kelvin.drc(), kelvin.erc() and kelvin.review()",
    "kelvin.build": "call kelvin.apply with the list of commands",
    "kelvin.brief": "return the value from run",
    "kelvin.shape": 'call kelvin.apply("item.replace", ...)',
    "kelvin.lib.create": 'call kelvin.apply with "footprint.new" and "lib_symbol.from_pins"',
    "kelvin.lib.resolve": "call kelvin.lib.find(text) for each part",
    "kelvin.board.pour": 'call kelvin.apply("board.add_zone", ...) for each layer, then kelvin.apply("zone.fill")',
    "kelvin.board.set_outline": 'delete the Edge.Cuts shapes with "item.delete", then call kelvin.apply("board.add_rectangle", {"layer": "Edge.Cuts", "start": [x1, y1], "end": [x2, y2]})',
}


def missing_method(error):
    owner = getattr(getattr(error, "obj", None), "path", None)
    name = getattr(error, "name", None)
    if not isinstance(owner, str) or not owner.startswith("kelvin") or not name:
        return ""
    snake = "".join(f"_{letter.lower()}" if letter.isupper() else letter for letter in name)
    if snake != name and hasattr(error.obj, snake):
        return f"the Python name is {owner}.{snake}"
    there = JS_ONLY.get(f"{owner}.{snake}")
    if there:
        return f"{owner}.{snake} is in JavaScript plugins only; {there}"
    return f"{owner} has: " + ", ".join(sorted(known for known in dir(error.obj) if not known.startswith("_") and known not in ("path", "KelvinError")))


def hint_for(error):
    said = getattr(error, "kelvin_hint", None)
    if said:
        return said
    if isinstance(error, AttributeError):
        return missing_method(error)
    if isinstance(error, RuntimeError) and "kelvin api serve did not print its socket" in str(error) and "is open in Kelvin" in str(error):
        return "Use the kelvin argument to read and edit the board of this run, for example kelvin.footprints(). LoadBoard starts a separate editor and needs a different, closed project."
    if not isinstance(error, ModuleNotFoundError):
        return ""
    module = (error.name or "").split(".")[0]
    install = f'"{sys.executable}" -m pip install'
    if module in ("kipy", "google", "pynng"):
        return f"pcbnew needs kicad-python in this Python: run {install} kicad-python, or set KELVIN_PYTHON to a Python that has it"
    if module == "pcbnew":
        return "set KELVIN_PCBNEW_PATH to the folder that holds Kelvin's pcbnew package"
    return f"install the module for {sys.executable} ({install} NAME), or set KELVIN_PYTHON to a Python that has it"


def failure(directory, error):
    if isinstance(error, SyntaxError) and error.filename:
        frames = [(error.filename, error.lineno, (error.text or "").strip())]
    else:
        frames = [(frame.filename, frame.lineno, (frame.line or "").strip()) for frame in traceback.extract_tb(error.__traceback__)]
    inside = os.path.join(os.path.realpath(directory), "")
    own = [frame for frame in frames if not frame[0].startswith("<") and os.path.realpath(frame[0]).startswith(inside)]
    place, line = "", ""
    if own:
        path, number, text = own[-1]
        place = f"{os.path.basename(path)}:{number}"
        line = f"\n  at line: {text}" if text else ""
    if isinstance(error, KelvinError):
        target = ", ".join(part for part in (error.target, place) if part)
        return {"error": error.error, "target": target, "cause": error.cause + line, "hint": error.hint}
    if isinstance(error, SystemExit):
        return {"error": "the plugin called exit", "target": place, "cause": f"exit({error.code!r}){line}", "hint": "return a value from run, or raise an exception"}
    message = error.msg if isinstance(error, SyntaxError) else str(error)
    return {"error": type(error).__name__, "target": place, "cause": message + line, "hint": hint_for(error)}


def preview(scratch):
    global preview_root
    preview_root = os.path.normcase(os.path.join(os.path.realpath(scratch), "")) if scratch else None
    os.environ.pop("KELVIN_PREVIEW", None)
    if scratch:
        tempfile.tempdir = scratch
        for name in ("KELVIN_PREVIEW", "TMPDIR", "TEMP", "TMP"):
            os.environ[name] = scratch


def main():
    if not CACHES:
        sys.dont_write_bytecode = True
    if os.environ.get("KELVIN_OFFLINE") == "1":
        offline()
    directory = sys.argv[1]
    sys.path.insert(0, directory)
    log = Log()
    sys.stdout = sys.stderr = log
    threading.Thread(target=listen, daemon=True).start()
    run = receive()["run"]
    if "seconds" in run:
        os.environ["KELVIN_RUN_DEADLINE"] = repr(time.time() + run["seconds"])
    preview(run.get("preview"))
    sys.meta_path.insert(0, Watch())
    try:
        module = load(directory, run["entry"])
        main_function = getattr(module, "run", None)
        if not callable(main_function):
            raise AttributeError(f"{run['entry']} defines no function run(kelvin, params)")
        value = main_function(kelvin, run["params"])
        log.finish()
        send({"done": value})
    except BaseException as error:
        log.finish()
        send({"error": failure(directory, error)})


main()
