#!/usr/bin/env bash
# The very first publish, which npm doesn't let a GitHub workflow do: it trusts one only for packages that exist.
# Every later version goes through .github/workflows/npm-publish.yml. Delete this file then.
#
#   npm/first-publish.sh <folder with the .tgz files> <their SHA256SUMS>             only shows what would happen
#   TOKEN_FILE=<file> npm/first-publish.sh <folder> <SHA256SUMS> --publish           publishes
#
# The files must be exactly the ones in SHA256SUMS. The systems' packages go first and `tomada` last, once npm hands out
# the others, so that nobody can install a half. Run again after a fault, it leaves out what is there already.
set -euo pipefail
dir=$(cd "$1" && pwd) sums=$(realpath "$2") go=${3:-}
[ -z "$go" ] || [ "$go" = --publish ] || { echo "what is $go?" >&2; exit 2; }
registry=${REGISTRY:-https://registry.npmjs.org/}
work=$(mktemp -d) && trap 'rm -rf "$work"' EXIT
# An npm settings file of its own: nobody's sign-in or settings on this computer count. It names a variable, not a token.
printf 'registry=%s\n%s:_authToken=${FIRST_PUBLISH_TOKEN}\n' "$registry" "${registry#http*:}" > "$work/npmrc"
npm_() { (cd "$work" && FIRST_PUBLISH_TOKEN=none npm --userconfig "$work/npmrc" --globalconfig "$work/none" --cache "$work/cache" --no-update-notifier "$@"); }
field() { tar -xzOf "$1" package/package.json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(eval("(p)=>"+process.argv[1])(JSON.parse(s))))' "$2"; }

(cd "$dir" && sha256sum --check --strict "$sums")
[ "$(cd "$dir" && ls ./*.tgz | wc -l)" = "$(grep -c '\.tgz$' "$sums")" ] || { echo "error: a file that isn't in SHA256SUMS" >&2; exit 1; }
main=$(ls "$dir"/tomada-[0-9]*.tgz); version=$(field "$main" p.version)
[ "$(field "$main" p.name)" = tomada ] || { echo "error: $main isn't the package tomada" >&2; exit 1; }
files=()
for name in $(field "$main" 'Object.keys(p.optionalDependencies).join(" ")'); do
  file="$dir/$(echo "${name#@}" | tr / -)-$version.tgz"
  [ "$(field "$file" 'p.name+" "+p.version')" = "$name $version" ] && [ "$(field "$main" "p.optionalDependencies['$name']")" = "$version" ] || { echo "error: $file isn't $name $version" >&2; exit 1; }
  files+=("$file")
done
[ "$(ls "$dir"/*.tgz | wc -l)" = $((${#files[@]} + 1)) ] || { echo "error: a package that tomada doesn't name" >&2; exit 1; }

# The integrity npm has for a package's version, or nothing.
there() {
  local code; code=$(curl -sS -o "$work/said" -w '%{http_code}' "$registry${1/\//%2f}")
  case $code in
    200) node -e 'console.log(JSON.parse(require("fs").readFileSync(process.argv[1],"utf8")).versions?.[process.argv[2]]?.dist.integrity??"")' "$work/said" "$version" ;;
    404) ;;
    *) echo "error: the registry answered $code for $1" >&2; return 1 ;;
  esac
}
ours() { echo "sha512-$(openssl dgst -sha512 -binary "$1" | base64 -w0)"; }

one() {
  local file=$1 name; name=$(field "$file" p.name)
  local has; has=$(there "$name")
  if [ "$has" = "$(ours "$file")" ]; then echo "== $name $version is on npm already, this very file"; return; fi
  [ -z "$has" ] || { echo "error: npm has another $name $version" >&2; exit 1; }
  echo "== $name $version, to $registry"
  if [ "$go" != --publish ]; then npm_ publish "$file" --dry-run --ignore-scripts --access public --tag latest 2>&1 | grep -E '^npm notice [0-9.]+ ?[kMB]+ |package size|unpacked size|total files|Publishing|^\+'; return; fi
  # The token is only in this one command's environment.
  (cd "$work" && FIRST_PUBLISH_TOKEN=$(cat "${TOKEN_FILE:?names the file with the token}") npm --userconfig "$work/npmrc" --globalconfig "$work/none" --cache "$work/cache" --no-update-notifier publish "$file" --ignore-scripts --access public --tag latest)
  for _ in $(seq 60); do [ "$(there "$name")" = "$(ours "$file")" ] && { echo "   npm hands it out"; return; }; sleep 5; done
  echo "error: npm took $name but doesn't hand it out yet. Run this again later: tomada hasn't been published before it" >&2; exit 1
}
for file in "${files[@]}" "$main"; do one "$file"; done
[ "$go" = --publish ] && echo "Published." || echo "Nothing was published."
