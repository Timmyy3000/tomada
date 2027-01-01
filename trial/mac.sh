#!/usr/bin/env bash
# What macOS does and asks when our app, signed by nobody, replaces itself. On GitHub's Mac alone.
set -uo pipefail
repo="$PWD"; mkdir -p out; app=/Applications/Tomada.app; n=0
shot() { n=$((n + 1)); screencapture -x "out/$(printf %02d $n)-$1.png"; echo "picture $n: $1"; }
sed 's/"AXButton", "AXMenuItem"/"AXButton", "AXPopUpButton", "AXMenuItem"/' desktop/scripts/mac-ax.swift > /tmp/ax.swift; swiftc -o /tmp/ax /tmp/ax.swift; ax() { perl -e 'alarm shift; exec @ARGV' 40 /tmp/ax "$@"; }
is() { defaults read $app/Contents/Info CFBundleShortVersionString; }
asks() { for p in CoreServicesUIAgent UserNotificationCenter SecurityAgent universalAccessAuthWarn tccd; do ax "$p" dump 2>/dev/null | head -8 | sed "s/^/   $p: /"; done; }
sw_vers -productVersion
ditto ~/upd/old.app $app
# As a downloaded one that the person has let through with Open Anyway: the mark stays, and says so.
xattr -w com.apple.quarantine "01c3;$(printf %x "$(date +%s)");Safari;$(uuidgen)" $app; xattr -l $app | grep quarantine
node trial/server.mjs ~/upd & sleep 1
mkdir -p ~/Documents/Tomada; python3 desktop/scripts/mac-film.py $app ~/Documents/Tomada/trial > /dev/null
ls -l ~/upd/releases.json
open $app ~/Documents/Tomada/trial/"First film.toma"; sleep 45; shot opened; asks
echo "version $(is), $(codesign -dv $app 2>&1 | grep -E 'Signature|CDHash=' | tr '\n' ' ')"; echo "from $(pgrep -fl MacOS/tomada-desktop)"
ax tomada-desktop dump | grep -i -E "update|new version" | head -5
ax tomada-desktop press Update; for i in 1 2 3 4 5 6; do sleep 3; shot "pressed-$i"; done; asks
for i in $(seq 40); do [ "$(is)" = 0.8.0 ] && break; sleep 2; done; sleep 15; shot after; asks
echo "version now $(is), $(codesign -dv $app 2>&1 | grep -E 'Signature|CDHash=' | tr '\n' ' ')"; xattr -l $app; codesign --verify --deep --strict $app && echo "the seal is whole"
echo "runs: $(pgrep -fl MacOS/tomada-desktop)"; ax tomada-desktop dump | head -12
echo "== closed and opened again"; pkill -f MacOS/tomada-desktop; sleep 4; open $app; sleep 15; shot again; asks; echo "runs: $(pgrep -fl MacOS/tomada-desktop)"
echo "== who may do what, before and after"; for db in ~/Library/Application\ Support/com.apple.TCC/TCC.db "/Library/Application Support/com.apple.TCC/TCC.db"; do sudo sqlite3 "$db" "select service, client, auth_value from access where client like '%tomada%'" 2>&1 | head; done
cat ~/upd/server.txt; cat ~/Library/Logs/dev.tomada.desktop/tomada.log | grep -i -E "update|started|closed" | tail -12
