"""usage: desktop_check.py <opens|update|bots|new> <folder of the new release> <folder of the previous release>

Uses the packaged Kelvin the way a person does, on a real desktop that nobody works on (a GitHub runner): it opens the window,
clicks and types, and leaves screenshots in ./shots. Read them: the exit code says only that the steps ran.
Only update needs the previous release. Each release folder holds its files and release.json from GitHub. Needs pyautogui and pillow.
"""
import glob, http.server, json, os, pathlib, shutil, socket, socketserver, subprocess, sys, tarfile, threading, time, zipfile
import pyautogui
from PIL import Image, ImageGrab

check, new_feed, old_feed = sys.argv[1], os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3])
system = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
version_of = lambda feed: json.load(open(f"{feed}/release.json"))["tag_name"].lstrip("v")
new = version_of(new_feed)
base = os.path.abspath("run")
shots, home = os.path.abspath("shots"), f"{base}/home"
os.makedirs(shots, exist_ok=True)
os.makedirs(f"{base}/tmp", exist_ok=True)
pyautogui.FAILSAFE = False
if system == "macos":
    home = os.path.expanduser("~")
settings = {"windows": f"{home}/kelvin/10.0", "macos": f"{home}/Library/Preferences/kelvin/10.0", "linux": f"{home}/.config/kelvin/10.0"}[system]
env = {key: value for key, value in os.environ.items() if not key.upper().startswith(("KELVIN", "KICAD", "CLAUDE", "ANTHROPIC", "GH_", "GITHUB_"))}
if system != "macos":
    env.update({"HOME": home, "USERPROFILE": home, "APPDATA": home, "LOCALAPPDATA": home, "TEMP": f"{base}/tmp", "TMP": f"{base}/tmp", "XDG_CONFIG_HOME": f"{home}/.config", "XDG_DATA_HOME": f"{home}/.local/share", "XDG_CACHE_HOME": f"{home}/.cache", "XDG_STATE_HOME": f"{home}/.local/state"})
os.makedirs(home, exist_ok=True)


def unpack(feed):
    where = f"{base}/{'apps' if system == 'macos' else 'install'}"
    shutil.rmtree(where, ignore_errors=True)
    os.makedirs(where)
    if system == "windows":
        zipfile.ZipFile(f"{feed}/Kelvin-windows-x64.zip").extractall(where)
        return f"{where}/Kelvin/Kelvin.exe", f"{where}/Kelvin/kelvin-cli.exe"
    if system == "linux":
        tarfile.open(f"{feed}/Kelvin-linux-x86_64.tar.xz").extractall(where, filter="tar")
        return f"{where}/Kelvin/kelvin", f"{where}/Kelvin/kelvin-cli"
    os.makedirs(f"{base}/mount", exist_ok=True)
    subprocess.run(["hdiutil", "attach", "-quiet", "-readonly", "-nobrowse", "-mountpoint", f"{base}/mount", f"{feed}/Kelvin-macos-arm64.dmg"], check=True)
    subprocess.run(["ditto", f"{base}/mount/Kelvin.app", f"{where}/Kelvin.app"], check=True)
    subprocess.run(["hdiutil", "detach", "-quiet", f"{base}/mount"], check=True)
    return f"{where}/Kelvin.app/Contents/MacOS/kelvin-app", f"{where}/Kelvin.app/Contents/MacOS/kelvin"


def set_up(**kelvin):
    os.makedirs(settings, exist_ok=True)
    for kind in ("sym", "fp", "design-block"):
        pathlib.Path(f"{settings}/{kind}-lib-table").write_text(f"({kind.replace('-', '_')}_lib_table (version 7))\n")
    pathlib.Path(f"{settings}/kicad_common.json").write_text(json.dumps({"meta": {"version": 4}, "do_not_show_again": {"data_collection_prompt": True, "update_check_prompt": True}}))
    pathlib.Path(f"{settings}/kicad.json").write_text("{}")
    pathlib.Path(f"{settings}/kelvin.json").write_text(json.dumps(kelvin))


def shot(name):
    if system == "macos":
        subprocess.run(["screencapture", "-x", f"{shots}/{system}-{check}-{name}.png"], check=True)
    else:
        ImageGrab.grab().save(f"{shots}/{system}-{check}-{name}.png")
    print("screenshot", name, flush=True)


