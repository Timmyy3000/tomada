#!/usr/bin/env bash
# Generate deterministic, original demo media for browser demo mode.
# Everything comes from ffmpeg lavfi sources: no third-party footage.
# Output: public/demo/*.mp4, *.jpg, music.m4a, manifest.json (media is gitignored).
# Idempotent: existing files are kept unless FORCE=1.
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=public/demo
mkdir -p "$OUT"

command -v ffmpeg >/dev/null || { echo "ffmpeg not found" >&2; exit 1; }
command -v ffprobe >/dev/null || { echo "ffprobe not found" >&2; exit 1; }

FORCE="${FORCE:-0}"
SIZE=1280x720
FPS=30
# Bitexact flags keep output byte-stable across runs on the same ffmpeg build.
VENC=(-c:v libx264 -preset veryfast -crf 30 -pix_fmt yuv420p -r "$FPS" -g 60
      -x264-params threads=1 -fflags +bitexact -flags:v +bitexact)
AENC=(-c:a aac -b:a 96k -ar 48000 -ac 2 -flags:a +bitexact)
MUX=(-movflags +faststart -map_metadata -1 -metadata:s handler_name= )

# drawtext only if a font is available; fall back to no text otherwise.
# The Windows paths cover Git Bash, where ffmpeg is a native Windows program.
FONT=""
for f in /usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf \
         /usr/share/fonts/truetype/lato/Lato-Bold.ttf \
         /System/Library/Fonts/Supplemental/Arial\ Bold.ttf \
         C:/Windows/Fonts/arialbd.ttf \
         C:/Windows/Fonts/segoeuib.ttf; do
  [[ -f "$f" ]] && { FONT="$f"; break; }
done
if [[ -z "$FONT" ]] && command -v fc-match >/dev/null; then
  FONT="$(fc-match -f '%{file}' sans:bold 2>/dev/null || true)"
fi
# Under Git Bash/MSYS a POSIX-style path means nothing to native ffmpeg.
if [[ -n "$FONT" ]] && command -v cygpath >/dev/null; then
  FONT="$(cygpath -m "$FONT")"
