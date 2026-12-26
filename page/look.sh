#!/usr/bin/env bash
# look.sh: puts the page on the server, beside the draft, and looks at it there in a browser; the pictures of it come back to look/
set -e; cd "$(dirname "$0")"; L=/root/.t3/projects/project/lab
tar cf - get-started-0.8.0 | ssh vps-new "mkdir -p $L && tar xf - -C $L && chown -R root:root $L/get-started-0.8.0"
scp -q look.mjs vps-new:/tmp/look.mjs
timeout 100 ssh vps-new 'mkdir -p /tmp/pw && cd /tmp/pw && [ -d node_modules/playwright-core ] || (npm init -y >/dev/null && timeout 60 npm install --no-audit --no-fund --ignore-scripts playwright-core@1.66.1 >/dev/null 2>&1); C=$(ls -d /root/.cache/ms-playwright/chromium-1255/chrome-linux*/chrome | head -1); rm -rf /tmp/look; PW=/tmp/pw/x.js CHROME=$C timeout 80 node /tmp/look.mjs /root/.t3/projects/project/lab/get-started-0.8.0 /tmp/look'
rm -rf look && scp -qr vps-new:/tmp/look look && ls look | wc -l
