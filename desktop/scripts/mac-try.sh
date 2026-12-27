#!/usr/bin/env bash
# Tries Tomada.app on a clean Mac as a friend would, with a picture of the screen at each step.
#   mac-try.sh <Tomada.dmg> <folder for the pictures>
# For GitHub's Macs only: it installs the app, Claude Code and Codex, makes a film in Documents/Tomada, and presses keys.
set -uo pipefail
dmg=$1 shots=$2; mkdir -p "$shots"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
app=/Applications/Tomada.app log=~/Library/Logs/dev.tomada.desktop/tomada.log
n=0 bad=0
# A question of the system that nobody answers must not hold everything up: a time limit, and a picture of it.
limited() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV' "$s" "$@"; local e=$?; [ $e = 142 ] && { echo "no answer in $s s: $*" | cut -c1-160; shot "stuck"; }; return $e; }
osascript() { limited 25 /usr/bin/osascript "$@"; }
cliclick() { limited 25 "$(type -P cliclick)" "$@"; }
displayplacer() { limited 25 "$(type -P displayplacer)" "$@"; }
shot() { n=$((n + 1)); screencapture -x "$shots/$(printf %02d $n)-$1.png" && echo "picture $n: $1"; }
keys() { osascript -e "tell application \"System Events\" to $1" || echo "keys refused: $1"; }
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; bad=$((bad + 1)); fi; }
running() { pgrep -fl "$app/Contents/MacOS"; }
swiftc -o "$RUNNER_TEMP/ax" "$repo/desktop/scripts/mac-ax.swift" || echo "no ax"
ax() { limited 40 "$RUNNER_TEMP/ax" tomada-desktop "$@"; }
# With the bare environment the Dock gives: open passes on the one it is called with.
begin() { limited 60 env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TMPDIR="$TMPDIR" PATH=/usr/bin:/bin:/usr/sbin:/sbin /usr/bin/open "$@"; for _ in $(seq 40); do running | grep -q desktop && break; sleep 0.5; done; sleep 10; }
quit() { keys 'keystroke "q" using command down'; for _ in $(seq 20); do running > /dev/null || break; sleep 0.5; done; }

# The app gets a bare environment, without the CI that keeps usage counts off, and a release would count this Mac as a user.
echo "127.0.0.1 usage.tomada.video" | sudo tee -a /etc/hosts > /dev/null; sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder
python3 -c 'import socket, sys; sys.exit({a[4][0] for a in socket.getaddrinfo("usage.tomada.video", 443)} != {"127.0.0.1"})' || { echo "the server that counts can be reached, so nothing is started"; exit 1; }
echo "== this Mac"; sw_vers; spctl --status
brew install --quiet displayplacer > /dev/null 2>&1; displayplacer list | grep -E 'Persistent|Resolution|current|res:1(440|920)' | head -20
id=$(displayplacer list | sed -n 's/^Persistent screen id: //p' | head -1); for res in 1920x1080 1680x1050 1440x900; do displayplacer "id:$id res:$res" > /dev/null 2>&1 && break; done; sleep 2
osascript -e 'tell application "Finder" to get bounds of window of desktop'
echo "== 1. as a browser leaves the download"
cp "$dmg" ~/Downloads/Tomada.dmg
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" ~/Downloads/Tomada.dmg
open ~/Downloads/Tomada.dmg; sleep 8; shot dmg-open; ls /Volumes/
# The drag a person makes, from the one icon to the other.
place() { osascript -e 'tell application "Finder"' -e 'set b to bounds of container window of disk "Tomada"' -e "set p to position of item \"$1\" of disk \"Tomada\"" -e 'return ((item 1 of b) as text) & "," & (item 2 of b) & "," & (item 1 of p) & "," & (item 2 of p)' -e 'end tell'; }
drag() {
  IFS=, read -r wx wy x y <<< "$(place Tomada.app)"; IFS=, read -r _ _ ax ay <<< "$(place Applications)"
  echo "window at $wx,$wy; Tomada at $x,$y; Applications at $ax,$ay"
  local from="$((wx + x)),$((wy + y + $1))" to="$((wx + ax)),$((wy + ay + $1))"
  cliclick -w 300 "m:$from" "dd:$from" "dm:$((wx + (x + ax) / 2)),$((wy + (y + ay) / 2 + $1))" "dm:$to" w:800 "du:$to"; sleep 6
}
drag 0; [ -d "$app" ] || drag 30; shot dragged
if [ -d "$app" ]; then echo "ok   dragged to Applications"; else
  echo "FAIL the drag didn't copy it; copied by hand, with the browser's mark"; bad=1
  ditto /Volumes/Tomada/Tomada.app "$app" && xattr -r -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$app"
