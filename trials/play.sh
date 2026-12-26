#!/bin/bash
# Play trials/agent/calls.json on a machine at GitHub and bring back what came of it: bash trials/play.sh <a new folder for the results>
set -e
cd "$(dirname "$0")/.."; out="$1"; test -n "$out"
python -c "import json;print(len(json.load(open('trials/agent/calls.json',encoding='utf-8'))),'calls')"
git add trials/agent
git -c user.name=Timmyy3000 -c user.email=59262737+Timmyy3000@users.noreply.github.com commit -q --allow-empty -m "Trial: an agent's calls"
git push -q 2>/dev/null; sha=$(git rev-parse HEAD); id=""
for i in $(seq 20); do sleep 3; id=$(gh run list --workflow effects-agent.yml --commit "$sha" --json databaseId --jq '.[0].databaseId'); test -n "$id" && break; done
echo "run $id"; for i in $(seq 100); do s=$(gh run view "$id" --json status --jq .status); test "$s" = completed && break; sleep 6; done
gh run download "$id" -n out -D "$out"; cat "$out/play.log"; find "$out" -type f | head -60
