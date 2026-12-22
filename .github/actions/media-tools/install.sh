#!/usr/bin/env bash
# Installs ffmpeg and lavapipe from ~/media-debs. When they aren't there, or don't go in, it downloads them first. The
# package servers once took ten minutes to answer, so each download has a time limit and is tried again.
set -euo pipefail
want=(ffmpeg mesa-vulkan-drivers libvulkan1)
debs=~/media-debs
quick=(-o Acquire::Retries=2 -o Acquire::http::Timeout=10 -o Acquire::https::Timeout=10)

unpack() {
  compgen -G "$debs/*.deb" > /dev/null || return 1
  sudo dpkg --force-unsafe-io -i "$debs"/*.deb > /tmp/media-debs.log 2>&1 || { tail -20 /tmp/media-debs.log; return 1; }
}
download() {
  sudo rm -rf "$debs" && mkdir -p "$debs/partial"
  # A package half in from a failed try would stop apt.
  sudo timeout -k 5 60 apt-get install -y -qq --fix-broken --no-install-recommends > /dev/null || true
  sudo timeout -k 5 45 apt-get "${quick[@]}" update -qq &&
    sudo timeout -k 5 60 apt-get "${quick[@]}" install -y -qq --no-install-recommends --download-only -o Dir::Cache::archives="$debs" "${want[@]}" &&
    # apt's own files there belong to root, and the cache can't read them.
    sudo rm -rf "$debs/partial" "$debs/lock"
}

if ! unpack; then
  for try in 1 2 3 4; do
    if [ "$try" = 4 ]; then echo "::error::ffmpeg and the Vulkan driver couldn't be installed in three tries"; exit 1; fi
    if download && unpack; then break; fi
    echo "::warning::installing ffmpeg and the Vulkan driver: try $try failed"
  done
fi
ffmpeg -hide_banner -version | head -1
ls /usr/share/vulkan/icd.d/lvp_icd*.json
