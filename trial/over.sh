#!/usr/bin/env bash
# over.sh <public .dmg> <new .dmg> <folder for the pictures>: a new Tomada dragged over the old one, as a person does it.
# The old one has a project and settings. It is tried with the app still open, then closed with an agent's old engine still running.
set -uo pipefail
old=$1 new=$2 shots=$3; mkdir -p "$shots"
repo="$(cd "$(dirname "$0")/.." && pwd)"
app=/Applications/Tomada.app log=~/Library/Logs/dev.tomada.desktop/tomada.log films=~/Documents/Tomada/trial
n=0 bad=0
# The same hands as the trial of a first install.
# (Into a file first: the bash of a Mac reads nothing from `source <(..)`.)
sed -n '/^limited()/,/^quit()/p; /^place()/,/^}/p' "$repo/desktop/scripts/mac-try.sh" > "$RUNNER_TEMP/hands.sh"; . "$RUNNER_TEMP/hands.sh"
for f in limited osascript cliclick shot keys check running ax begin quit place drag; do [ "$(type -t $f)" = function ] || { echo "FAIL no $f, so nothing is tried"; exit 1; }; done
finder() { limited 40 "$RUNNER_TEMP/ax" Finder "$@"; }
gate() { limited 25 "$RUNNER_TEMP/ax" CoreServicesUIAgent "$@"; }
mark() { printf '%s;%x;Safari;%s' "$1" "$(date +%s)" "$(uuidgen)"; }
hash() { shasum -a 256 "$1" | cut -c1-16; }
# What is in the bundle now, by its app and its engine.
which_one() { local h; h="$(hash "$app/Contents/MacOS/tomada-desktop")"; [ "$h" = "$OLD_APP" ] && echo old || { [ "$h" = "$NEW_APP" ] && echo new || echo "neither ($h)"; }; }
download() { # <dmg>: as a browser leaves it, opened by a double-click
  for v in /Volumes/Tomada*; do [ -d "$v" ] && hdiutil detach -quiet -force "$v"; done
  rm -f ~/Downloads/Tomada.dmg; cp "$1" ~/Downloads/Tomada.dmg; xattr -w com.apple.quarantine "$(mark 0083)" ~/Downloads/Tomada.dmg
  open ~/Downloads/Tomada.dmg; sleep 8
}
front() { osascript -e 'tell application "System Events" to set frontmost of process "tomada-desktop" to true' > /dev/null; sleep 1; }
finder_says() { finder dump | grep -iE "already|replace|in use|open|can.t|newer|older|keep both|stop|skip" | grep -vE "^AXMenu" | sort -u | head -12; }

echo "== nothing of this reaches the server that counts"
echo "127.0.0.1 usage.tomada.video" | sudo tee -a /etc/hosts > /dev/null; sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder
python3 -c 'import socket,sys; a = {x[4][0] for x in socket.getaddrinfo("usage.tomada.video", 443)}; print("its name leads to", a); sys.exit(a != {"127.0.0.1"})' || { echo "FAIL not shut off, so nothing is started"; exit 1; }

sw_vers
for w in old new; do hdiutil attach -quiet -nobrowse -mountpoint "/tmp/$w" "${!w}"; done
OLD_APP="$(hash /tmp/old/Tomada.app/Contents/MacOS/tomada-desktop)" NEW_APP="$(hash /tmp/new/Tomada.app/Contents/MacOS/tomada-desktop)"
OLD_ENGINE="$(hash /tmp/old/Tomada.app/Contents/MacOS/tomada-mcp)" NEW_ENGINE="$(hash /tmp/new/Tomada.app/Contents/MacOS/tomada-mcp)"
for w in old new; do hdiutil detach -quiet "/tmp/$w"; done
echo "app: old $OLD_APP, new $NEW_APP; engine: old $OLD_ENGINE, new $NEW_ENGINE"
check "the two versions differ" "[ $OLD_APP != $NEW_APP ] && [ $OLD_ENGINE != $NEW_ENGINE ]"

echo "== 1. the public version, with a project and settings"
download "$old"; drag 30; [ -d "$app" ] || drag 0
[ -d "$app" ] || { echo "the drag didn't work, so Finder copies it"; osascript -e 'tell application "Finder" to duplicate item "Tomada.app" of disk "Tomada" to folder "Applications" of startup disk'; }
check "the old one is in Applications" "[ \"\$(which_one)\" = old ]"; [ "$(which_one)" = old ] || { shot nothing-installed; exit 1; }
xattr -dr com.apple.quarantine "$app"
limited 120 python3 "$repo/desktop/scripts/mac-film.py" "$app" "$films"
begin "$app"; ax press Skip; sleep 1; ax press OK; sleep 1; quit
begin "$films/First film.toma"
keys 'keystroke "," using command down'; sleep 2; ax press General; sleep 1; ax press Light; sleep 1; ax press Forest; sleep 1; ax press "Live preview"; sleep 1; shot old-settings; ax dump > "$shots/ax-old-settings.txt"
keys 'key code 53'; sleep 1; keys 'keystroke "a" using command down'; sleep 1; keys 'keystroke "g" using command down'; sleep 3; shot old-film
quit; python3 "$repo/trial/agent.py" save "$app/Contents/MacOS" "$shots/before.json" "$films"

