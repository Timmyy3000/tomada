#!/usr/bin/env bash
# The last step of npm-publish.yml, on its own so it can be tried with a stand-in npm (npm/test/publish.sh).
# It publishes the packages a run of npm.yml made: the engines first, all at once, then `tomada`, which must never
# be on npm without them. It waits for each to be handed out before the next kind, and a run that broke off and is
# started again leaves out what npm has already, to the byte.
#
# In from the job: VERSION, a file `engines` (one package, written `tomada-linux-x64`, a line), and `tgz/` with the
# `.tgz` files. EVERY and WAIT_SECONDS are how often it looks and how long it waits; the test makes them small.
set -euo pipefail

EVERY="${EVERY:-60}"            # seconds between looks: a line in the log a minute is enough.
WAIT_SECONDS="${WAIT_SECONDS:-2400}"   # 40 minutes for a kind to be handed out before it gives up.

# What npm would store for these bytes, to compare against what it hands out.
ours_of() { echo "sha512-$(openssl dgst -sha512 -binary "$1" | base64 -w0)"; }

# have: npm hands out our exact bytes. none: nothing under this version yet. other: something else, which is a fault.
state() {
    local has
    has="$(npm view "$1@$VERSION" dist.integrity --prefer-online 2>/dev/null || true)"
    if [ "$has" = "$2" ]; then echo have
    elif [ -z "$has" ]; then echo none
    else echo other
    fi
}

# Publishes one package unless npm has it already. Does not wait; wait_for does that for a whole kind at once.
publish_one() {
    local name="$1" file="$2" ours out
    ours="$(ours_of "$file")"
    case "$(state "$name" "$ours")" in
        have) echo "$name $VERSION is on npm already"; return 0 ;;
        other) echo "::error::npm has another $name $VERSION, not the bytes of this run"; exit 1 ;;
    esac
    # A version npm took in an earlier run but hasn't shown yet makes `npm publish` refuse it as already there. That
    # is not a failure: it means wait. Any other refusal is real and must not be hidden.
    if out="$(npm publish "$file" --access public 2>&1)"; then
        printf '%s\n' "$out"
        echo "published $name $VERSION"
    else
        printf '%s\n' "$out"
        if printf '%s' "$out" | grep -qiE 'cannot publish over|previously published|EPUBLISHCONFLICT'; then
            echo "$name $VERSION was taken by an earlier run but npm hasn't shown it yet; waiting for it"
        else
            echo "::error::$name $VERSION could not be published"; exit 1
        fi
    fi
}

# Waits until npm hands out our exact bytes for every "name=file" given, or gives up after WAIT_SECONDS.
wait_for() {
    local waited=0 pair name file ours left names=()
    for pair in "$@"; do names+=("${pair%%=*}"); done
    while :; do
        left=()
        for pair in "$@"; do
            name="${pair%%=*}"; file="${pair#*=}"; ours="$(ours_of "$file")"
            case "$(state "$name" "$ours")" in
                have) ;;
                none) left+=("$name") ;;
                other) echo "::error::npm has another $name $VERSION, not the bytes of this run"; exit 1 ;;
            esac
        done
        if [ "${#left[@]}" -eq 0 ]; then echo "npm has handed out ${names[*]} after ${waited}s"; return 0; fi
        if [ "$waited" -ge "$WAIT_SECONDS" ]; then
            echo "::error::npm still hasn't handed out ${left[*]} after ${waited}s: start this run again later"; exit 1
        fi
        echo "waited ${waited}s; still waiting for npm to hand out: ${left[*]}"
        sleep "$EVERY"; waited=$((waited + EVERY))
    done
}

main() {
    npm --version
    local names=() pairs=() name pkg file
    mapfile -t names < engines
    # The engines one after another, no wait between, then wait for all of them together.
    for name in "${names[@]}"; do
        pkg="@${name/-//}"; file="./tgz/$name-$VERSION.tgz"
        publish_one "$pkg" "$file"
        pairs+=("$pkg=$file")
    done
    wait_for "${pairs[@]}"
    # Only now the package that names them, and wait for it too.
    publish_one tomada "./tgz/tomada-$VERSION.tgz"
    wait_for "tomada=./tgz/tomada-$VERSION.tgz"
}

# Sourced by the test, which calls the functions itself; run on its own, it does the whole thing.
if [ "${BASH_SOURCE[0]:-$0}" = "$0" ]; then main "$@"; fi
