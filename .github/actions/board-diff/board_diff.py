import base64
import hashlib
import json
import os
import platform
import posixpath
import re
import subprocess
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

RELEASES = "https://github.com/hridaya423/kelvin/releases"
ARCHIVE = "Kelvin-linux-x86_64.tar.xz"
MARKER = "<!-- kelvin-board-diff -->"
BRANCH = "kelvin-board-pictures"
MOST_FILES = 20
MOST_ROWS = 15
EMPTY = {
    ".kicad_pcb": '(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0"))\n',
    ".kicad_sch": '(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "00000000-0000-0000-0000-000000000001") (paper "A4"))\n',
}


def fail(message):
    print(f"::error::{' '.join(message.split())}")
    sys.exit(1)


def git(*args):
    done = subprocess.run(["git", "-c", "core.quotePath=false", *args], capture_output=True)
    return done.stdout.decode("utf-8", "surrogateescape") if done.returncode == 0 else None


def download(url, to):
    try:
        with urllib.request.urlopen(url, timeout=300) as response, open(to, "wb") as out:
            while chunk := response.read(1 << 20):
                out.write(chunk)
    except (urllib.error.URLError, OSError) as error:
        fail(f"Could not download {url}: {error}. Check the version input.")


def install(folder):
    if os.environ.get("KELVIN_BIN"):
        return os.environ["KELVIN_BIN"]
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        fail("This action runs on Linux x86_64 runners. Set runs-on: ubuntu-latest.")
    version = os.environ.get("KELVIN_VERSION") or "latest"
    if version != "latest" and not re.fullmatch(r"v?\d+\.\d+\.\d+", version):
        fail('The version input must be "latest" or a release number such as 0.2.6.')
    releases = os.environ.get("KELVIN_RELEASES", RELEASES)
    base = f"{releases}/latest/download" if version == "latest" else f"{releases}/download/v{version.removeprefix('v')}"
    download(f"{base}/SHA256SUMS", folder / "SHA256SUMS")
    download(f"{base}/{ARCHIVE}", folder / ARCHIVE)
    sums = dict(line.split()[::-1] for line in (folder / "SHA256SUMS").read_text().splitlines() if line.strip())
    with open(folder / ARCHIVE, "rb") as archive:
        found = hashlib.file_digest(archive, "sha256").hexdigest()
    if sums.get(ARCHIVE) != found:
        fail(f"{ARCHIVE} does not match the checksum in the release's SHA256SUMS. Nothing was run.")
    with tarfile.open(folder / ARCHIVE) as archive:
        archive.extractall(folder, filter="data")
    return str(folder / "Kelvin" / "kelvin-cli")


def changed_files(base, head):
    listed = git("diff", "--name-status", "-z", "--find-renames", base, head, "--", "*.kicad_pcb", "*.kicad_sch")
    if listed is None:
        fail("git could not compare the two commits.")
    words = iter(listed.split("\0")[:-1])
    changes = []
    for status in words:
        old = next(words)
        new = next(words) if status[0] in "RC" else old
        kind = {"A": "added", "D": "deleted", "R": "renamed", "C": "added"}.get(status[0], "changed")
        changes.append((kind, old, new))
    return changes


def sheets_under(commit, root):
    found, waiting = set(), [root]
    while waiting:
        sheet = waiting.pop()
        text = git("cat-file", "blob", f"{commit}:{sheet}")
        for name in re.findall(r'\(property\s+"Sheet ?file"\s+"((?:[^"\\]|\\.)*)"', text or ""):
            child = posixpath.normpath(posixpath.join(posixpath.dirname(sheet), name))
            if child not in found:
                found.add(child)
                waiting.append(child)
    return found


def by_root_sheet(changes, base, head):
    tree = (git("ls-tree", "-r", "-z", "--name-only", "--full-tree", head) or "").split("\0")
    roots = [path[: -len(".kicad_pro")] + ".kicad_sch" for path in tree if path.endswith(".kicad_pro")]
    covered = {}
    for root in roots:
        if root in tree:
            for sheet in sheets_under(head, root) | sheets_under(base, root):
                covered.setdefault(sheet, root)
    result, shown = [], {}
    for kind, old, new in changes:
        root = covered.get(new)
        if root is None:
            result.append((kind, old, new))
        else:
            shown.setdefault(root, []).append(new)
    for root, sheets in shown.items():
        if not any(new == root for _, _, new in result):
            result.append(("changed", root, root))
    return result


