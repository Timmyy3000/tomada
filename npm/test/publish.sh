#!/usr/bin/env bash
# Tries the shell of npm-publish.yml (npm/publish.sh) against a stand-in npm, for: a publish npm takes its time to
# hand out, one it refuses as already there (taken by an earlier run, not shown yet), another's bytes under the same
# version, and a plain error. Nothing real is published. Usage: bash npm/test/publish.sh
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # the npm/ folder
SH="$here/publish.sh"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
BIN="$T/bin"; mkdir -p "$BIN" "$T/tgz"

# A dummy package. The stand-in npm never reads it; publish.sh sha512s it, so the test and the script agree on the bytes.
TGZ="$T/tgz/pkg.tgz"; printf 'tomada engine bytes\n' > "$TGZ"
GOOD="sha512-$(openssl dgst -sha512 -binary "$TGZ" | base64 -w0)"
OTHER="sha512-this-is-some-other-artifact-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

# The stand-in npm. It is driven by S_* in the environment and counts its `view` calls in S_STATE.
#   S_PUBLISH   ok | conflict | error     what `npm publish` does
#   S_VIEW_FIXED                          `npm view` always answers this (an artifact already there)
#   S_VIEW_AFTER n                        otherwise `npm view` is empty until after n calls, then answers S_INTEGRITY
cat > "$BIN/npm" <<'NPM'
#!/usr/bin/env bash
case "$1" in
  --version) echo "stand-in npm 0.0.0" ;;
  view)
    if [ -n "${S_VIEW_FIXED:-}" ]; then echo "$S_VIEW_FIXED"; exit 0; fi
    n=$(( $(cat "$S_STATE" 2>/dev/null || echo 0) + 1 )); echo "$n" > "$S_STATE"
    [ "$n" -gt "${S_VIEW_AFTER:-1000000}" ] && echo "${S_INTEGRITY:-}"
    ;;
  publish)
    case "${S_PUBLISH:-ok}" in
      ok) echo "+ ${2:-package}" ;;
      conflict) echo "npm error code E403" >&2; echo "npm error 403 You cannot publish over the previously published versions." >&2; exit 1 ;;
      error) echo "npm error code E500" >&2; echo "npm error 500 Internal Server Error - PUT" >&2; exit 1 ;;
    esac ;;
  *) echo "stand-in npm: unexpected '$*'" >&2; exit 2 ;;
esac
NPM
# So waiting takes no real time.
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/sleep"
chmod +x "$BIN/npm" "$BIN/sleep"

pass=0; fail=0
# case <name> <want-rc> <want-substring> -- <env assignments...>
case_run() {
  local name="$1" wrc="$2" want="$3"; shift 3; [ "$1" = "--" ] && shift
  : > "$T/count"
  local out rc
  out="$( env -i PATH="$BIN:/usr/bin:/bin" VERSION=9.9.9 EVERY=60 WAIT_SECONDS=240 \
          S_STATE="$T/count" S_INTEGRITY="$GOOD" "$@" \
          bash -c 'source "$1"; publish_one "@tomada/linux-x64" "$2"; wait_for "@tomada/linux-x64=$2"' \
          publish-test "$SH" "$TGZ" 2>&1 )" && rc=0 || rc=$?
  if [ "$rc" = "$wrc" ] && printf '%s' "$out" | grep -qF "$want"; then
    echo "ok   - $name"; pass=$((pass + 1))
  else
    echo "FAIL - $name (rc=$rc want=$wrc; looking for: $want)"; printf '%s\n' "$out" | sed 's/^/       | /'; fail=$((fail + 1))
  fi
}

# npm takes its time, then hands it out: it must wait, not stop, and then succeed.
case_run "slow, then handed out"        0 "handed out" -- S_PUBLISH=ok S_VIEW_AFTER=2
# An earlier run's publish was taken but isn't shown; publish refuses it as already there: wait, don't fail.
case_run "refused as already there"     0 "hasn't shown it yet" -- S_PUBLISH=conflict S_VIEW_AFTER=2
# Something else is on npm under this very version: a fault, before any publish.
case_run "other bytes, same version"    1 "npm has another" -- S_VIEW_FIXED="$OTHER"
# A real error from publish is not swallowed.
case_run "a real error"                 1 "could not be published" -- S_PUBLISH=error
# A retried run leaves out what npm has to the byte: nothing is published.
case_run "already there, to the byte"   0 "is on npm already" -- S_VIEW_FIXED="$GOOD"
# It is published but never handed out: it gives up with words that say to start again, not a hidden error.
case_run "never handed out, gives up"   1 "start this run again later" -- S_PUBLISH=ok S_VIEW_AFTER=1000000

echo "---"
echo "$pass passed, $fail failed"
[ "$fail" -eq 0 ]
