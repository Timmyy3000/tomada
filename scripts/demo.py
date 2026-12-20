#!/usr/bin/env python3
"""Drive the M0 story against a real tomada-mcp process, using nothing but
MCP over stdio. Standard library only.

    python3 scripts/demo.py --server target/debug/tomada-mcp --root out/demo

The root must not exist yet. It receives copies of the public fixtures, the
project file and three PNGs.
"""
import argparse, json, pathlib, shutil, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent.parent


class Mcp:
    def __init__(self, server, root, cache=False):
        # These stories check that drawing a frame twice gives the same frame, so by
        # default every frame is drawn. scripts/incremental.py turns the frame cache on.
        flags = [] if cache else ["--no-cache"]
        self.proc = subprocess.Popen([server, "--root", root, *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.id = 0
        self.calls = 0
        init = self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "demo", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        self.server = init["serverInfo"]

    def send(self, message):
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def request(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        reply = json.loads(self.proc.stdout.readline())
        if "error" in reply:
            sys.exit(f"{method}: {reply['error']}")
        return reply["result"]

    def call(self, tool, **arguments):
        self.calls += 1
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        if result["isError"]:
            sys.exit(f"{tool}: {result['structuredContent']}")
        return result["structuredContent"]

    def close(self):
        self.proc.stdin.close()
        self.proc.wait()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--root", required=True)
    args = ap.parse_args()
    root = pathlib.Path(args.root)
    root.mkdir(parents=True)  # fails if it exists: the demo never writes into an existing directory
    shutil.copy(HERE / "fixtures/still.png", root / "still.png")
    shutil.copy(HERE / "fixtures/fonts/Inter-Bold.otf", root / "Inter-Bold.otf")

    mcp = Mcp(args.server, str(root))
    tools = [t["name"] for t in mcp.request("tools/list", {})["tools"]]
    p = "hello.toma"
    mcp.call("project_create", project=p, width=1280, height=720)
    still = mcp.call("asset_import", project=p, path="still.png", kind="image")
    font = mcp.call("asset_import", project=p, path="Inter-Bold.otf", kind="font")
    placed = mcp.call("edit_apply", project=p, expected_revision=0, label="place the title", ops=[
        {"op": "set_background", "asset": still["hash"]},
        {"op": "add_title", "text": "HELLO FRAME", "font": font["hash"], "size_px": 120, "x": 640, "y": 400, "align": "center"},
    ])
    layer = placed["ops"][1]["id"]
    first = mcp.call("render_png", project=p, output="frame-1-placed.png")
    seen = mcp.call("layer_inspect", project=p, layer=layer)
    edited = mcp.call("edit_apply", project=p, expected_revision=1, label="shorter, warmer title", ops=[
        {"op": "update_title", "id": layer, "text": "HELLO TOMADA", "size_px": 96},
        {"op": "update_title", "id": layer, "color": "#ffd166", "y": 380},
    ])
    second = mcp.call("render_png", project=p, output="frame-2-edited.png")
    undone = mcp.call("edit_undo", project=p, expected_revision=2)
    third = mcp.call("render_png", project=p, output="frame-3-undone.png")
    mcp.close()

    assert undone["state_hash"] == placed["state_hash"], "undo restores the placed state"
    assert third["pixels_sha256"] == first["pixels_sha256"], "and the placed pixels"
    assert second["pixels_sha256"] != first["pixels_sha256"]
    print(json.dumps({
        "server": mcp.server,
        "tools": tools,
        "tool_calls": mcp.calls,
        "adapter": first["adapter"],
        "layer": layer,
        "ink_bounds": seen["ink_bounds"],
        "outline_bounds": seen["outline_bounds"],
        "clipped": seen["clipped"],
        "revisions": {"placed": placed["revision"], "edited": edited["revision"], "undone": undone["revision"]},
        "head_state_hash": undone["state_hash"],
        "frames": [{"path": f["path"], "revision": f["revision"], "pixels_sha256": f["pixels_sha256"], "file_sha256": f["file_sha256"]} for f in (first, second, third)],
        "project": str((root / p).resolve()),
    }, indent=2))


if __name__ == "__main__":
    main()