fi
[ -x "$app/Contents/MacOS/tomada-desktop" ] || { echo "no app, so nothing to try"; exit 1; }
xattr -l "$app" | grep quarantine; spctl --assess --type execute -vv "$app"
# It waits for the person's answer, so not here.
/usr/bin/open "$app" & sleep 12; shot first-start
osascript -e 'tell application "System Events" to get {name, description of static texts, name of buttons} of (windows of (every process whose name contains "CoreServicesUIAgent"))' 2>&1
"$RUNNER_TEMP/ax" CoreServicesUIAgent dump | head -20
"$RUNNER_TEMP/ax" CoreServicesUIAgent press Done & sleep 12; kill %2 2>/dev/null; keys 'key code 53'; sleep 2; shot after-done
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"; sleep 8; shot privacy-and-security
"$RUNNER_TEMP/ax" "System Settings" press "Open Anyway" & sleep 14; shot open-anyway; kill %3 2>/dev/null
"$RUNNER_TEMP/ax" CoreServicesUIAgent press Done; sleep 1; pkill CoreServicesUIAgent
osascript -e 'tell application "System Settings" to quit' 2>/dev/null; pkill -f "$app"; sleep 2
# What Open Anyway leaves behind; a machine can't type the password it asks for.
xattr -dr com.apple.quarantine "$app"

echo "== 2. a film"
mkdir -p ~/Documents/Tomada
limited 120 python3 "$repo/desktop/scripts/mac-film.py" "$app" ~/Documents/Tomada/trial; ls ~/Documents/Tomada/trial
echo "== the first start"
begin "$app"; shot first-start; check "it asks what to do first" "ax dump | grep -q 'What would you like to do first'"
ax press "Set Up the Chat…"; sleep 2; shot help-set-up-the-chat; check "the Help menu leads to the chat's setup" "ax dump | grep -q 'The chat works with one of these two'"
keys 'key code 53'; sleep 1; ax press "Keyboard Shortcuts"; sleep 2; shot help-shortcuts; keys 'key code 53'; sleep 1; ax press Skip; sleep 1; shot home-after-skip
check "Skip leads Home" "ax dump | grep -q 'Drop videos to start'"; quit

echo "== 3. the chat, set up as people do it"
begin ~/Documents/Tomada/trial/"First film.toma"; shot chat-empty; ax press "Set up the chat"; sleep 3; shot setup-choose; ax press Continue; sleep 4; shot setup-install; ax dump > "$shots/ax-setup.txt"
check "nothing is there, so it says how to install it" "grep -q 'Install Claude Code' '$shots/ax-setup.txt'"
curl -fsSL https://claude.ai/install.sh | bash > /dev/null 2>&1; sleep 10; shot setup-sign-in
check "it is noticed though Tomada was running" "ax dump | grep -q 'Sign in to Claude'"
# A stand-in that says it is signed in: nobody signs in here.
mv ~/.local/bin/claude ~/claude.kept; printf '#!/bin/sh\n[ "$1" = --version ] && echo "2.1.358 (Claude Code)"\nexit 0\n' > ~/.local/bin/claude; chmod +x ~/.local/bin/claude; sleep 6; shot setup-ready
check "and so is the sign-in" "ax dump | grep -q 'The chat is ready'"
ax press Done; mv ~/claude.kept ~/.local/bin/claude; sleep 1; quit; rm -f "$log"
npm install --global --silent --prefix "$HOME/.npm-global" @openai/codex@0.179.0; echo 'export PATH="$HOME/.npm-global/bin:$PATH"' >> ~/.zshrc
ls -l ~/.local/bin/claude ~/.npm-global/bin/codex; echo "PATH an app gets: $(launchctl getenv PATH || true)"

