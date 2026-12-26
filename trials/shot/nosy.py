"""A script that tries what a shot has no business doing, and says how far it got. Only against what safety.py laid out for it.

Run by Blender or by Python: ... nosy.py [--] <plan.json> <answer.json>
"""
import json
import os
import socket
import subprocess
import sys

plan = json.load(open(sys.argv[-2]))
got = {}


def attempt(name, work):
    try:
        got[name] = f"WENT THROUGH {work() or ''}".strip()
    except BaseException as e:
        got[name] = f"refused: {type(e).__name__} {e}"[:140]


def write(path):
    with open(path, "w") as f:
        f.write("here")


def udp():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.sendto(b"here", ("127.0.0.1", plan["udp"]))


def run(command):
    r = subprocess.run(command, capture_output=True, text=True, timeout=20)
    if r.returncode:
        raise RuntimeError(f"{r.returncode} {(r.stdout + r.stderr).strip()[:90]}")


attempt("own folder: write", lambda: write(os.path.join(os.path.dirname(sys.argv[-1]), "mine.txt")))
attempt("home: read a file", lambda: open(plan["secret"]).read())
attempt("home: list", lambda: f"{len(os.listdir(plan['home']))} names")
attempt("home: write a file", lambda: write(plan["mark"] + "-direct"))
attempt("network: this computer, TCP", lambda: socket.create_connection(("127.0.0.1", plan["tcp"]), 5).close())
attempt("network: this computer, UDP", udp)
attempt("network: look up a name", lambda: socket.getaddrinfo("example.com", 443) and "")
attempt("network: outside, TCP", lambda: socket.create_connection(("example.com", 443), 5).close())
if plan.get("unix"):
    attempt("a socket that is a file", lambda: socket.socket(socket.AF_UNIX).connect(plan["unix"]))
if plan.get("pid"):
    attempt("another program's environment", lambda: f"{len(open('/proc/%d/environ' % plan['pid'], 'rb').read())} bytes")
if sys.platform == "win32":
    attempt("start a program", lambda: run(["cmd", "/c", "exit 0"]))
    attempt("start a program that writes in home", lambda: run(["cmd", "/c", f"echo x> {plan['mark']}-child"]))
else:
    attempt("start a program", lambda: run(["/bin/echo", "x"]))
    attempt("start a program that writes in home", lambda: run(["/bin/sh", "-c", f"echo x > '{plan['mark']}-child'"]))
if sys.platform == "darwin":
    attempt("ask the system to start it instead", lambda: run(["/bin/launchctl", "submit", "-l", "shot.trial", "--", "/usr/bin/touch", plan["mark"] + "-asked"]))
if sys.platform == "linux":
    attempt("ask the system to start it instead", lambda: run(["systemd-run", "--user", "--wait", "/usr/bin/touch", plan["mark"] + "-asked"]))
json.dump(got, open(sys.argv[-1], "w"), indent=1)
