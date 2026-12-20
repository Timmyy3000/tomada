#!/usr/bin/env python3
"""Read an exported timeline with the OpenTimelineIO reference library and
print what it understood: each clip's place on the timeline, its source range,
and whether its media link resolves and covers that range.

    uv run --with opentimelineio python scripts/check_otio.py out/first-cut/v2.otio

This checks the file against the format's own reader. It is not an import
into an editing application.
"""
import json, pathlib, sys, urllib.parse

import opentimelineio as otio


def main():
    path = pathlib.Path(sys.argv[1])
    timeline = otio.adapters.read_from_file(str(path))
    rows, ok = [], True
    for track in timeline.tracks:
        for clip in track.find_clips():
            placed = clip.range_in_parent()
            ref = clip.media_reference
            url = urllib.parse.urlparse(ref.target_url)
            file = pathlib.Path(urllib.parse.unquote(url.path)) if url.scheme == "file" else path.parent / ref.target_url
            source, available = clip.source_range, ref.available_range
            covered = available is not None and available.start_time <= source.start_time and source.end_time_exclusive() <= available.end_time_exclusive()
            ok = ok and file.is_file() and covered
            rows.append({
                "track": f"{track.name} ({track.kind})",
                "clip": clip.name,
                "timeline_frames": [placed.start_time.value, placed.end_time_exclusive().value],
                "source_seconds": [source.start_time.to_seconds(), source.end_time_exclusive().to_seconds()],
                "media": ref.target_url,
                "media_found": file.is_file(),
                "source_inside_media": covered,
            })
    print(json.dumps({
        "opentimelineio": otio.__version__,
        "name": timeline.name,
        "duration_frames": timeline.duration().value,
        "rate": timeline.duration().rate,
        "clips": rows,
        "ok": ok,
    }, indent=2))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
