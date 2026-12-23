#!/usr/bin/env bash
# Tries Tomada.app on a clean Mac as a person would, with a picture of the screen at each step.
#   mac-try.sh <Tomada.dmg> <folder for the pictures>
# For GitHub's Macs: it puts the app in /Applications and a film in Documents/Tomada, and presses keys.
set -uo pipefail
dmg=$1 shots=$2; mkdir -p "$shots"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
n=0
shot() { n=$((n + 1)); screencapture -x "$shots/$(printf %02d $n)-$1.png" && echo "picture $n: $1"; }
keys() { osascript -e "tell application \"System Events\" to $1" || echo "keys refused: $1"; }
windows() { osascript -e 'tell application "System Events" to get {name, title of windows} of (every process whose background only is false)' 2>&1; }

echo "== this Mac"; sw_vers; spctl --status; csrutil status
echo "== as a browser leaves it"
cp "$dmg" ~/Downloads/Tomada.dmg
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" ~/Downloads/Tomada.dmg
spctl --assess --type open --context context:primary-signature -vv ~/Downloads/Tomada.dmg
open ~/Downloads/Tomada.dmg; sleep 8; shot dmg-open; ls -la /Volumes/
rm -rf /Applications/Tomada.app
osascript -e 'tell application "Finder" to duplicate item "Tomada.app" of disk "Tomada" to folder "Applications" of startup disk' ; sleep 3
xattr -l /Applications/Tomada.app; spctl --assess --type execute -vv /Applications/Tomada.app
open /Applications/Tomada.app; echo "open said $?"; sleep 12; shot quarantined-first-start; windows
pgrep -fl Tomada.app || echo "it doesn't run"
keys 'key code 53'; sleep 2
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"; sleep 8; shot privacy-and-security
osascript -e 'tell application "System Settings" to quit'; pkill -f Tomada.app; sleep 2

echo "== without the browser's mark, as tomada app installs it"
xattr -dr com.apple.quarantine /Applications/Tomada.app
open /Applications/Tomada.app; sleep 15; shot home; windows; pgrep -fl Tomada.app
keys 'keystroke return'; sleep 3; shot home-after-return
echo "== a film"
mkdir -p ~/Documents/Tomada
python3 "$repo/scripts/moving_graphics.py" --server /Applications/Tomada.app/Contents/MacOS/tomada-mcp --root ~/Documents/Tomada/trial --shot card > "$shots/engine.txt" 2>&1; tail -5 "$shots/engine.txt"
open ~/Documents/Tomada/trial/card.toma; sleep 12; shot film-open; pgrep -fl Tomada.app
keys 'keystroke space'; sleep 1; shot playing-1; sleep 1; shot playing-2; sleep 3; shot played
keys 'keystroke "," using command down'; sleep 2; shot settings; keys 'key code 53'; sleep 1
keys 'keystroke "h" using control down'; sleep 2; shot history
osascript -e 'tell application "System Events" to tell process "tomada-desktop" to get name of every menu bar item of menu bar 1' 2>&1
keys 'keystroke "q" using command down'; sleep 6; pgrep -fl Tomada.app && echo "still running after Cmd+Q" || echo "Cmd+Q ended it, and all it started"
echo "== its log"; cat ~/Library/Logs/dev.tomada.desktop/tomada.log
ls -la ~/Library/Logs/DiagnosticReports/ 2>/dev/null | grep -i tomada
