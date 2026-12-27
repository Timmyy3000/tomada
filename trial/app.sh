#!/usr/bin/env bash
# app.sh <the .dmg of this version> <the .dmg of the version before> <folder for pictures>: `npx tomada app` on a Mac, with the app named for installing.
set -uo pipefail
new=$1 old=$2 out=$3; mkdir -p "$out"; app=/Applications/Tomada.app; bad=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; bad=$((bad + 1)); fi; }
hash() { shasum -a 256 "$1" | cut -d' ' -f1; }
inside() { hdiutil attach -quiet -nobrowse -readonly -mountpoint /tmp/look "$1"; hash /tmp/look/Tomada.app/Contents/MacOS/tomada-desktop; hdiutil detach -quiet -force /tmp/look; }
quit() { osascript -e 'tell application "Tomada" to quit' > /dev/null 2>&1; for _ in $(seq 30); do pgrep -x tomada-desktop > /dev/null || return 0; sleep 0.5; done; pkill -x tomada-desktop; sleep 2; }
npxapp() { npx -y "$TOMADA" app --yes > "$out/$1.txt" 2>&1; local e=$?; sed 's/^/    | /' "$out/$1.txt"; return $e; }
echo "== nothing of this reaches the server that counts"
echo "127.0.0.1 usage.tomada.video" | sudo tee -a /etc/hosts > /dev/null; sudo dscacheutil -flushcache; sudo killall -HUP mDNSResponder
python3 -c 'import socket, sys; sys.exit({a[4][0] for a in socket.getaddrinfo("usage.tomada.video", 443)} != {"127.0.0.1"})' || { echo "FAIL not shut off"; exit 1; }
NEW=$(inside "$new") OLD=$(inside "$old"); echo "new $NEW, old $OLD"; check "two different versions" "[ '$NEW' != '$OLD' ]"
is() { hash "$app/Contents/MacOS/tomada-desktop"; }
tidy() { ls -d "${TMPDIR%/}"/tomada-* 2> /dev/null | grep -v "^$out"; hdiutil info | grep -i "tomada" | grep -v runner; }

echo "== 1. on a Mac without Tomada"
rm -rf "$app"; npxapp fresh; check "it says it is done" "[ $? = 0 ]"
check "the app is there, and is this version" "[ \"\$(is)\" = '$NEW' ]"
sleep 12; screencapture -x "$out/1-fresh.png"
check "it opened by itself, without a question of macOS" "pgrep -x tomada-desktop > /dev/null && pgrep -f '$app/Contents/MacOS/tomada-mcp' > /dev/null"
check "it carries no mark of a download" "! xattr -r '$app' 2> /dev/null | grep -q quarantine"
check "nothing is left in the temporary folder, and no disk" "[ -z \"\$(tidy)\" ]"

echo "== 2. again while it is open"
npxapp open; check "it refuses" "[ $? != 0 ]"
check "and says why" "grep -q 'Tomada is open. Close it' '$out/open.txt'"
check "the open one still runs" "pgrep -x tomada-desktop > /dev/null"

echo "== 3. over the version before, with a project"
quit; rm -rf "$app"; hdiutil attach -quiet -nobrowse -readonly -mountpoint /tmp/old "$old"; ditto /tmp/old/Tomada.app "$app"; hdiutil detach -quiet -force /tmp/old
python3 desktop/scripts/mac-film.py "$app" ~/Documents/Tomada/trial > /dev/null 2>&1; film=~/Documents/Tomada/trial/"First film.toma"; before=$(hash "$film")
check "the version before is there, with a film" "[ \"\$(is)\" = '$OLD' ] && [ -s \"\$film\" ]"
npxapp over; check "it says it is done" "[ $? = 0 ]"; check "and that it replaces the old one" "grep -q 'replaces the one that is there' '$out/over.txt'"
check "now it is this version" "[ \"\$(is)\" = '$NEW' ]"
sleep 10; screencapture -x "$out/3-over.png"; check "it runs" "pgrep -x tomada-desktop > /dev/null"
check "the film is as it was" "[ '$before' = \"\$(hash \"\$film\")\" ]"; quit
check "nothing is left behind" "[ -z \"\$(tidy)\" ]"

echo "== 4. a file that isn't the one the package names"
cp "$new" "$new.kept"; printf x | dd of="$new" bs=1 seek=1000000 conv=notrunc 2> /dev/null
npxapp changed; check "it refuses" "[ $? != 0 ]"; check "and says why" "grep -q \"isn't the expected file\" '$out/changed.txt'"
check "the app that was there still is, whole" "[ \"\$(is)\" = '$NEW' ] && codesign --verify --deep '$app'"; check "nothing of it is kept" "[ -z \"\$(tidy)\" ]"
mv "$new.kept" "$new"
echo "$bad failed"; [ "$bad" = 0 ]
