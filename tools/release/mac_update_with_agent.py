"""usage: mac_update_with_agent.py <built kelvin> <folder with a release>

Updates a private copy of Kelvin.app to the signed release in the folder while an agent session (`kelvin mcp`) is connected.
The folder holds release.json (the GitHub API reply), Kelvin-macos-arm64.dmg, SHA256SUMS and SHA256SUMS.sig.
"""
import fcntl, json, os, plistlib, shutil, subprocess, sys, tempfile, time

built, release = sys.argv[1], os.path.abspath(sys.argv[2])
new = json.load(open(f"{release}/release.json"))["tag_name"].lstrip("v")
base = os.path.realpath(tempfile.mkdtemp(prefix="kelvin-update-"))
home, app = f"{base}/home", f"{base}/apps/Kelvin.app"
os.makedirs(home)
os.makedirs(f"{base}/mount")
subprocess.run(["hdiutil", "attach", "-nobrowse", "-readonly", "-noautoopen", "-quiet", "-mountpoint", f"{base}/mount", f"{release}/Kelvin-macos-arm64.dmg"], check=True)
subprocess.run(["ditto", f"{base}/mount/Kelvin.app", app], check=True)
subprocess.run(["hdiutil", "detach", "-quiet", f"{base}/mount"], check=True)
kelvin = f"{app}/Contents/MacOS/kelvin"
plist = f"{app}/Contents/Info.plist"
shutil.copy2(built, kelvin)
version = lambda: plistlib.load(open(plist, "rb"))["CFBundleShortVersionString"]
old = "0.2.0"
info = plistlib.load(open(plist, "rb"))
info["CFBundleShortVersionString"] = old
plistlib.dump(info, open(plist, "wb"))
subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
env = {"HOME": home, "PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "TMPDIR": base, "KELVIN_UPDATE_SOURCE": release, "KELVIN_ALLOW_UPDATE_SOURCE": "1", "KELVIN_UPDATE_RUNNING_VERSION": old}


def session():
    return subprocess.Popen([kelvin, "mcp"], env=env, cwd=base, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)


def ask(agent, number, method, params):
    agent.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params}) + "\n")
    agent.stdin.flush()
    while True:
        line = agent.stdout.readline()
        assert line, "the agent session ended"
        if json.loads(line).get("id") == number:
            return json.loads(line)


def update():
    done = subprocess.run([kelvin, "update", "--install", "--relaunch"], env=env, cwd=base, capture_output=True, text=True)
    print(done.returncode, done.stdout, done.stderr)
    return done


def opened():
    found = subprocess.run(["pgrep", "-f", f"{app}/Contents/MacOS/kelvin-app"], capture_output=True, text=True).stdout.split()
    return [pid for pid in found if "--version" not in subprocess.run(["ps", "-o", "command=", "-p", pid], capture_output=True, text=True).stdout]


def log():
    for folder, _, files in os.walk(f"{home}/Library/Caches"):
        if "helper.log" in files:
            return open(f"{folder}/helper.log").read()
    return ""


agents = [session() for _ in range(3)]
try:
    start = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "update-test", "version": "1"}}
    for agent in agents:
        assert "result" in ask(agent, 1, "initialize", start)
    with open(f"{base}/apps/.Kelvin.app.lock", "w") as window:
        fcntl.flock(window, fcntl.LOCK_SH)
        refused = update()
        assert refused.returncode == 1 and "open in another window" in refused.stderr, "a second window is named before anything closes"
        assert version() == old
    began = time.time()
    assert update().returncode == 0
    while time.time() - began < 180 and not (version() == new and opened()):
        time.sleep(1)
    print(log(), f"{old} -> {version()} after {time.time() - began:.0f} s, open: {opened()}", sep="\n")
    assert version() == new, "the update installs while agents are connected"
    assert opened(), "Kelvin opens again"
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    for agent in agents:
        assert ask(agent, 2, "tools/list", {})["result"]["tools"], "a connected session still answers after the update"
    print("ok")
finally:
    for agent in agents:
        agent.kill()
    for pid in opened():
        os.kill(int(pid), 9)
    shutil.rmtree(base, ignore_errors=True)
