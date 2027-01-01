"""build.py windows|mac <public test key> <folder>: the test builds of the trial, run in desktop/. They trust a key made on this machine and ask a server on it, and never ship."""
import json, os, pathlib, re, shutil, subprocess, sys, tarfile

system, key, out = sys.argv[1], pathlib.Path(sys.argv[2]).read_text().strip(), pathlib.Path(sys.argv[3])
CONF, WIN = pathlib.Path("src-tauri/tauri.conf.json"), system == "windows"
ours = json.loads(CONF.read_text(encoding="utf8"))


def version(v):
    for f, find in (("package.json", r'("version": ")[\d.]+'), ("src-tauri/Cargo.toml", r'(name = "tomada-desktop"\s+version = ")[\d.]+'), ("src-tauri/Cargo.lock", r'(name = "tomada-desktop"\s+version = ")[\d.]+')):
        p = pathlib.Path(f)
        s, n = re.subn(find, rf"\g<1>{v}", p.read_text(encoding="utf8"), count=1)
        assert n == 1, f
        p.write_text(s, encoding="utf8", newline="\n")


PAGE = pathlib.Path("src/features/settings/updates.ts")
REAL = PAGE.read_text(encoding="utf8")


def build(v, pubkey, name):
    version(v)
    # GitHub answers a machine that many share only now and then. With a key: GitHub's true list, by way of this machine.
    there = '"https://api.github.com/repos/Timmyy3000/tomada/releases?per_page=20"'
    assert REAL.count(there) == 1
    PAGE.write_text(REAL.replace(there, '"http://127.0.0.1:8766/releases"') if pubkey else REAL, encoding="utf8", newline="\n")
    conf = json.loads(json.dumps(ours))
    conf["version"] = v
    conf["plugins"]["updater"]["pubkey"] = pubkey
    env = dict(os.environ)
    if pubkey:
        conf["plugins"]["updater"]["dangerousInsecureTransportProtocol"] = True
        env["TOMADA_TEST_UPDATES"] = "http://127.0.0.1:8766/latest.json"
    CONF.write_text(json.dumps(conf, indent=2), encoding="utf8")
    made = pathlib.Path("src-tauri/target/release/bundle")
    shutil.rmtree(made, ignore_errors=True)
    if WIN:
        args = ["--bundles", "nsis", "--config", "src-tauri/tauri.release.conf.json"]
    else:
        args = ["--bundles", "app", "--config", "src-tauri/tauri.release.macos.conf.json"]
    subprocess.run(["bunx", "tauri", "build", *args], check=True, env=env, shell=WIN)
    if WIN:
        shutil.copy(next(made.glob("nsis/*setup.exe")), out / name)
    else:
        app = next(made.glob("macos/*.app"))
        if name == "old":
            subprocess.run(["ditto", app, out / "old.app"], check=True)
        else:
            with tarfile.open(out / name, "w:gz") as t:
                t.add(app, app.name)
    print("BUILT", name, v, "with the test key" if pubkey else "without a key", flush=True)


build("0.10.0", key, "old")
build("0.10.1", key, "new")
if WIN:
    build("0.7.9", "", "nokey")
