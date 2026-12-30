#!/usr/bin/env python3
"""Runs the test programs of one cargo selection and lists the slowest tests.

Usage: test-times.py [--top N] [--out FILE] <Cargo selection> [-- <libtest arguments>]
Example: test-times.py -p kelvin-engine --test fixtures -- text_eval_datetime
Builds with `cargo test --no-run`, runs every test program that cargo reports (never another binary) with
libtest's per-test timer (an unstable libtest option, switched on with RUSTC_BOOTSTRAP=1 for the run only),
prints wall and CPU seconds of each program, the slowest tests and the time per module.
"""
import json
import os
import re
import subprocess
import sys
import time
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))


def cargo_env(cwd):
    """The [env] tables of the cargo config files above cwd, as cargo gives them to a test (nearest file wins, a set variable wins unless force)."""
    folders = []
    folder = os.path.abspath(cwd)
    while True:
        folders.append(folder)
        parent = os.path.dirname(folder)
        if parent == folder:
            break
        folder = parent
    merged = {}
    for folder in reversed(folders):
        for name in ("config.toml", "config"):
            path = os.path.join(folder, ".cargo", name)
            if os.path.exists(path):
                with open(path, "rb") as handle:
                    for key, value in tomllib.load(handle).get("env", {}).items():
                        merged[key] = value if isinstance(value, dict) else {"value": value}
    env = dict(os.environ)
    for key, spec in merged.items():
        if spec.get("force") or key not in env:
            env[key] = spec["value"]
    return env


def build(selection):
    run = subprocess.run(["cargo", "test", "--no-run", "--message-format=json", *selection], capture_output=True, text=True)
    sys.stderr.write(run.stderr[-2000:])
    if run.returncode != 0:
        sys.exit(run.returncode)
    programs = []
    for line in run.stdout.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") == "compiler-artifact" and message.get("profile", {}).get("test") and message.get("executable"):
            programs.append((message["target"]["name"], message["executable"], os.path.dirname(message["manifest_path"])))
    return programs


def main():
    args = sys.argv[1:]
    top, out = 30, None
    while args[:1] and args[0] in ("--top", "--out"):
        if args[0] == "--top":
            top = int(args[1])
        else:
            out = args[1]
        args = args[2:]
    test_args = []
    if "--" in args:
        split = args.index("--")
        args, test_args = args[:split], args[split + 1:]
    if not args:
        sys.exit(__doc__)
    rows = []
    for name, exe, cwd in build(args):
        with open(os.path.join(cwd, "Cargo.toml"), "rb") as handle:
            package = tomllib.load(handle)["package"]["name"]
        env = dict(cargo_env(cwd), RUSTC_BOOTSTRAP="1", CARGO_MANIFEST_DIR=cwd, CARGO_PKG_NAME=package)
        started = time.monotonic()
        run = subprocess.run([sys.executable, os.path.join(HERE, "cpu-time.py"), "--label", name, "--", exe, "-Z", "unstable-options", "--report-time", *test_args], cwd=cwd, env=env, capture_output=True, text=True, errors="replace")
        wall = time.monotonic() - started
        cpu = re.findall(r'"cpu_s": ([\d.]+)', run.stderr)
        summary = [line for line in run.stdout.splitlines() if line.startswith("test result")]
        if run.returncode and not summary:
            sys.stderr.write(run.stderr)
            sys.exit(run.returncode)
        print(f"{name}: wall {wall:.1f} s, cpu {cpu[-1] if cpu else '?'} s, {summary[-1] if summary else 'no result line'}")
        if out:
            with open(out, "a", encoding="utf-8") as handle:
                handle.write(f"### {name}\n{run.stdout}\n")
        for found in re.finditer(r"test (\S+) \.\.\. (\w+)(?: <([\d.]+)s>)?", run.stdout):
            if found.group(3):
                rows.append((float(found.group(3)), name, found.group(1), found.group(2)))
    rows.sort(reverse=True)
    total = sum(row[0] for row in rows)
    print(f"{len(rows)} timed tests, {total:.1f} s of test time summed over threads")
    for seconds, program, test, status in rows[:top]:
        print(f"{seconds:8.2f} s {status:7} {program}::{test}")
    modules = {}
    for seconds, program, test, _ in rows:
        key = "::".join(test.split("::")[:2])
        modules[key] = modules.get(key, 0.0) + seconds
    print("per module:")
    for key, seconds in sorted(modules.items(), key=lambda item: -item[1])[:20]:
        print(f"{seconds:8.1f} s {key}")


main()