def compare(kelvin, folder, number, change, base, head):
    kind, old, new = change
    suffix = Path(new).suffix
    empty = folder / f"empty-{number}" / posixpath.basename(new)
    empty.parent.mkdir()
    empty.write_text(EMPTY[suffix])
    sides = [str(empty) if kind == "added" else f"{base}:{old}", str(empty) if kind == "deleted" else f"{head}:{new}"]
    picture = folder / f"{number:02}.png"
    noun = "pcb" if suffix == ".kicad_pcb" else "sch"
    command = [kelvin, noun, "diff", *sides, "--format", "json", "--limit", str(MOST_ROWS)]
    environment = {**os.environ, "KELVIN_OFFLINE": "1"}
    environment.pop("GITHUB_TOKEN", None)

    def run(extra):
        try:
            return subprocess.run(command + extra, capture_output=True, env=environment, timeout=600)
        except (OSError, subprocess.TimeoutExpired) as error:
            fail(f"Kelvin did not run: {error}")

    entry = {"file": new, "old": old, "kind": kind}
    crops = ["--crops", "0"] if kind in ("added", "deleted") else []
    done = run(["-o", str(picture), *crops])
    if done.returncode != 0:
        entry["error"] = done.stderr.decode("utf-8", "replace").replace(os.getcwd() + os.sep, "").strip()[-500:]
        print(f"::warning::No picture for one file: {entry['error'].splitlines()[-1] if entry['error'] else done.returncode}")
        done = run([])
    if done.returncode == 0:
        report = json.loads(done.stdout)
        entry.update(summary=report["summary"], total=report["total"], changes=report["changes"])
        if report["total"] and picture.exists():
            entry["picture"] = picture.name
        else:
            picture.unlink(missing_ok=True)
    return entry


def draw():
    base, head = os.environ.get("BASE_SHA"), os.environ.get("HEAD_SHA")
    if not base or not head:
        fail("This action needs a pull_request event.")
    base = (git("merge-base", base, head) or "").strip()
    if not base:
        fail("The pull request's commits are not in the checkout. Set fetch-depth: 0 on actions/checkout.")
    top = git("rev-parse", "--show-toplevel")
    os.chdir(top.strip())
    folder = Path(tempfile.mkdtemp(prefix="board-diff-", dir=os.environ.get("RUNNER_TEMP")))
    changes = by_root_sheet(changed_files(base, head), base, head)
    entries = []
    if changes:
        kelvin = install(folder)
        entries = [compare(kelvin, folder, number, change, base, head) for number, change in enumerate(changes[:MOST_FILES], 1)]
    report = {"head": head, "entries": entries, "skipped": [new for _, _, new in changes[MOST_FILES:]]}
    (folder / "report.json").write_text(json.dumps(report))
    pictures = sum("picture" in entry for entry in entries)
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        out.write(f"folder={folder}\npictures={pictures}\n")
    print(f"{len(changes)} changed design files, {pictures} pictures")
    if entries and all("summary" not in entry for entry in entries):
        fail("Kelvin could not compare any of the changed files: " + entries[0].get("error", ""))


def plain(text):
    text = " ".join(str(text).split()).replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    text = re.sub(r"([\\`*_\[\]|~#!])", r"\\\1", text)
    return text.replace("@", "@\u200b").replace("://", ":\u200b//").replace("www.", "www\u200b.")


