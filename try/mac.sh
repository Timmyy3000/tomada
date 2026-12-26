#!/usr/bin/env bash
# The setup of the chat on a Mac, in Tomada and in Terminal, as far as the sign-in: mac.sh <claude|codex> <folder with the .dmg>
set -uo pipefail; who=$1; out=$PWD/out; mkdir -p "$out"; brew install --quiet cliclick displayplacer > /dev/null 2>&1
id=$(displayplacer list | sed -n 's/^Persistent screen id: //p' | head -1); displayplacer "id:$id res:1920x1080" > /dev/null 2>&1; sleep 2
swiftc -o /tmp/ax try/mac-ax.swift
lim() { perl -e 'alarm shift; exec @ARGV' "$@"; }
ax() { lim 40 /tmp/ax tomada-desktop "$@"; }
n=0; shot() { n=$((n + 1)); screencapture -x "$out/mac-$who-$(printf %02d $n)-$1.png"; echo "shot $n $1"; }
keys() { lim 25 osascript -e "tell application \"System Events\" to $1" || echo "refused: $1"; }
hdiutil attach -nobrowse "$(find "$2" -name '*.dmg' | head -1)" -mountpoint /tmp/dmg > /dev/null; ditto /tmp/dmg/Tomada.app /Applications/Tomada.app; xattr -dr com.apple.quarantine /Applications/Tomada.app
env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TMPDIR="$TMPDIR" PATH=/usr/bin:/bin:/usr/sbin:/sbin /usr/bin/open /Applications/Tomada.app; sleep 14; shot first
ax press "Set up"; sleep 3; [ "$who" = codex ] && { ax dump | grep -i radio; lim 40 /tmp/ax tomada-desktop dump | grep -i codex; name=$(ax dump | sed -n 's/^AXRadioButton: //p' | grep Codex | head -1); ax press "${name%% | *}"; sleep 1; }; shot choose
ax press Continue; sleep 4; shot install; ax dump | grep -vE "MenuBar" | head -40
# A window as a person's Mac opens it: zsh, and a name that is nobody's.
printf 'precmd() { PROMPT="you@Mac ~ %%%% " }\n' >> ~/.zprofile
printf '#!/bin/bash\nexport SHELL=/bin/zsh; cd ~; clear; exec env -u GITHUB_PATH PATH=/usr/bin:/bin:/usr/sbin:/sbin zsh -il\n' > /tmp/window.command; chmod +x /tmp/window.command
term() { open /tmp/window.command; sleep 7; }
paste_() { keys 'keystroke "v" using command down'; sleep 2; shot "$1"; keys 'key code 36'; }
ax press Copy; sleep 1; echo "copied: $(pbpaste)"; term; shot term-open; paste_ term-pasted
for _ in $(seq 40); do sleep 4; [ -e ~/.local/bin/$who ] && break; done; sleep 12; shot term-installed; ls -la ~/.local/bin
open -a Tomada; sleep 6; shot sign; ax dump | grep -vE "MenuBar" | head -40
ax press Copy; sleep 1; echo "copied: $(pbpaste)"; pkill Terminal; sleep 2; term; paste_ sign-pasted; sleep 10; shot sign-browser; open -a Terminal; sleep 2; shot sign-term
pkill Terminal; pkill Safari; mv ~/.local/bin/$who ~/.local/bin/kept; printf '#!/bin/sh\n[ "$1" = --version ] && echo "2.1.358 (Claude Code)"\nexit 0\n' > ~/.local/bin/$who; chmod +x ~/.local/bin/$who; open -a Tomada; sleep 8; shot ready; ax dump | grep -i ready
# Where an export goes, as it says itself.
[ "$who" = claude ] || exit 0
osascript -e 'tell application "System Events" to keystroke "q" using command down'; sleep 5; pkill -f Tomada.app; sleep 2; mkdir -p ~/Documents/Tomada/media "/tmp/films" && cp try/film/*.mp* ~/Documents/Tomada/media/ && cp "try/film/By the sea.toma" ~/Documents/Tomada/
hdiutil create -size 200m -fs APFS -volname "Holiday disk" /tmp/disk.dmg > /dev/null && hdiutil attach /tmp/disk.dmg > /dev/null && mkdir -p "/Volumes/Holiday disk/Films" && cp -R ~/Documents/Tomada/ "/Volumes/Holiday disk/Films/"
for f in "$HOME/Documents/Tomada/By the sea.toma" "/Volumes/Holiday disk/Films/By the sea.toma"; do env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TMPDIR="$TMPDIR" PATH=/usr/bin:/bin:/usr/sbin:/sbin /usr/bin/open -a Tomada "$f"; sleep 16; ax press Export; sleep 3; shot export; ax dump | grep -iE "exports|Save to"; ax press Close; sleep 1; done