fi
# A quote can't be escaped inside a quoted filter value; skip text instead.
[[ "$FONT" == *"'"* ]] && FONT=""
# drawtext treats ':' as an option separator, so a drive letter ("C:/...")
# must reach it as "C\:/...". Inside single quotes the filtergraph keeps the
# backslash for drawtext, which then reads a literal colon.
font_arg() {
  local p=${FONT//\\//}
  printf "'%s'" "${p//:/\\:}"
}
label() { # label TEXT -> ",drawtext=..." or ""
  [[ -n "$FONT" ]] || return 0
  printf ",drawtext=fontfile=%s:text='%s':fontcolor=white:fontsize=56:x=64:y=h-120:box=1:boxcolor=black@0.45:boxborderw=18" "$(font_arg)" "$1"
}

made=()
skipped=()

video() { # video NAME DURATION VIDEO_SRC LABEL [AUDIO_SRC]
  local name=$1 dur=$2 vsrc=$3 text=$4 asrc=${5:-}
  local file="$OUT/$name.mp4" thumb="$OUT/$name.jpg"
  if [[ "$FORCE" != 1 && -s "$file" && -s "$thumb" ]]; then skipped+=("$name"); return; fi
  local vf="format=yuv420p$(label "$text")"
  if [[ -n "$asrc" ]]; then
    ffmpeg -nostdin -loglevel error -y -f lavfi -i "$vsrc" -f lavfi -i "$asrc" \
      -t "$dur" -vf "$vf" "${VENC[@]}" "${AENC[@]}" -shortest "${MUX[@]}" "$file"
  else
    ffmpeg -nostdin -loglevel error -y -f lavfi -i "$vsrc" \
      -t "$dur" -vf "$vf" "${VENC[@]}" -an "${MUX[@]}" "$file"
  fi
  ffmpeg -nostdin -loglevel error -y -i "$file" -frames:v 1 -q:v 4 -fflags +bitexact "$thumb"
  made+=("$file" "$thumb")
}

# Street: busy synthetic test pattern, ambient hum.
video street 8 "testsrc2=size=$SIZE:rate=$FPS" "Street" \
  "anoisesrc=color=brown:amplitude=0.08:seed=7:sample_rate=48000"

# Interview: slow gradient "talking head" backdrop, speech-like audio
# (a 140-220 Hz voiced tone with syllable-rate amplitude envelope and pauses).
video interview 72 "gradients=size=$SIZE:rate=$FPS:c0=0x1b2340:c1=0x324DE4:c2=0x0e1020:n=3:speed=0.004:seed=11" "Interview" \
  "aevalsrc='0.35*sin(2*PI*(170+40*sin(2*PI*0.7*t))*t)*(0.5+0.5*sin(2*PI*4*t))*gt(sin(2*PI*0.23*t)+0.35,0)|0.35*sin(2*PI*(170+40*sin(2*PI*0.7*t))*t)*(0.5+0.5*sin(2*PI*4*t))*gt(sin(2*PI*0.23*t)+0.35,0)':s=48000"

# Product: silent b-roll, zooming fractal.
video product 8 "mandelbrot=size=$SIZE:rate=$FPS:start_scale=2:end_scale=0.3:maxiter=256" "Product"

# Beach: warm slow gradient, pink-noise surf.
video beach 20 "gradients=size=$SIZE:rate=$FPS:c0=0xf2c38b:c1=0x4fb3d9:c2=0x1f6f9c:n=3:speed=0.006:seed=3" "Beach" \
  "anoisesrc=color=pink:amplitude=0.15:seed=3:sample_rate=48000,volume='0.6+0.4*sin(2*PI*0.12*t)':eval=frame"

# Harbor: SMPTE bars, low drone.
video harbor 12 "smptehdbars=size=$SIZE:rate=$FPS" "Harbor" \
  "sine=frequency=110:sample_rate=48000,volume=0.25"

# Music: 30 s arpeggio (A minor, 120 bpm eighth notes) with a quiet bass.
MUSIC="$OUT/music.m4a"
if [[ "$FORCE" != 1 && -s "$MUSIC" ]]; then
  skipped+=(music)
else
  NOTE="(220*pow(2,(if(eq(mod(floor(t*4),4),0),0,if(eq(mod(floor(t*4),4),1),3,if(eq(mod(floor(t*4),4),2),7,12))))/12))"
  ENV="exp(-6*mod(t,0.25))"
  EXPR="0.3*sin(2*PI*$NOTE*t)*$ENV+0.12*sin(2*PI*55*t)"
  ffmpeg -nostdin -loglevel error -y -f lavfi -i "aevalsrc='$EXPR|$EXPR':s=48000:d=30" \
    "${AENC[@]}" -b:a 128k "${MUX[@]}" "$MUSIC"
  made+=("$MUSIC")
fi

# Manifest from ffprobe (always regenerated; cheap).
python3 - "$OUT" <<'PY'
import json, subprocess, sys
from fractions import Fraction
from pathlib import Path

out = Path(sys.argv[1])
items = []
for p in sorted(out.iterdir()):
    if p.suffix not in (".mp4", ".m4a"):
        continue
    info = json.loads(subprocess.check_output(
        ["ffprobe", "-v", "error", "-print_format", "json", "-show_format", "-show_streams", str(p)]))
    v = next((s for s in info["streams"] if s["codec_type"] == "video"), None)
    a = next((s for s in info["streams"] if s["codec_type"] == "audio"), None)
    item = {
        "name": p.name,
        "kind": "video" if v else "audio",
        "durationSeconds": round(float(info["format"]["duration"]), 3),
        "width": v["width"] if v else None,
        "height": v["height"] if v else None,
        "hasAudio": a is not None,
        "fps": round(float(Fraction(v["avg_frame_rate"])), 3) if v else None,
        "sizeBytes": p.stat().st_size,
    }
    thumb = p.with_suffix(".jpg")
    if v and thumb.exists():
        item["thumbnail"] = thumb.name
    items.append(item)
(out / "manifest.json").write_text(json.dumps({"version": 1, "items": items}, indent=2) + "\n")
PY

echo "demo media in $OUT"
for f in "${made[@]}"; do echo "  made    $f"; done
for n in "${skipped[@]}"; do echo "  kept    $n (FORCE=1 to rebuild)"; done
echo "  wrote   $OUT/manifest.json"
du -sh "$OUT" | awk '{print "  total   "$1}'