def running():
    if system == "windows":
        found = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='kelvin-app.exe'\" | % { \"$($_.ProcessId)|$($_.ExecutablePath)\" }"], capture_output=True, text=True).stdout
    else:
        found = "\n".join(line.strip().replace(" ", "|", 1) for line in subprocess.run(["ps", "-axo", "pid=,args="], capture_output=True, text=True).stdout.splitlines() if "/kelvin-app" in line and base in line)
    return [line.split("|", 1) for line in found.splitlines() if "|" in line]


def start(program, *arguments, **extra):
    log = open(f"{shots}/{system}-{check}-app.log", "a")
    app = subprocess.Popen([program, *arguments], env={**env, **extra}, cwd=base, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    time.sleep(12)
    if system == "windows":
        import ctypes
        user = ctypes.windll.user32
        for window in pyautogui.getWindowsWithTitle("Kelvin"):
            user.ShowWindow(window._hWnd, 3)
    time.sleep(3)
    assert running(), "Kelvin is not running after 15 s"
    return app


def close_all():
    for pid, _ in running():
        subprocess.run(["taskkill", "/F", "/PID", pid] if system == "windows" else ["kill", "-9", pid], capture_output=True)


def at(x, y):
    width, height = pyautogui.size()
    pyautogui.click(x if x >= 0 else width + x, y if y >= 0 else height + y)
    time.sleep(1.5)


def dark_button(picture):
    """The middle of the lowest dark button, such as Restart now: its row of dark pixels appears above and below its label."""
    image = Image.open(picture).convert("RGB")
    width, height = image.size
    dark = image.convert("L").point(lambda value: 255 if value < 45 else 0).tobytes()
    runs = {}
    for y in range(height - 45 * (system == "windows")):
        row = dark[y * width:(y + 1) * width]
        x = row.find(255)
        while x >= 0:
            end = row.find(0, x)
            end = width if end < 0 else end
            if 80 <= end - x <= 130:
                runs.setdefault((x // 6, end // 6), []).append((y, x, end))
            x = row.find(255, end)
    tall = [rows for rows in runs.values() if 15 <= rows[-1][0] - rows[0][0] <= 40]
    assert tall, "no dark button in " + picture
    rows = max(tall, key=lambda rows: rows[-1][0])
    scale = width / pyautogui.size()[0]
    point = (rows[0][1] + rows[0][2]) / 2 / scale, (rows[0][0] + rows[-1][0]) / 2 / scale
    print("button at", point, flush=True)
    return point


def opens():
    shutil.rmtree(settings, ignore_errors=True)
    program, command = unpack(new_feed)
    said = subprocess.run([command, "version"], env=env, capture_output=True, text=True).stdout.strip()
    assert said == new, said
    start(program)
    shot("empty-settings")
    time.sleep(20)
    shot("later")
    assert running(), "Kelvin closed by itself"


def session(command):
    agent = subprocess.Popen([command, "mcp"], env=env, cwd=base, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    ask(agent, 1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "release-check", "version": "1"}})
    return agent


def ask(agent, number, method, params):
    agent.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params}) + "\n")
    agent.stdin.flush()
    while line := agent.stdout.readline():
        if json.loads(line).get("id") == number:
            return json.loads(line)["result"]
    raise AssertionError("the agent session ended")


def update():
    old = version_of(old_feed)
    program, command = unpack(old_feed)
    set_up(update={"checked": 0, "enabled": True, "install": True})
    agents = [] if os.environ.get("NO_AGENT") else [session(command) for _ in range(2)]
    start(program, KELVIN_UPDATE_SOURCE=new_feed, KELVIN_ALLOW_UPDATE_SOURCE="1")
    first = {pid for pid, _ in running()}
    where = f"{home}/Library/Caches/kelvin/updates/**/ready.json" if system == "macos" else f"{base}/install/Kelvin/state/{new}/ready.json"
    began = time.time()
    while not glob.glob(where, recursive=True):
        assert time.time() - began < 300, "the update was not ready after 300 s"
        time.sleep(1)
    time.sleep(6)
    shot("ready")
    at(*dark_button(f"{shots}/{system}-{check}-ready.png"))
    began = time.time()
    installed = lambda: subprocess.run([command, "version"], env=env, capture_output=True, text=True).stdout.strip()
    while time.time() - began < 150 and not (installed() == new and {pid for pid, _ in running()} - first):
        time.sleep(1)
    time.sleep(12)
    shot("after")
    now = running()
    print(f"{old} -> {installed()} after {time.time() - began:.0f} s, open: {now}", flush=True)
    if system != "macos":
        state = pathlib.Path(f"{base}/install/Kelvin/state")
        print("marks", sorted(path.name for path in state.glob("marks/*")), "log", [path.read_text(errors="replace")[-1500:] for path in state.glob("*.log")], flush=True)
    assert installed() == new and {pid for pid, _ in now} - first and not {pid for pid, _ in now} & first
    for agent in agents:
        assert ask(agent, 2, "tools/list", {})["tools"], "a connected session no longer answers"
    print(len(agents), "connected agent sessions still answer")