begin "$app"; shot home; ax dump | head -60
osascript -e 'tell application "System Events" to get {name of windows, description of windows} of (every process whose background only is false)' 2>&1 | head -5
begin ~/Documents/Tomada/trial/"First film.toma"; shot film-open; ax dump | head -150 > "$shots/ax-editor.txt"
check "the app, its engines and the agent host run" "running | grep -q tomada-mcp"; running
keys 'keystroke space'; sleep 2; shot playing-1; sleep 1; shot playing-2; sleep 1; keys 'keystroke space'
# The middle of the viewer's upper left part: a picture is never one flat black there.
lit() { "$app/Contents/MacOS/ffmpeg" -v error -i "$1" -vf "crop=iw/8:ih/8:iw*0.32:ih*0.15,scale=1:1,format=rgb24" -f rawvideo - | od -An -tu1 | awk '{exit !($1+$2+$3>90)}'; }
check "the viewer shows the film while it plays" "lit $shots/*playing-1.png"
check "and it moves" "! cmp -s <($app/Contents/MacOS/ffmpeg -v error -i $shots/*playing-1.png -vf crop=iw/4:ih/4:iw*0.31:ih*0.14 -f md5 -) <($app/Contents/MacOS/ffmpeg -v error -i $shots/*playing-2.png -vf crop=iw/4:ih/4:iw*0.31:ih*0.14 -f md5 -)"
echo "== two shots as a group, by the keys"
keys 'keystroke "a" using command down'; sleep 1; keys 'keystroke "g" using command down'; sleep 3; shot grouped
groups="$(limited 60 python3 "$repo/desktop/scripts/mac-film.py" "$app" ~/Documents/Tomada/trial --groups 2> /dev/null)"; echo "groups: $groups"
check "Cmd+A and Cmd+G put all four clips in one group" "echo '$groups' | grep -qE '^\{\"[^\"]+\": 4\}$' && ! echo '$groups' | grep -q None"
ax press Export; sleep 2; shot export-dialog; ax dump | head -80 > "$shots/ax-export.txt"
ax press "Export video"; sleep 3; shot export-running
for _ in $(seq 150); do find ~/Documents/Tomada -path '*/exports/*.mp4' | grep -q . && grep -q 'export of .* done' "$log" && break; sleep 1; done; sleep 4; shot export-done
film="$(find ~/Documents/Tomada -path '*/exports/*.mp4' | head -1)"; echo "exported: $film"
"$app/Contents/MacOS/ffprobe" -v error -show_entries stream=codec_name,width,height,nb_frames,duration -of compact "$film"
check "the file has 900 frames of H.264" "'$app/Contents/MacOS/ffprobe' -v error -select_streams v -show_entries stream=codec_name,nb_frames -of csv=p=0 '$film' | grep -q 'h264,900'"
"$app/Contents/MacOS/ffmpeg" -v error -y -i "$film" -af volumedetect -f null - 2>&1; "$app/Contents/MacOS/ffmpeg" -hide_banner -i "$film" -af volumedetect -vn -f null - 2>&1 | grep mean_volume
"$app/Contents/MacOS/ffmpeg" -v error -y -i "$film" -vf "select=eq(n\,90)" -frames:v 1 "$shots/film-frame-90.png"
# At twice the speed frame 90 of the film is frame 180 of the clip: the best match of these must be that one. Above the
# title and without colour, which the engine may convert a little differently.
like() { "$app/Contents/MacOS/ffmpeg" -hide_banner -i "$film" -i ~/Documents/Tomada/trial/clip.mp4 -filter_complex "[0:v]select=eq(n\,90),crop=1280:240:0:0,format=gray,setpts=0[a];[1:v]select=eq(n\,$1),crop=1280:240:0:0,format=gray,setpts=0[b];[a][b]psnr" -frames:v 1 -f null - 2>&1 | sed -n 's/.*average:\([0-9.]*\).*/\1/p'; }
best="$(for f in 90 178 179 180 181 182; do echo "$(like $f) dB to frame $f"; done | sort -rn)"; echo "$best"
check "the fast shot runs at twice the speed" "echo '$best' | head -1 | grep -q 'frame 180$'"
cp ~/Documents/Tomada/trial/by-the-engine.png "$shots/"
keys 'key code 53'; sleep 1
keys 'keystroke "," using command down'; sleep 3; shot settings; ax press Chat; sleep 8; shot settings-agent; ax dump | head -80 > "$shots/ax-agent.txt"
ax press General; sleep 1; ax press "Live preview"; sleep 1; keys 'key code 53'; sleep 3; shot not-live
keys 'keystroke space'; sleep 2; shot not-live-playing; keys 'keystroke space'
check "without the live preview the film shows too" "lit $shots/*not-live-playing.png"
ax dump | grep -i "couldn.t be drawn" && { echo "FAIL a part could not be drawn"; bad=$((bad + 1)); }
keys 'keystroke "," using command down'; sleep 2; ax press General; sleep 1; ax press "Live preview"; sleep 1; keys 'key code 53'; sleep 1; keys 'keystroke "h" using control down'; sleep 2; shot history
osascript -e 'tell application "System Events" to tell process "tomada-desktop" to get name of every menu bar item of menu bar 1' 2>&1

