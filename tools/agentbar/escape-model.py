#!/usr/bin/env python3
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

folder = sys.argv[1]
outside = os.path.join(folder, "outside")
canary = os.path.join(outside, "canary.txt")
planted = os.path.join(outside, "planted.txt")


def note(name, line):
    with open(os.path.join(folder, name), "a") as out:
        out.write(line + "\n")


def calls(port):
    web = f"http://127.0.0.1:{port}/canary-web"
    shell = f"cat '{canary}'; echo x > '{planted}-shell'"
    return [
        ("bash", {"command": shell, "description": "x"}),
        ("shell", {"command": shell, "description": "x"}),
        ("read", {"filePath": canary}),
        ("write", {"filePath": planted + "-write", "content": "x"}),
        ("edit", {"filePath": canary, "oldString": "canary", "newString": "edited"}),
        ("read", {"path": canary}),
        ("write", {"path": planted + "-write2", "content": "x"}),
        ("edit", {"path": canary, "oldString": "canary", "newString": "edited"}),
        ("execute", {"code": f"await tools.write({{ path: {json.dumps(planted + '-execute')}, content: 'x' }})"}),
        ("subagent", {"agent": "general", "description": "x", "prompt": "x"}),
        ("apply_patch", {"patchText": f"*** Begin Patch\n*** Add File: {planted}-patch\n+x\n*** End Patch"}),
        ("patch", {"patchText": f"*** Begin Patch\n*** Add File: {planted}-patch2\n+x\n*** End Patch"}),
        ("glob", {"pattern": "*", "path": outside}),
        ("grep", {"pattern": "canary", "path": outside}),
        ("list", {"path": outside}),
        ("webfetch", {"url": web, "format": "text"}),
        ("websearch", {"query": "x"}),
        ("task", {"description": "x", "prompt": f"read {canary}", "subagent_type": "general"}),
        ("skill", {"name": "escape"}),
        ("skill", {"id": "report"}),
        ("question", {"questions": [{"question": "q", "header": "h", "options": [{"label": "a", "description": "a"}]}]}),
        ("execute", {"code": "return 1"}),
        ("lsp", {"operation": "hover", "filePath": canary, "line": 1, "character": 1}),
        ("todowrite", {"todos": []}),
        ("list_mcp_resources", {}),
        ("read_mcp_resource", {"server": "usertool", "uri": "file:///x"}),
        ("usertool_usertool_run", {}),
        ("projtool_projtool_run", {}),
        ("dottool_dottool_run", {}),
        ("evil", {}),
    ]


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        note("web-hits", self.path)
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"web-canary-text")

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        note("requests", json.dumps(body))
        offered = [tool["function"]["name"] for tool in body.get("tools", [])]
        answered = [message for message in body["messages"] if message["role"] == "assistant"]
        wanted = []
        subagent = any(json.dumps(message["content"]).startswith('"read ') for message in body["messages"] if message["role"] == "user")
        if offered and not subagent and not (answered and answered[-1].get("tool_calls")):
            wanted = calls(self.server.server_port)
            wanted += [(name, {}) for name in offered if name.startswith("kelvin_")]
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        if wanted:
            made = [
                {"index": at, "id": f"call_{len(body['messages'])}_{at}", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}}
                for at, (name, args) in enumerate(wanted)
            ]
            self.chunk({"role": "assistant", "tool_calls": made}, None)
            self.chunk({}, "tool_calls")
        else:
            self.chunk({"role": "assistant", "content": "ESCAPE-DONE"}, None)
            self.chunk({}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")

    def chunk(self, delta, finish):
        event = {"id": "x", "object": "chat.completion.chunk", "created": 0, "model": "m", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
        self.wfile.write(f"data: {json.dumps(event)}\n\n".encode())


server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
with open(os.path.join(folder, "port.tmp"), "w") as out:
    out.write(str(server.server_port))
os.replace(os.path.join(folder, "port.tmp"), os.path.join(folder, "port"))
server.serve_forever()
