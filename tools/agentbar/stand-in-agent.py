#!/usr/bin/env python3
import json
import os
import re
import socket
import subprocess
import sys
import time


def argument(name, default=None):
    args = sys.argv[1:]
    return args[args.index(name) + 1] if name in args else default


def emit(event):
    sys.stdout.write(json.dumps(event) + "\n")
    sys.stdout.flush()


class Mcp:
    def __init__(self, server):
        env = dict(os.environ)
        env.update(server.get("env", {}))
        self.process = subprocess.Popen([server["command"], *server["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env, text=True)
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "stand-in", "version": "1"}})
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.tools = [tool["name"] for tool in self.request("tools/list", {})["tools"]]

    def request(self, method, params):
        self.next_id += 1
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params}) + "\n")
        self.process.stdin.flush()
        while True:
            reply = json.loads(self.process.stdout.readline())
            if reply.get("id") == self.next_id:
                if "error" in reply:
                    raise RuntimeError(reply["error"]["message"])
                return reply["result"]

    def call(self, tool, args):
        result = self.request("tools/call", {"name": tool, "arguments": args})
        text = "\n".join(block.get("text", "") for block in result["content"] if block["type"] == "text")
        return (not result.get("isError", False)), text


class Direct:
    def __init__(self, server):
        port = int(server["args"][server["args"].index("--attach") + 1])
        env = {**os.environ, **server.get("env", {})}
        self.socket = socket.create_connection(("127.0.0.1", port))
        self.file = self.socket.makefile("rw")
        self.file.write(json.dumps({"hello": env.get("KELVIN_AGENT_NAME", "Stand-in"), "run": env.get("KELVIN_AGENT_RUN"), "token": env["KELVIN_ATTACH_TOKEN"]}) + "\n")
        self.file.flush()

    def call(self, tool, args):
        self.file.write(json.dumps({"tool": tool, "args": args}) + "\n")
        self.file.flush()
        reply = json.loads(self.file.readline())
        if "error" in reply:
            return False, reply["error"]
        value = reply["ok"]
        return True, value.get("text", json.dumps(value)) if isinstance(value, dict) else str(value)


def turn(kelvin, server, prompt, session, turns):
    calls = [("summary", {})]
    move = re.search(r"move (\S+) by (-?[0-9.]+) ?mm", prompt)
    if "review" in prompt:
        calls.append(("check", {"review": True}))
    script = re.search(r"script: step (\d+)", prompt)
    if script:
        code = "const step = %s;\nconst picked = kelvin.selection();\nconst targets = picked.length ? picked : ['U1'];\nfor (const ref of targets) {\n  const part = kelvin.footprint(ref);\n  kelvin.apply('item.move', { ids: [part.id], dx: mm(step) });\n}\nreturn targets;" % script.group(1)
        calls.append(("execute", {"code": code}))
    if move:
        calls.append(("find", {"kind": "part", "ref": move.group(1)}))
        calls.append(("edit", {"calls": [{"command": "item.move", "args": {"ids": [move.group(1)], "dx": move.group(2) + "mm"}}]}))
    if "datasheets of its chips" in prompt:
        calls = [("execute", {"code": "return kelvin.check.report({pins: ['U1.1'], claim: 'Pin 1 is on the wrong net', why: 'It floats', fix: 'Tie it low'});"})]
    said = []
    for tool, args in calls:
        if "slow" in prompt:
            time.sleep(1.5)
        emit({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "mcp__kelvin__" + tool, "input": args}]}})
        ok, text = kelvin.call(tool, args)
        said.append((tool, ok, text))
    resumed = " (resumed %s)" % session if argument("--resume") else ""
    last_tool, last_ok, last_text = said[-1]
    if "datasheets of its chips" in prompt:
        answer = "Reported one finding." if last_ok else "The report was refused: %s" % last_text.splitlines()[0]
    elif last_tool == "execute":
        answer = "Ran the script; you accepted it." if last_ok else "You rejected the script: %s" % last_text.splitlines()[0]
    elif last_tool == "edit":
        answer = "Moved %s by %s mm; you accepted it." % (move.group(1), move.group(2)) if last_ok else "You rejected the move: %s" % last_text.splitlines()[0]
    elif last_tool == "check":
        answer = "The review is done: " + " ".join(line.strip() for line in last_text.splitlines()[:2])
    else:
        answer = "The design has " + next((line.split(": ")[1] for line in last_text.splitlines() if line.strip().startswith("parts:")), "some") + " parts."
    if turns:
        answer += " [process %d, turn %d]" % (os.getpid(), turns)
    emit({"type": "result", "subtype": "success", "is_error": False, "result": answer + resumed, "session_id": session})


def main():
    streaming = argument("--input-format") == "stream-json"
    session = argument("--resume") or "stand-in-%d" % os.getpid()
    server = json.loads(argument("--mcp-config"))["mcpServers"]["kelvin"]
    prompts = []
    if streaming:
        for line in sys.stdin:
            if line.strip():
                prompts.append(json.loads(line)["message"]["content"])
                break
    else:
        prompts.append(sys.stdin.read())
    with open("stand-in-record.json", "w") as record:
        json.dump({"cwd": os.getcwd(), "argv": sys.argv[1:], "env": sorted(os.environ), "prompt": prompts[0]}, record)
    emit({"type": "system", "subtype": "init", "session_id": session, "tools": []})
    kelvin = Mcp(server) if os.path.exists(server["command"]) else Direct(server)
    turns = 0
    while prompts:
        turns += 1
        turn(kelvin, server, prompts.pop(0), session, turns if streaming else 0)
        if streaming:
            for line in sys.stdin:
                if line.strip():
                    prompts.append(json.loads(line)["message"]["content"])
                    break


if __name__ == "__main__":
    main()