def body(report, picture_url, artifact_url):
    lines = [MARKER, "## Board and schematic changes", ""]
    if not report["entries"]:
        lines.append("This pull request changes no board or schematic.")
    for entry in report["entries"]:
        renamed = f" (was {plain(entry['old'])})" if entry["kind"] == "renamed" else ""
        lines += [f"### {plain(entry['file'])}{renamed}", ""]
        if "summary" not in entry:
            lines += [f"Kelvin could not read this file: {plain(entry['error'])}", ""]
            continue
        word = {"added": "New file. ", "deleted": "Deleted file. "}.get(entry["kind"], "")
        summary = plain(entry["summary"]) if entry["total"] else "No design changes. Only the file's text differs."
        lines += [f"**{word}{summary}**", ""]
        if "picture" in entry:
            if url := picture_url.get(entry["picture"]):
                lines += [f"[![Picture of the changes]({url})]({url})", ""]
            elif artifact_url:
                lines += [f"Picture `{entry['picture']}` is in [the pictures of this run]({artifact_url}).", ""]
        elif "error" in entry:
            lines += ["No picture could be drawn.", ""]
        if entry["total"]:
            lines += ["<details><summary>What changed</summary>", "", "| | Item | Change |", "| --- | --- | --- |"]
            lines += [f"| {plain(row['status'])} | {plain(row['name'])} | {plain(row['change'])} |" for row in entry["changes"]]
            if entry["total"] > len(entry["changes"]):
                lines.append(f"\n{entry['total'] - len(entry['changes'])} more changes are not listed.")
            lines += ["", "</details>", ""]
    if report["skipped"]:
        lines.append(f"{len(report['skipped'])} more changed files were not compared.")
    lines += ["", f"<sub>Commit {report['head'][:10]}, drawn by Kelvin.</sub>"]
    text = "\n".join(lines)
    return text if len(text) < 65000 else text[:64000] + "\n\nThe rest is left out: a comment has a size limit."


def api(method, path, data=None):
    root = os.environ.get("GITHUB_API_URL", "https://api.github.com")
    request = urllib.request.Request(
        f"{root}/repos/{os.environ['GITHUB_REPOSITORY']}/{path}",
        data=None if data is None else json.dumps(data).encode(),
        method=method,
        headers={"Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}", "Accept": "application/vnd.github+json"},
    )
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.loads(response.read() or b"null")


def publish(folder, names, number, head):
    blobs = [
        {"path": f"pr-{number}/{head}/{name}", "mode": "100644", "type": "blob",
         "sha": api("POST", "git/blobs", {"content": base64.b64encode((folder / name).read_bytes()).decode(), "encoding": "base64"})["sha"]}
        for name in names
    ]
    for attempt in range(4):
        try:
            parent = api("GET", f"git/ref/heads/{BRANCH}")["object"]["sha"]
        except urllib.error.HTTPError as error:
            if error.code != 404:
                raise
            parent = None
        tree = {"tree": blobs}
        if parent:
            tree["base_tree"] = api("GET", f"git/commits/{parent}")["tree"]["sha"]
        commit = api("POST", "git/commits", {
            "message": f"Pictures for pull request {number}",
            "tree": api("POST", "git/trees", tree)["sha"],
            "parents": [parent] if parent else [],
        })["sha"]
        try:
            if parent:
                api("PATCH", f"git/refs/heads/{BRANCH}", {"sha": commit})
            else:
                api("POST", "git/refs", {"ref": f"refs/heads/{BRANCH}", "sha": commit})
        except urllib.error.HTTPError as error:
            if error.code != 422 or attempt == 3:
                raise
            continue
        server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
        repository = os.environ["GITHUB_REPOSITORY"]
        return {name: f"{server}/{repository}/blob/{commit}/pr-{number}/{head}/{name}?raw=true" for name in names}


def existing_comment(number):
    page = 1
    while True:
        comments = api("GET", f"issues/{number}/comments?per_page=100&page={page}")
        for comment in comments:
            if comment["user"]["type"] == "Bot" and comment["body"].startswith(MARKER):
                return comment["id"]
        if len(comments) < 100:
            return None
        page += 1


def post():
    path = Path(os.environ["REPORT"])
    report = json.loads(path.read_text())
    number = int(os.environ["PR_NUMBER"])
    artifact_url = os.environ.get("ARTIFACT_URL", "")
    names = [entry["picture"] for entry in report["entries"] if "picture" in entry]
    urls = {}
    if names:
        try:
            urls = publish(path.parent, names, number, report["head"])
        except (urllib.error.URLError, OSError) as error:
            print(f"::notice::The pictures are linked, not shown in the comment, because this run may not write them to the {BRANCH} branch ({error}).")
    text = body(report, urls, artifact_url)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        summary.write(text + "\n")
    try:
        comment = existing_comment(number)
        if comment:
            api("PATCH", f"issues/comments/{comment}", {"body": text})
        elif report["entries"]:
            api("POST", f"issues/{number}/comments", {"body": text})
    except (urllib.error.URLError, OSError) as error:
        print(f"::notice::This run may not comment on the pull request ({error}). The result is in the job summary.")


if __name__ == "__main__":
    {"draw": draw, "post": post}[sys.argv[1]]()
