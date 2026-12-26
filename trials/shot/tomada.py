"""Talk to Tomada's engine as an agent does."""
import json
import subprocess


class Tomada:
    def __init__(self, program, root):
        self.p = subprocess.Popen([program, "--root", str(root), "--no-app"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
        self.id, self.calls = 0, 0
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "shot-trial", "version": "0"}})

    def ask(self, method, params):
        self.id += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        while True:
            said = json.loads(self.p.stdout.readline())
            if said.get("id") == self.id:
                return said["result"]

    def __call__(self, tool, **arguments):
        self.calls += 1
        said = self.ask("tools/call", {"name": tool, "arguments": arguments})
        if said.get("isError"):
            raise RuntimeError(f"{tool}: {json.dumps(said.get('structuredContent') or said['content'])[:600]}")
        return said["structuredContent"]

    def end(self):
        self.p.stdin.close()
        self.p.wait()