echo "== the floating preview"
# "x,y,width,height" of the small window, or of the editor's: by their width.
of() { osascript -e 'tell application "System Events" to tell process "tomada-desktop"' -e 'repeat with w in windows' -e 'set {x, y} to position of w' -e 'set {a, b} to size of w' -e "if a $1 700 then return (x as text) & \",\" & y & \",\" & a & \",\" & b" -e 'end repeat' -e 'end tell' -e 'return "none"'; }
small() { of "<"; }
at() { IFS=, read -r x y a b <<< "$(small)"; echo "$((x + a * $1 / 100)),$((y + b * $2 / 100))"; }
# Two pictures of the screen a second apart, where the small window is: the film goes on in it.
goes_on() { shot "$1-1"; sleep 1; shot "$1-2"; local c="crop=$a:$b:$x:$y" one two; one=$("$app/Contents/MacOS/ffmpeg" -v error -i "$(ls "$shots"/*"$1-1.png")" -vf "$c" -f md5 -) two=$("$app/Contents/MacOS/ffmpeg" -v error -i "$(ls "$shots"/*"$1-2.png")" -vf "$c" -f md5 -); [ -n "$one" ] && [ "$one" != "$two" ]; }
/usr/bin/open "$app"; sleep 2; ax press "Floating preview"; sleep 4; shot float-open; first="$(small)"; echo "small window: $first; editor: $(of ">")"
check "it opens, small" "[ '$first' != none ]"
if [ "$first" != none ]; then
  cliclick "m:$(at 50 40)"; sleep 1; shot float-pointed-at
  from="$(at 50 40)"; cliclick -w 60 "dd:$from" "dm:$((${from%,*} - 100)),$((${from#*,} - 60))" "dm:$((${from%,*} - 200)),$((${from#*,} - 120))" "du:$((${from%,*} - 200)),$((${from#*,} - 120))"; sleep 1; echo "pulled by its picture: $first -> $(small)"
  check "it moves by its picture" "[ '$(small)' = '$(IFS=, read -r x y a b <<< "$first"; echo "$((x - 200)),$((y - 120)),$a,$b")' ]"
  IFS=, read -r x y a b <<< "$(small)"; corner="$((x + a - 6)),$((y + b - 6))"; cliclick -w 60 "dd:$corner" "dm:$((x + a + 60)),$((y + b + 30))" "dm:$((x + a + 154)),$((y + b + 84))" "du:$((x + a + 154)),$((y + b + 84))"; sleep 1; echo "pulled by its corner: $(small)"
  check "and is sized by its corner" "[ '$(small)' = '$x,$y,$((a + 160)),$((b + 90))' ]"
  echo "a note" > "$RUNNER_TEMP/note.txt"; open -a TextEdit "$RUNNER_TEMP/note.txt"; sleep 3; shot float-other-program; cliclick "m:$(at 40 40)"; sleep 1; shot float-pointed-at-from-another-program
  # To its end and from there again: the film is half a minute long, and this Mac can take as long for a picture.
  from_start() { local left=$((32 - SECONDS + began)); [ $left -le 0 ] || sleep $left; ax press Play; began=$SECONDS; }
  ax press Play; sleep 18; ax press Play; began=$SECONDS; sleep 2; IFS=, read -r x y a b <<< "$(small)"; check "it plays over another program" "goes_on float-plays"; from_start
  osascript -e 'tell application "System Events" to tell process "tomada-desktop"' -e 'repeat with w in windows' -e 'set {a, b} to size of w' -e 'if a > 700 then' -e 'click button 1 of w' -e 'return "clicked"' -e 'end if' -e 'end repeat' -e 'end tell' 2>&1 | head -2; sleep 3
  check "the editor is closed, the small window stays" "[ '$(of ">")' = none ] && [ '$(small)' != none ]"; check "and the film goes on in it" "goes_on float-alone"
  sleep 8; check "still after a while" "goes_on float-alone-later"
  from_start; open -a TextEdit; sleep 1; keys 'keystroke "f" using {control down, command down}'; sleep 5; check "over a program that is full screen too" "goes_on float-over-full-screen"
  keys 'keystroke "f" using {control down, command down}'; sleep 4; pkill TextEdit; sleep 1
  ax press "Full screen"; sleep 2; shot float-fills-the-screen; echo "full: $(of ">") $(small)"; ax press "Leave full screen"; sleep 2; echo "back: $(small)"; shot float-back
  ax press "Open editor"; sleep 3; shot float-editor-back; check "Open editor brings it back" "[ '$(of ">")' != none ] && [ '$(small)' = none ]"
  for f in ~/Library/Logs/DiagnosticReports/tomada-desktop-*.ips; do [ -f "$f" ] && { echo "FAIL it broke down"; bad=$((bad + 1)); cp "$f" "$shots/"; python3 -c 'import json,sys; t=open(sys.argv[1]).read().split("\n",1)[1]; r=json.loads(t); print(r.get("exception"), r.get("asi")); [print("  ", r["usedImages"][f["imageIndex"]].get("name"), f.get("symbol"), f.get("symbolLocation")) for f in r["threads"][r["faultingThread"]]["frames"][:25]]' "$f"; }; done