echo "== 2. an agent's own engine, started from the old app, stays all the time"
cmds="$RUNNER_TEMP/cmds" replies="$RUNNER_TEMP/replies"; : > "$cmds"; : > "$replies"
(cd "$films" && tail -n +1 -f "$cmds" | TOMADA_FFMPEG="$app/Contents/MacOS/ffmpeg" TOMADA_FFPROBE="$app/Contents/MacOS/ffprobe" "$app/Contents/MacOS/tomada-mcp" --no-app --root . > "$replies" 2> "$shots/old-engine-errors.txt") &
echo 0 > "$RUNNER_TEMP/k"
say() { # <method> <params>: one call to that old engine, and its answer
  local k=$(($(cat "$RUNNER_TEMP/k") + 1)); echo $k > "$RUNNER_TEMP/k"; echo "{\"jsonrpc\":\"2.0\",\"id\":$k,\"method\":\"$1\",\"params\":$2}" >> "$cmds"
  for _ in $(seq 60); do grep -q "\"id\":$k[,}]" "$replies" && { grep "\"id\":$k[,}]" "$replies" | cut -c1-"${3:-400}"; return; }; sleep 0.5; done; echo "no answer"; return 1
}
tool() { say tools/call "{\"name\":\"$1\",\"arguments\":$2}" "${3:-400}"; }
answers() { "$@" | tee /dev/stderr | grep -v '"isError":true' | grep -q '"result"'; }
say initialize '{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"old-agent","version":"1"}}'
echo '{"jsonrpc":"2.0","method":"notifications/initialized"}' >> "$cmds"
agent="$(pgrep -f "tomada-mcp --no-app --root ." | head -1)"; echo "the agent's engine is process $agent"
revision() { tool project_status '{"project":"First film.toma"}' 4000 | grep -oE 'head_revision\\?":[0-9]+' | head -1 | grep -oE '[0-9]+$'; }

echo "== 3. dragged over it while the app is open"
begin "$films/First film.toma"; download "$new"; drag 30; sleep 2; shot open-dragged; echo "Finder says:"; finder_says | tee "$shots/finder-open.txt"
if [ -s "$shots/finder-open.txt" ]; then finder press Replace || finder press OK; sleep 8; shot open-answered; echo "then:"; finder_says; finder press OK > /dev/null; finder press Stop > /dev/null; fi
echo "in Applications now: the $(which_one) one; what runs:"; running
answered="$(which_one)"; shot open-after
if [ "$answered" = new ]; then
  echo "NOTE Finder replaced it while it ran. What the open app does now:"
  front; keys 'keystroke space'; sleep 2; shot open-still-plays; keys 'keystroke space'
  ax press Export; sleep 2; ax press "Export video"; sleep 25; shot open-exports; ax dump | grep -iE "export|couldn|fail|error" | head
fi
front; quit
check "the app and what it started end" "! pgrep -fl 'tomada-desktop|tomada-agent'"

echo "== 4. dragged over it with the app closed, the agent's engine still there"
if [ "$answered" != new ]; then
  download "$new"; drag 30; sleep 2; shot closed-dragged; echo "Finder says:"; finder_says | tee "$shots/finder-closed.txt"
  finder press Replace; sleep 10; shot closed-answered; echo "then:"; finder_says
fi
check "the new one is in Applications, by dragging and Replace" "[ \"\$(which_one)\" = new ]"
if [ "$(which_one)" != new ]; then
  echo "NOTE replaced without the mouse"; finder press Cancel > /dev/null; mv "$app" ~/.Trash/ && ditto /Volumes/Tomada/Tomada.app "$app" && xattr -r -w com.apple.quarantine "$(mark 0083)" "$app"
  check "the new one is in Applications" "[ \"\$(which_one)\" = new ]"
fi
ls /Applications | grep -i tomada; ls ~/.Trash 2> /dev/null | grep -i tomada
echo "its mark: $(xattr -p com.apple.quarantine "$app")"; codesign --verify --deep "$app" && echo "ok   it is as it was signed"

echo "== 5. the agent's old engine, before anybody allowed the new app"
ps -p "$agent" -o pid,etime,command
check "it still runs" "kill -0 $agent"
check "it still answers" "answers tool project_status '{\"project\":\"First film.toma\"}'"
check "it still draws (with the FFmpeg that is there now)" "answers tool render_png '{\"project\":\"First film.toma\",\"output\":\"old-engine-1.png\",\"frame\":200}'"
shot old-engine-drew

