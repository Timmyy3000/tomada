#!/usr/bin/env bash
# A package registry on this machine alone, with the packed packages in it, so that npx and bunx run as they will for
# everyone. The rest comes from npm's own registry through it. Usage: registry.sh <folder with the .tgz files>
set -euo pipefail
dir="${RUNNER_TEMP:-/tmp}/registry" && mkdir -p "$dir"
cat > "$dir/config.yaml" <<'YAML'
storage: ./storage
max_body_size: 200mb
uplinks: { npmjs: { url: https://registry.npmjs.org/ } }
packages:
  "@tomada/*": { access: $all, publish: $all }
  tomada: { access: $all, publish: $all }
  "**": { access: $all, proxy: npmjs }
log: { type: stdout, format: pretty, level: warn }
YAML
# Itself it comes from npm, whatever registry this shell was told to use.
npm_config_registry=https://registry.npmjs.org/ nohup npx -y verdaccio@6.11.5 --config "$dir/config.yaml" --listen 127.0.0.1:4873 > "$dir/log.txt" 2>&1 &
for _ in $(seq 90); do curl -fs http://127.0.0.1:4873/-/ping > /dev/null && break; sleep 1; done
curl -fs http://127.0.0.1:4873/-/ping > /dev/null || { cat "$dir/log.txt"; exit 1; }
# npm wants a token before it publishes anywhere; this registry takes any.
printf '//127.0.0.1:4873/:_authToken=anyone\n' >> ~/.npmrc
cd "$1"
# With the ./, or npm takes it for a repository on GitHub.
for file in ./*.tgz; do npm publish "$file" --registry http://127.0.0.1:4873/ --tag latest; done