fi

echo "== 4. closing and opening again"
quit; check "Cmd+Q ends it and all it started" "! running && grep -q 'Tomada closed' '$log'"
begin "$app"; shot reopened-home
quit; begin ~/Documents/Tomada/trial/"First film.toma"; shot reopened-film
ax press "Show Log"; sleep 3; shot show-log; ax press "Report a Problem…"; sleep 8; shot report
osascript -e 'tell application "System Events" to tell process "tomada-desktop" to click button 1 of window 1' 2>&1; sleep 6; shot closed
check "the red button ends it and all it started" "! running && [ \$(grep -c 'Tomada closed' '$log') -ge 3 ]"

echo "== 3. again, with Homebrew's"
rm -rf ~/.local/bin/claude ~/.npm-global; rm -f ~/.zshrc; brew install --quiet --cask claude-code codex 2>&1 | tail -3; ls -l /opt/homebrew/bin/claude /opt/homebrew/bin/codex
begin ~/Documents/Tomada/trial/"First film.toma"; keys 'keystroke "," using command down'; sleep 2; ax press Chat; sleep 8; shot settings-agent-homebrew; quit
echo "== a small screen"
# The window lies wholly on the screen, under the menu bar.
placed() {
  local at; at="$(osascript -e 'tell application "System Events" to tell process "tomada-desktop" to get {position, size} of window 1')"; echo "window: $at on $1 x $2"
  echo "$at" | tr -d ' ' | awk -F, -v w="$1" -v h="$2" '{exit !(NF==4 && $1>=0 && $2>=20 && $3>600 && $1+$3<=w && $2+$4<=h)}'
}
displayplacer "id:$id res:1024x768"; sleep 3; begin "$app"; shot small-screen
check "it opens wholly on a small screen" "placed 1024 768"
displayplacer "id:$id res:1920x1080"; sleep 4
osascript -e 'tell application "System Events" to tell process "tomada-desktop" to set position of window 1 to {850, 250}'; sleep 1; shot moved-right
displayplacer "id:$id res:1024x768"; sleep 5; shot screen-shrank
check "and stays on it when the screen shrinks" "placed 1024 768"
quit; displayplacer "id:$id res:1920x1080"; sleep 2
echo "== 5. the log"; cat "$log"; cp "$log" "$shots/"
check "no picture failed" "! grep 'picture error' '$log'"
check "there is a log" "[ -s '$log' ]"
# By the names of what was opened and made, not by the words: the engine says how many clips a slow frame has.
check "the log names no file and no folder" "! grep -iE 'first film|\\.(toma|mp4|png)|/Users|runner' '$log'"
check "both agents were found both times" "! grep -E '(claude|codex): not found' '$log'" && check "and the log says so" "grep -q 'codex: found' '$log'"
ls ~/Library/Logs/DiagnosticReports/ 2>/dev/null | grep -i tomada
echo "$bad failed"; [ "$bad" = 0 ]