asked = []


class Server(http.server.ThreadingHTTPServer):
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        asked.append(json.loads(self.rfile.read(int(self.headers["content-length"]))))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        for delta, reason in (({"role": "assistant", "content": "The release check model answers: hello from the bot."}, None), ({}, "stop")):
            self.wfile.write(b"data: " + json.dumps({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [{"index": 0, "delta": delta, "finish_reason": reason}], "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}).encode() + b"\n\n")
        self.wfile.write(b"data: [DONE]\n\n")


def press_through(steps):
    for number, step in enumerate(steps.split(";")):
        kind, _, value = step.strip().partition(" ")
        if kind == "click":
            at(*(int(part) for part in value.split(",")))
        elif kind == "type":
            pyautogui.write(value, interval=0.03)
        elif kind == "key":
            pyautogui.hotkey(*value.split("+"))
        elif kind == "wait":
            time.sleep(float(value))
        time.sleep(1)
        shot(f"{number + 1:02}-{kind}")


def bots():
    program, _ = unpack(new_feed)
    set_up(update={"checked": int(time.time()), "enabled": False, "install": False})
    server = Server(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    config = f"{home}/.config/opencode/opencode.json"
    os.makedirs(os.path.dirname(config), exist_ok=True)
    pathlib.Path(config).write_text(json.dumps({"provider": {"local": {"npm": "@ai-sdk/openai-compatible", "options": {"baseURL": f"http://127.0.0.1:{server.server_port}/v1", "apiKey": "x"}, "models": {"m": {"name": "m", "tool_call": True}}}}, "model": "local/m"}))
    start(program)
    shot("open")
    press_through(os.environ["STEPS"])
    print("requests that reached the model:", len(asked), flush=True)
    assert asked, "the message did not reach the model"


def check_chat(program):
    if system != "macos":
        program, = glob.glob(f"{os.path.dirname(program)}/app-*/bin/kelvin-app" + (".exe" if system == "windows" else ""))

    def replay(name, scene, events, at):
        stem = f"{shots}/{system}-new-{name}"
        script = pathlib.Path(f"{base}/events.json")
        script.write_text(json.dumps(events))
        subprocess.run([program, "--scene", scene, "--script", str(script), "--size", "1100x720", "--scale", "1",
                        "--at", str(at), "--snap", stem + ".png", "--tree", stem + ".json"],
                       cwd=base, env={**env, "KELVIN_OFFLINE": "1"}, check=True, timeout=120)
        tree = json.loads(pathlib.Path(stem + ".json").read_text(encoding="utf-8"))
        return {item.get("key") for item in tree["elements"]}

    remove = [{"t": 0.35, "key": "bots-forget-b"}, {"t": 0.8, "focus": False}, {"t": 1.2, "focus": True}]
    pending = replay("switch", "desk-history", remove, 4.9)
    restored = replay("undo", "desk-history", remove + [{"t": 4.95, "key": "bots-restore"}], 6)
    expired = replay("expired", "desk-history", remove, 6)
    for keys in (pending, restored, expired):
        assert {"bots-chat-row-a", "bots-chat-row-c", "bots-chat-row-d"} <= keys
    assert "bots-restore" in pending and "bots-chat-row-b" not in pending
    assert "bots-restore" not in restored and "bots-chat-row-b" in restored
    assert "bots-restore" not in expired and "bots-chat-row-b" not in expired
    paste = [{"t": 0.4, "key": "bots-input"}, {"t": 0.6, "paste": {"png": f"{shots}/{system}-new-undo.png"}}]
    assert "agent-image-0" in replay("paste", "desk-list", paste, 3)

    bom, placement, gerbers = (pathlib.Path(base, filename) for filename in ("bom.csv", "placement.cpl", "front.zip"))
    bom.write_text("Reference,Value\nR38,47k\n", encoding="utf-8")
    placement.write_text("Ref,X,Y\nR38,12.5,18.2\n", encoding="utf-8")
    with zipfile.ZipFile(gerbers, "w") as archive:
        archive.writestr("board-F_Cu.gtl", "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.25*%\nD10*\nX1000000Y1000000D02*\nX3000000Y1000000D01*\nM02*\n")
    files = [str(path) for path in (bom, placement, gerbers)]
    replay("files", "desk-list", [{"t": 0.35, "key": "bot-row-projects"}, {"t": 0.9, "drop_files": {"paths": files, "key": "bots-input"}}], 4)
    draft = pathlib.Path(shots, f"{system}-new-files.json").read_text(encoding="utf-8")
    for value in ("R38,47k", "R38,12.5,18.2", "Gerber summary", "board-F_Cu.gtl"):
        assert value in draft, f"Missing from the Chief draft after dropping manufacturing files: {value}"


def check_import(cli):
    work = pathlib.Path(base, "import", "work")
    work.mkdir(parents=True, exist_ok=True)
    source = work.parent
    header = "|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0\n|RECORD=31|SHEETSTYLE=5\n"
    top = header
    for index, name in enumerate(["Left", "Right"]):
        x, owner = 100 + 300 * index, 1 + 3 * index
        top += (
            f"|RECORD=15|OWNERPARTID=-1|LOCATION.X={x}|LOCATION.Y=400|XSIZE=100|YSIZE=80|UNIQUEID=SHEET00{index}\n"
            f"|RECORD=32|OWNERINDEX={owner}|LOCATION.X={x}|LOCATION.Y=400|TEXT={name}\n"
            f"|RECORD=33|OWNERINDEX={owner}|LOCATION.X={x}|LOCATION.Y=390|TEXT=Child.SchDoc\n"
        )
    (source / "Top.SchDoc").write_text(top)
    (source / "Child.SchDoc").write_text(
        header + "|RECORD=1|LIBREFERENCE=OPA|PARTCOUNT=1|DISPLAYMODECOUNT=1|INDEXINSHEET=-1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=480|CURRENTPARTID=1|UNIQUEID=AAAAAAAA\n"
        "|RECORD=2|OWNERINDEX=1|OWNERPARTID=1|ELECTRICAL=4|PINCONGLOMERATE=33|PINLENGTH=20|LOCATION.X=300|LOCATION.Y=480|DESIGNATOR=1\n"
        "|RECORD=34|OWNERINDEX=1|OWNERPARTID=-1|LOCATION.X=300|LOCATION.Y=450|TEXT=U1|NAME=Designator\n"
    )
    (source / "A.PrjPcb").write_text("[Design]\nVersion=1.0\n[Document1]\nDocumentPath=Top.SchDoc\n[Document2]\nDocumentPath=Child.SchDoc\n")
    subprocess.run([cli, "import", "../A.PrjPcb", "--to", "out/P.kicad_pro"], env=env, cwd=work, check=True, timeout=45)
    subprocess.run([cli, "sch", "export", "netlist", "--output", "out/P.net", "out/P.kicad_sch"], env=env, cwd=work, check=True, timeout=45)
    netlist = (work / "out/P.net").read_text(encoding="utf-8")
    for side in ["Left", "Right"]:
        assert f'(ref "U1_{side}")' in netlist, f"Missing {side} sheet instance"
    print("Relative Altium project import preserved both sheet references", flush=True)


def check_editor_actions(app, project):
    escape = {"t": 0.5, "type": "key", "name": "Escape"}
    for name, scene, steps, expected in [
        ("symbol", "context-symbol", [escape, {"t": 0.85, "key": "inspector-open-Library Link"}], "sym-stage"),
        ("footprint", "context-symbol", [escape, {"t": 0.85, "key": "inspector-open-Footprint"}], "fp-stage"),
        ("actions", "context-symbol", [{"t": 0.77, "type": "key", "name": "k", "cmd": True, "code": "k"}], "part-actions-query"),
        ("resize", "desk-design", [{"t": 0.55, "type": "drag", "key": "bots-divider", "dx": -100, "dy": 0}, {"t": 1.25, "key": "bots-side-Schematic"}], "bots-divider"),
        ("question", "desk-question-plain", [], "bots-write-answer"),
        ("answered", "desk-question-plain", [{"t": 0.4, "key": "bots-write-answer"}, {"t": 0.95, "type": "type", "text": "Move L3"}, {"t": 1.65, "key": "bots-send"}], "bots-input"),
        ("history", "agent-bar-history", [], "history-chat-open"),
        ("queued", "desk-plan", [{"t": 0.6, "key": "bots-build"}], "queue-delete-2"),
        ("withdrawn", "desk-plan", [{"t": 0.6, "key": "bots-build"}, {"t": 1.65, "key": "queue-delete-2"}], "bots-build"),
    ]:
        script, tree = pathlib.Path(base, "steps.json"), pathlib.Path(base, "tree.json")
        script.write_text(json.dumps(steps))
        tree.unlink(missing_ok=True)
        command = [app, "--scene", scene, "--size", "1280x850", "--scale", "1", "--at", "3", "--script", script,
                   "--snap", f"{shots}/check-{name}.png", "--tree", tree]
        if scene == "desk-design" or not scene.startswith("desk-"):
            command.append(project)
        subprocess.run(command, env={**env, "KELVIN_OFFLINE": "1"}, timeout=90, check=True)
        keys = {entry.get("key") for entry in json.loads(tree.read_text(encoding="utf-8"))["elements"]}
        assert expected in keys, (name, expected)
        if name == "resize":
            elements = json.loads(tree.read_text(encoding="utf-8"))["elements"]
            chat = next(e["rect"] for e in elements if e.get("key") == "bots-main")
            canvas = next(e["rect"] for e in elements if e.get("key") == "canvas")
            assert 350 < chat[2] < 380 and abs(chat[0] + chat[2] - canvas[0]) < 1, (chat, canvas)
        if name == "answered":
            assert "bots-question" not in keys and "Move L3" in tree.read_text(encoding="utf-8")
        if name == "withdrawn":
            assert "queue-delete-2" not in keys
        print("Verified", name, expected, flush=True)


def new_things():
    program, cli = unpack(new_feed)
    root = subprocess.check_output([cli, "--help"], env=env, timeout=30, text=True)
    crew = subprocess.check_output([cli, "crew", "--help"], env=env, timeout=30, text=True)
    assert "kelvin crew --help" in root and "kelvin crew agree CREW" in crew
    check_import(cli)
    check_chat(program)
    set_up(update={"checked": int(time.time()), "enabled": False, "install": False})
    project = f"{base}/project"
    shutil.rmtree(project, ignore_errors=True)
    share = f"{os.path.dirname(program)}/.." if system == "macos" else glob.glob(f"{os.path.dirname(program)}/app-*")[0]
    demo, = glob.glob(f"{share}/**/demos/pic_programmer", recursive=True)
    shutil.copytree(demo, project)
    text = lambda kind: "".join(pathlib.Path(path).read_text(encoding="utf-8") for path in sorted(glob.glob(f"{project}/*.{kind}")))
    app = program if system == "macos" else f"{share}/bin/kelvin-app" + (".exe" if system == "windows" else "")
    check_editor_actions(app, f"{project}/pic_programmer.kicad_pro")
    polygons = text("kicad_pcb").count("(gr_poly")
    start(program, f"{project}/pic_programmer.kicad_pro")
    shot("open")
    press_through(os.environ["STEPS"])
    print("symbols with the typed value", text("kicad_sch").count("CHECKED-034"), "polygons", polygons, "->", text("kicad_pcb").count("(gr_poly"), flush=True)
    assert "CHECKED-034" in text("kicad_sch"), "the value typed in the BOM was not saved"
    assert text("kicad_pcb").count("(gr_poly") > polygons, "the shaped trace was not saved"
    if system == "linux":
        close_all()
        plain, = glob.glob(f"{os.path.dirname(program)}/app-*/bin/kelvin")
        subprocess.run(["script", "-qec", plain, "/dev/null"], env=env, check=True, timeout=20)
        time.sleep(8)
        shot("plain-kelvin")
        assert running(), "plain kelvin did not open the app"


try:
    {"opens": opens, "update": update, "bots": bots, "new": new_things}[check]()
    print(system, check, "ok", flush=True)
finally:
    shot("end")
    close_all()
