"""files.py <folder>: the release that isn't public yet, from its own signed files; or for a rehearsal 0.8.1's true file and signature under a newer name, which must be refused."""
import hashlib, json, os, shutil, sys

D = sys.argv[1]
plan = json.load(open("trial/plan.json", encoding="utf8"))
v, F = plan["version"], D + "/files"
name = f"Tomada_{v}_x64-setup.exe"
if plan["run"] or plan["public"]:
    said = json.load(open(F + "/latest.json"))
    assert said["version"] == v and said["platforms"]["windows-x86_64"]["url"].endswith(f"/v{v}/{name}"), said
    have = hashlib.sha256(open(f"{F}/{name}", "rb").read()).hexdigest()
    assert have == said["sha256"], have
    NINE = "3e6a758c9c29c7383fba8b76b4d5ef34965df87082d10079a7cf78b30abd5672"  # the file all trials had
    assert have == NINE, have
    print("NEW the signed files of the tag's run", plan["run"] or "public", have)
else:
    old = plan["old"].lstrip("v")
    shutil.copy(f"{D}/old-setup.exe", f"{F}/{name}")
    text = open(D + "/old-latest.json").read().replace(f"v{old}/Tomada_{old}_", f"v{v}/Tomada_{v}_")
    said = dict(json.loads(text), version=v)
    json.dump(said, open(F + "/latest.json", "w"))
    print("NEW a rehearsal:", plan["old"], "under a newer name")
true = json.load(open(D + "/releases.json", encoding="utf-8-sig"))
new = dict(true[0], tag_name="v" + v, draft=False, body=plan["says"], assets=[{"name": name}])
json.dump([new, *[r for r in true if r["tag_name"] != "v" + v and not r["draft"]]], open(F + "/releases.json", "w", encoding="utf8"))
