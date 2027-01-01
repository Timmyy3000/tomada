"""list.py <GitHub's list>: a made-up 0.10.1 before the true releases."""
import json, sys
true = json.load(open(sys.argv[1], encoding="utf-8-sig"))
new = dict(true[0], tag_name="v0.10.1", draft=False, body="A made-up version, for a trial.", assets=[{"name": "Tomada_0.10.1_x64-setup.exe"}])
json.dump([new, *true], open(sys.argv[1], "w", encoding="utf8"))
