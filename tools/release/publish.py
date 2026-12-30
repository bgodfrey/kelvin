"""usage: publish.py <version> [--check]

Publishes the draft release v<version>, and only this script publishes one. It refuses until
docs/release/<version>-tested.tsv has a passed row for every check on Windows, macOS and Linux, made with the exact
packages of the draft. --check stops before the publishing.

EXCEPTIONS holds the checks that the owner allowed one named version to skip. Only the owner adds one.

A row: system, check, sha256 of the tested package, "passed", evidence (a run link or the path of a screenshot).
"""
import json, os, subprocess, sys

PACKAGES = {"windows": "Kelvin-windows-x64.zip", "macos": "Kelvin-macos-arm64.dmg", "linux": "Kelvin-linux-x86_64.tar.xz"}
CHECKS = {
    "opens": "the packaged app opens on a real desktop from an empty settings folder",
    "bots": "the Bots screen finds each agent program, answers one message and opens no other window",
    "update-with-agent": "the previous release updates to this one while an agent session is connected, and opens again",
    "new": "every feature and fix of the What's new list was used once in the packaged app",
}
EXCEPTIONS = {
    ("0.3.1", "macos", "update-with-agent"): "0.3.0's own updater stops when an agent is connected (#229), so no 0.3.1 package can pass; the owner allowed it on 2026-12-29 and the release notes say to close the agents first",
}

version = sys.argv[1]
releases = json.loads(subprocess.run(["gh", "api", "repos/hridaya423/kelvin/releases?per_page=20"], check=True, capture_output=True, text=True).stdout)
release = next((release for release in releases if release["tag_name"] == f"v{version}"), None)
if not release:
    sys.exit(f"there is no release or draft v{version}")
digests = {asset["name"]: (asset.get("digest") or "").removeprefix("sha256:") for asset in release["assets"]}
path = os.path.join(os.path.dirname(os.path.abspath(__file__)), f"../../docs/release/{version}-tested.tsv")
rows = [line.rstrip("\n").split("\t") for line in open(path)] if os.path.exists(path) else []
missing = []
for system, package in PACKAGES.items():
    for check, meaning in CHECKS.items():
        if reason := EXCEPTIONS.get((version, system, check)):
            print(f"{system} {check}: not passed, allowed for {version} only: {reason}")
            continue
        found = [row for row in rows if len(row) == 5 and row[:2] == [system, check]]
        if not digests.get(package):
            missing.append(f"{system}: the draft has no {package}")
            break
        if not any(row[2] == digests[package] and row[3] == "passed" and row[4].strip() for row in found):
            stale = " (the row is for another package)" if found and all(row[2] != digests[package] for row in found) else ""
            missing.append(f"{system} {check}{stale}: {meaning}")
if missing:
    sys.exit("v" + version + " is not released. Not tested:\n- " + "\n- ".join(missing))
skipped = sum(key[0] == version for key in EXCEPTIONS)
print(f"v{version}: {len(PACKAGES) * len(CHECKS) - skipped} checks passed on the packages of the draft, {skipped} allowed by the owner")
if "--check" not in sys.argv:
    subprocess.run(["gh", "release", "edit", f"v{version}", "-R", "hridaya423/kelvin", "--draft=false", "--latest"], check=True)