echo "== 6. the first start of the new one"
/usr/bin/open "$app" & sleep 12; shot new-first-start; echo "macOS says:"; gate dump | head -8
gate press Done; sleep 4; keys 'key code 53'; pkill CoreServicesUIAgent; sleep 1
check "macOS doesn't start it before it is allowed again" "! pgrep -f tomada-desktop"
# A machine can't type the password that Open Anyway asks for. So the mark is set as it is after a yes.
xattr -r -w com.apple.quarantine "$(mark 01c3)" "$app"   # Finder left 0183: a person put it here, so it runs from here
begin "$app"; shot new-allowed; gate dump 2> /dev/null | head -5
if ! pgrep -f tomada-desktop > /dev/null; then echo "NOTE the mark of a yes isn't enough here, so it is taken off"; pkill CoreServicesUIAgent; xattr -dr com.apple.quarantine "$app"; begin "$app"; shot new-unmarked; fi
check "it opens" "pgrep -f tomada-desktop"
ax dump > "$shots/ax-new-home.txt"
check "it isn't a first start: no question what to do first" "! grep -q 'What would you like to do first' '$shots/ax-new-home.txt'"
check "the notice about counts isn't said again" "! grep -q 'counts how it' '$shots/ax-new-home.txt'"
check "the film is among the recent ones" "grep -q 'First film' '$shots/ax-new-home.txt'"
quit; begin "$films/First film.toma"; shot new-film
echo "what runs:"; ps -axo pid,ppid,lstart,command | grep "Contents/MacOS/" | grep -v grep | cut -c1-230
check "the app runs from Applications, not from a hidden copy" "running | grep -q tomada-desktop && ! ps -axo command | grep -v grep | grep -q AppTranslocation"
check "the app's engines are the new one" "[ \"\$(hash \"$app/Contents/MacOS/tomada-mcp\")\" = $NEW_ENGINE ] && [ \$(pgrep -f \"$app/Contents/MacOS/tomada-mcp --root\" | wc -l) -ge 1 ]"
keys 'keystroke "," using command down'; sleep 2; ax press General; sleep 1; shot new-settings; ax dump > "$shots/ax-new-settings.txt"
# A light window: its middle is bright.
bright() { "$app/Contents/MacOS/ffmpeg" -v error -i "$1" -vf "crop=iw/3:ih/3,scale=1:1,format=gray" -f rawvideo - | od -An -tu1 | awk '{exit !($1>150)}'; }
check "the settings are kept: it was light, and is" "bright $shots/*old-settings.png && bright $shots/*new-settings.png"
keys 'key code 53'; sleep 1; keys 'keystroke space'; sleep 2; shot new-playing; keys 'keystroke space'; sleep 1

echo "== 7. the old engine and the new app on one film"
r="$(revision)"; echo "the old engine sees revision $r"
check "the old engine edits it" "answers tool edit_apply '{\"project\":\"First film.toma\",\"expected_revision\":${r:-0},\"ops\":[{\"op\":\"add_text\",\"id\":\"from-old\",\"text\":\"From the old engine\",\"font\":\"DM Sans 700\",\"size_px\":70,\"x\":640,\"y\":180,\"align\":\"center\",\"start\":0,\"duration\":30}]}'"
sleep 4; shot new-app-sees-the-edit; ax dump > "$shots/ax-new-edit.txt"
check "the open app shows the edit" "grep -q 'From the old engine' '$shots/ax-new-edit.txt'"
check "and nothing about a newer or damaged project" "! grep -iE 'newer Tomada|damaged|can.t read' '$shots/ax-new-edit.txt'"
quit; check "Cmd+Q ends the app; the agent's engine is the agent's" "! pgrep -f 'tomada-desktop|tomada-agent' && kill -0 $agent"

echo "== 8. what the project is now, to the new engine"
r="$(revision)"; tool edit_undo "{\"project\":\"First film.toma\",\"expected_revision\":${r:-0}}" 200 > /dev/null
pkill -f "tail -n +1 -f"; kill "$agent" 2> /dev/null
python3 "$repo/trial/agent.py" save "$app/Contents/MacOS" "$shots/after.json" "$films"
python3 - "$shots/before.json" "$shots/after.json" <<'P' || bad=$((bad + 1))
import json, sys
a, b = ({k.split("/")[-1]: v for k, v in json.load(open(p)).items()} for p in sys.argv[1:])
same = {p: a["First film.toma"][p] == b["First film.toma"][p] for p in ("state", "media", "pictures")}
print("ok  " if all(same.values()) else "FAIL", "the project is as the old version left it, once the agent's edit is undone", same)
sys.exit(not all(same.values()))
P
check "a new agent gets the new engine" "[ \"\$(hash \"$app/Contents/MacOS/tomada-mcp\")\" = $NEW_ENGINE ]"
echo "== the log"; cat "$log"; cp "$log" "$shots/"; ls ~/Library/Logs/DiagnosticReports/ 2> /dev/null | grep -i tomada
echo "$bad failed"; [ "$bad" = 0 ]
