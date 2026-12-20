#!/usr/bin/env python3
"""Turn a cuts-only Tomada timeline export (.otio) into a Kdenlive project (.kdenlive)
that opens with every cut and source trim in place and can be edited further.

    python3 scripts/otio_to_kdenlive.py out/first-cut/v2.otio out/first-cut/v2.kdenlive

Optional helper, standard library only. It needs `ffprobe` (or `--melt`), is not used
by the engine, and does not go through Kdenlive's own OTIO import. See
scripts/otio_to_kdenlive.md for what is carried, what is lost and how to render.

It refuses anything it cannot write exactly: effects, markers, transitions, nested
tracks, generated or remote media, cuts between frames, fractional frame rates,
trims past the end of a file, and media that is missing, changed or outside the
media folder. It never replaces an existing file.
"""
import argparse
import hashlib
import json
import os
import subprocess
import sys
import urllib.parse
import uuid
import xml.etree.ElementTree as ET
from fractions import Fraction

# The project is written the way Kdenlive 26.08.3 saves one (document version 1.1, MLT 7.43).
KDENLIVE_VERSION, DOCUMENT_VERSION, MLT_VERSION = "26.08.3", "1.1", "7.43.0"
NAMESPACE = uuid.UUID("6f1d0e2a-52c5-4d6b-9a55-2d1f7b0a9c11")  # for ids that depend only on the input
INTERNAL = "237"  # Kdenlive's mark on the filters and transitions it owns


class Refused(Exception):
    """The input holds something this converter will not write."""


# ---------------------------------------------------------------- time

def seconds(value, what):
    """An OTIO RationalTime as exact seconds."""
    if not isinstance(value, dict) or value.get("OTIO_SCHEMA") != "RationalTime.1":
        raise Refused(f"{what}: expected a RationalTime.1")
    rate = Fraction(str(value["rate"])).limit_denominator(1001000)
    if rate <= 0:
        raise Refused(f"{what}: rate must be positive")
    return Fraction(str(value["value"])).limit_denominator(10**6) / rate


def whole_frames(time, fps, what):
    count = time * fps
    if count.denominator != 1:
        raise Refused(f"{what}: {time} s falls between frames at {fps} fps")
    return int(count)


def clock(frame, fps):
    """A frame number as the clock text Kdenlive writes. MLT reads it back with
    lrint(seconds * fps), so the round trip is exact at whole frame rates."""
    ms = round(Fraction(frame) / fps * 1000)
    hours, ms = divmod(ms, 3600000)
    minutes, ms = divmod(ms, 60000)
    secs, ms = divmod(ms, 1000)
    return f"{hours:02d}:{minutes:02d}:{secs:02d}.{ms:03d}"


def timecode(frame, fps):
    secs, rest = divmod(frame, int(fps))
    return f"{secs // 3600:02d}:{secs // 60 % 60:02d}:{secs % 60:02d}:{rest:02d}"


# ---------------------------------------------------------------- media

def inside(path, folder):
    return os.path.commonpath([path, folder]) == folder


def locate(url, media_root, what):
    """The file a target_url names. It must be a plain file inside the media folder
    once symlinks are resolved."""
    if url.startswith("file://"):
        parsed = urllib.parse.urlparse(url)
        if parsed.netloc not in ("", "localhost"):
            raise Refused(f"{what}: media on another host is not supported ({url})")
        path = urllib.parse.unquote(parsed.path)
    elif "://" in url:
        raise Refused(f"{what}: remote media is not supported ({url})")
    else:
        path = os.path.join(media_root, url)
    path, root = os.path.realpath(path), os.path.realpath(media_root)
    if not inside(path, root):
        raise Refused(f"{what}: {url} is outside the media folder; pass --media-root for the folder that holds the media")
    if not os.path.isfile(path):
        raise Refused(f"{what}: media not found: {url}")
    return path


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def bin_hash(path):
    """Kdenlive's own clip hash: MD5 of the file, or of its first and last megabyte
    when it is larger than 2 MB. Not a security check; the SHA-256 above is."""
    size = os.path.getsize(path)
    with open(path, "rb") as file:
        if size > 2000000:
            data = file.read(1000000)
            file.seek(size - 1000000)
            data += file.read(1000000)
        else:
            data = file.read()
    return hashlib.md5(data).hexdigest()


def probe_ffprobe(path, fps, ffprobe="ffprobe"):
    """Length in timeline frames and the first picture and sound streams, the way MLT
    counts them: container duration times the frame rate, rounded."""
    try:
        run = subprocess.run([ffprobe, "-v", "error", "-show_entries", "format=duration:stream=index,codec_type:stream_disposition=attached_pic", "-of", "json", path],
                             capture_output=True, text=True)
    except OSError as error:
        raise Refused(f"could not run {ffprobe}: {error}")
    if run.returncode != 0:
        raise Refused(f"ffprobe could not read {os.path.basename(path)}: {run.stderr.strip()[-300:]}")
    info = json.loads(run.stdout)
    duration = info.get("format", {}).get("duration")
    if duration is None:
        raise Refused(f"{os.path.basename(path)}: no duration in the container")
    found = {"video": -1, "audio": -1}
    for stream in info.get("streams", []):
        kind = stream.get("codec_type")
        if kind in found and found[kind] < 0 and not stream.get("disposition", {}).get("attached_pic"):
            found[kind] = stream["index"]
    return {"length": int(Fraction(duration) * fps + Fraction(1, 2)), "video_index": found["video"], "audio_index": found["audio"]}


def probe_melt(path, fps, melt, canvas=(1920, 1080)):
    """The same three facts asked of `melt`, the engine inside Kdenlive. This is the
    only place melt is used. Pass --melt to use it instead of ffprobe."""
    import tempfile
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen")
    env.pop("DISPLAY", None)
    with tempfile.TemporaryDirectory() as folder:
        profile = os.path.join(folder, "profile")
        with open(profile, "w") as file:
            # melt 7.43 crashes on a profile file without a description
            file.write(f"description=probe\nwidth={canvas[0]}\nheight={canvas[1]}\nprogressive=1\nsample_aspect_num=1\nsample_aspect_den=1\n"
                       f"display_aspect_num={canvas[0]}\ndisplay_aspect_den={canvas[1]}\nframe_rate_num={fps.numerator}\nframe_rate_den={fps.denominator}\n")
        try:
            run = subprocess.run([melt, "-profile", profile, path, "-consumer", "xml"], capture_output=True, text=True, env=env)
        except OSError as error:
            raise Refused(f"could not run {melt}: {error}")
    start = run.stdout.find("<?xml")
    if run.returncode != 0 or start < 0:
        raise Refused(f"melt could not read {os.path.basename(path)}: {run.stderr.strip()[-300:]}")
    root = ET.fromstring(run.stdout[start:])
    node = root.find("producer") if root.find("producer") is not None else root.find("chain")
    props = {p.get("name"): p.text or "" for p in node.findall("property")} if node is not None else {}
    if not props.get("mlt_service", "").startswith("avformat"):
        raise Refused(f"melt could not read {os.path.basename(path)} as video or audio")
    return {"length": int(props["length"]), "video_index": int(props.get("video_index", -1)), "audio_index": int(props.get("audio_index", -1))}


# ---------------------------------------------------------------- read the timeline

def plain(node, what):
    """Refuse the parts of OTIO a cuts-only project cannot hold."""
    for key in ("effects", "markers"):
        if node.get(key):
            raise Refused(f"{what}: {key} are not supported")


def read_timeline(otio_path, media_root):
    try:
        with open(otio_path, encoding="utf-8") as file:
            timeline = json.load(file)
    except (OSError, ValueError) as error:
        raise Refused(f"could not read {otio_path}: {error}")
    try:
        return parse_timeline(timeline, media_root)
    except (KeyError, TypeError, ValueError, ZeroDivisionError) as error:
        raise Refused(f"not a Tomada timeline export: {type(error).__name__}: {error}")


def parse_timeline(timeline, media_root):
    if not isinstance(timeline, dict) or timeline.get("OTIO_SCHEMA") != "Timeline.1":
        raise Refused("the file is not an OTIO Timeline.1")
    tomada = (timeline.get("metadata") or {}).get("tomada") or {}
    if "frame_rate" not in tomada or "canvas" not in tomada:
        raise Refused("metadata.tomada.frame_rate and .canvas are required; OTIO itself carries no canvas size")
    fps = Fraction(str(tomada["frame_rate"]))
    if fps.denominator != 1 or fps <= 0:
        raise Refused(f"frame rate {fps} is not supported; only whole frame rates have been checked in Kdenlive")
    canvas = (int(tomada["canvas"]["width"]), int(tomada["canvas"]["height"]))
    if min(canvas) <= 0:
        raise Refused("canvas sides must be positive")
    if timeline.get("global_start_time") and seconds(timeline["global_start_time"], "global_start_time") != 0:
        raise Refused("a timeline that does not start at zero is not supported")
    stack = timeline["tracks"]
    if stack.get("OTIO_SCHEMA") != "Stack.1":
        raise Refused("timeline.tracks is not a Stack.1")
    plain(timeline, "timeline")
    plain(stack, "stack")
    if stack.get("source_range"):
        raise Refused("a trimmed stack is not supported")

    tracks = []
    for number, track in enumerate(stack["children"]):
        if track.get("OTIO_SCHEMA") != "Track.1":
            raise Refused(f"stack item {number} is a {track.get('OTIO_SCHEMA')}; only flat tracks are supported")
        kind = track.get("kind")
        label = f"track {track.get('name')!r}"
        if kind not in ("Video", "Audio"):
            raise Refused(f"{label}: kind {kind!r} is not supported")
        plain(track, label)
        if track.get("source_range"):
            raise Refused(f"{label}: a trimmed track is not supported")
        position, items = 0, []
        for index, child in enumerate(track["children"]):
            what = f"{label} item {index} ({child.get('name')!r})"
            schema = child.get("OTIO_SCHEMA")
            if schema not in ("Clip.1", "Clip.2", "Gap.1"):
                raise Refused(f"{what}: {schema} is not supported (cuts only)")
            plain(child, what)
            source = child.get("source_range")
            if not source:
                raise Refused(f"{what}: source_range is required")
            duration = whole_frames(seconds(source["duration"], what), fps, f"{what} duration")
            if duration <= 0:
                raise Refused(f"{what}: duration must be positive")
            if schema == "Gap.1":
                items.append({"type": "gap", "start": position, "duration": duration})
                position += duration
                continue
            if schema == "Clip.2":
                reference = child["media_references"][child.get("active_media_reference_key", "DEFAULT_MEDIA")]
            else:
                reference = child.get("media_reference") or {}
            if reference.get("OTIO_SCHEMA") != "ExternalReference.1":
                raise Refused(f"{what}: a {reference.get('OTIO_SCHEMA')} media reference is not supported")
            source_in = whole_frames(seconds(source["start_time"], what), fps, f"{what} source in")
            if source_in < 0:
                raise Refused(f"{what}: source in must not be negative")
            exact = (child.get("metadata") or {}).get("tomada") or {}
            expected = exact.get("media_sha256")
            if not expected:
                raise Refused(f"{what}: metadata.tomada.media_sha256 is required, so that only the exported media is linked")
            # The export repeats each cut as exact seconds. If they disagree with the frame
            # values, the clip did not sit on the frame grid and the frames are an approximation.
            for key, frames in (("start", position), ("source_in", source_in), ("duration", duration)):
                if key in exact and Fraction(str(exact[key])) * fps != frames:
                    raise Refused(f"{what}: tomada.{key} = {exact[key]} s is not frame {frames}; clips that fall between frames are not supported")
            items.append({"type": "clip", "name": child.get("name") or "", "start": position, "duration": duration, "source_in": source_in,
                          "path": locate(reference["target_url"], media_root, what), "sha256": expected})
            position += duration
        tracks.append({"name": track.get("name") or f"{kind[0]}{number + 1}", "kind": kind, "items": items, "end": position})
    if not any(item["type"] == "clip" for track in tracks for item in track["items"]):
        raise Refused("the timeline has no clips")
    return {"name": timeline.get("name") or "Sequence 1", "fps": fps, "canvas": canvas, "audio_rate": tomada.get("audio_rate"), "tracks": tracks}


# ---------------------------------------------------------------- write the project

def prop(parent, name, value=None):
    node = ET.SubElement(parent, "property", {"name": name})
    if value is not None and value != "":
        node.text = str(value)


def internal_filter(parent, ident, service, values):
    node = ET.SubElement(parent, "filter", {"id": ident})
    for name, value in values:
        prop(node, name, value)
    prop(node, "mlt_service", service)
    prop(node, "internal_added", INTERNAL)
    prop(node, "disable", 1)


def build(timeline, probe, out_dir):
    """Returns the project text and a report. `probe(path, fps)` gives a file's length in
    timeline frames and its stream indexes. Media is linked relative to `out_dir`."""
    fps, (width, height) = timeline["fps"], timeline["canvas"]
    out_dir = os.path.realpath(out_dir)
    video = [t for t in timeline["tracks"] if t["kind"] == "Video"]
    audio = [t for t in timeline["tracks"] if t["kind"] == "Audio"]
    # Kdenlive lists tracks bottom to top: audio first (the first audio track nearest the picture), then video.
    ordered = list(reversed(audio)) + video

    media = {}
    for track in timeline["tracks"]:
        for item in (i for i in track["items"] if i["type"] == "clip"):
            path = item["path"]
            if path not in media:
                found = dict(probe(path, fps), path=path, link=os.path.relpath(path, out_dir).replace(os.sep, "/"), sha256=sha256(path),
                             size=os.path.getsize(path), hash=bin_hash(path), bin_id=4 + len(media), chain=f"chain{len(media)}")
                media[path] = found  # bin ids: 2 is the Sequences folder, 3 the sequence, clips follow
            found = media[path]
            if item["sha256"] != found["sha256"]:
                raise Refused(f"clip {item['name']!r}: {found['link']} is not the exported media (SHA-256 differs)")
            if item["source_in"] + item["duration"] > found["length"]:
                raise Refused(f"clip {item['name']!r}: source frames {item['source_in']} .. {item['source_in'] + item['duration']} run past the end of "
                              f"{found['link']} ({found['length']} frames at {fps} fps)")
            if found["video_index" if track["kind"] == "Video" else "audio_index"] < 0:
                raise Refused(f"clip {item['name']!r}: {found['link']} has no {track['kind'].lower()} stream")

    total = max(t["end"] for t in timeline["tracks"])
    last = clock(total - 1, fps)  # every "out" in MLT is the last frame, not one past it
    identity = json.dumps({"name": timeline["name"], "fps": str(fps), "canvas": [width, height],
                           "tracks": [[t["name"], t["kind"], [[i["type"], i["start"], i["duration"], i.get("source_in"), i.get("sha256")] for i in t["items"]]]
                                      for t in timeline["tracks"]]}, sort_keys=True)
    sequence_uuid = "{" + str(uuid.uuid5(NAMESPACE, "sequence" + identity)) + "}"

    profile = {"description": f"{width}x{height} {fps}FPS", "width": width, "height": height, "progressive": 1,
               "sample_aspect_num": 1, "sample_aspect_den": 1, "display_aspect_num": width, "display_aspect_den": height,
               "frame_rate_num": fps.numerator, "frame_rate_den": fps.denominator, "colorspace": 709 if height >= 720 else 601}
    # No "root" attribute: MLT and Kdenlive then resolve the relative media links against the project's own folder.
    root = ET.Element("mlt", {"LC_NUMERIC": "C", "producer": "main_bin", "version": MLT_VERSION})
    ET.SubElement(root, "profile", {k: str(v) for k, v in profile.items()})

    def chain(ident, found, kind=None):
        node = ET.SubElement(root, "chain", {"id": ident, "out": clock(found["length"] - 1, fps)})
        for name, value in (("length", found["length"]), ("eof", "pause"), ("resource", found["link"]), ("mlt_service", "avformat-novalidate"),
                            ("seekable", 1), ("audio_index", found["audio_index"]), ("video_index", found["video_index"]), ("mute_on_pause", 0),
                            ("kdenlive:folderid", -1), ("kdenlive:id", found["bin_id"]),
                            ("kdenlive:control_uuid", "{" + str(uuid.uuid5(NAMESPACE, "clip" + found["sha256"] + found["link"])) + "}"),
                            ("kdenlive:clip_type", 0), ("kdenlive:file_size", found["size"]), ("kdenlive:file_hash", found["hash"])):
            prop(node, name, value)
        if kind:  # picture only on a video track, sound only on an audio track
            prop(node, "set.test_audio", int(kind == "Video"))
            prop(node, "set.test_image", int(kind == "Audio"))

    for found in media.values():
        chain(found["chain"], found)

    black = ET.SubElement(root, "producer", {"id": "producer0", "in": clock(0, fps), "out": last})
    for name, value in (("length", 2147483647), ("eof", "continue"), ("resource", "black"), ("aspect_ratio", 1), ("mlt_service", "color"),
                        ("kdenlive:playlistid", "black_track"), ("mlt_image_format", "rgba"), ("set.test_audio", 0)):
        prop(black, name, value)

    chains, filters, track_report = len(media), 0, []
    for place, track in enumerate(ordered):
        is_audio = track["kind"] == "Audio"
        items = list(track["items"])
        while items and items[-1]["type"] == "gap":  # a trailing gap holds nothing
            items.pop()
        own = {}
        playlist = ET.SubElement(root, "playlist", {"id": f"playlist{2 * place}"})
        if is_audio:
            prop(playlist, "kdenlive:audio_track", 1)
        for item in items:
            if item["type"] == "gap":
                ET.SubElement(playlist, "blank", {"length": clock(item["duration"], fps)})
                continue
            found = media[item["path"]]
            if item["path"] not in own:
                own[item["path"]] = f"chain{chains}"
                chains += 1
                root.remove(playlist)  # a chain is declared before the playlist that uses it
                chain(own[item["path"]], found, track["kind"])
                root.append(playlist)
            item["place"] = place
            entry = ET.SubElement(playlist, "entry", {"in": clock(item["source_in"], fps), "out": clock(item["source_in"] + item["duration"] - 1, fps),
                                                      "producer": own[item["path"]]})
            prop(entry, "kdenlive:id", found["bin_id"])
        spare = ET.SubElement(root, "playlist", {"id": f"playlist{2 * place + 1}"})  # Kdenlive keeps a second playlist per track for same-track mixes
        if is_audio:
            prop(spare, "kdenlive:audio_track", 1)
        used = items[-1]["start"] + items[-1]["duration"] if items else 1
        tractor = ET.SubElement(root, "tractor", {"id": f"tractor{place}", "in": clock(0, fps), "out": clock(used - 1, fps)})
        if is_audio:
            prop(tractor, "kdenlive:audio_track", 1)
        for name, value in (("kdenlive:trackheight", 75), ("kdenlive:timeline_active", 1), ("kdenlive:collapsed", 0),
                            ("kdenlive:track_name", track["name"]), ("kdenlive:thumbs_format", None), ("kdenlive:audio_rec", None)):
            prop(tractor, name, value)
        hide = "video" if is_audio else "audio"
        ET.SubElement(tractor, "track", {"hide": hide, "producer": playlist.get("id")})
        ET.SubElement(tractor, "track", {"hide": hide, "producer": spare.get("id")})
        if is_audio:
            internal_filter(tractor, f"filter{filters}", "volume", (("window", 75), ("max_gain", "20dB"), ("channel_mask", -1)))
            internal_filter(tractor, f"filter{filters + 1}", "panner", (("channel", -1), ("start", 0.5)))
            internal_filter(tractor, f"filter{filters + 2}", "audiolevel", (("iec_scale", 0), ("prefix", "meta.media.audio_level."), ("dbpeak", 1)))
            filters += 3
        track_report.append({"name": track["name"], "kind": track["kind"], "clips": [
            {"name": i["name"], "frames": [i["start"], i["start"] + i["duration"]], "source_frames": [i["source_in"], i["source_in"] + i["duration"]],
             "media": media[i["path"]]["link"]} for i in items if i["type"] == "clip"]})

    # OTIO has no link between a picture clip and its sound. A video clip and an audio clip that use the same
    # file, the same source frames and the same timeline frames are taken to be one recording and grouped, so
    # they select and move together. This is a guess from the cut, and the report lists every pair.
    groups, grouped, paired = [], [], set()
    for v in (i for t in video for i in t["items"] if i["type"] == "clip"):
        for a in (i for t in audio for i in t["items"] if i["type"] == "clip"):
            if id(a) in paired or id(v) in paired:
                continue
            if all(a[k] == v[k] for k in ("path", "start", "duration", "source_in")):
                paired.update((id(a), id(v)))
                groups.append({"type": "AVSplit", "children": [{"data": f"{a['place']}:{a['start']}:-1", "leaf": "clip", "type": "Leaf"},
                                                               {"data": f"{v['place']}:{v['start']}:-1", "leaf": "clip", "type": "Leaf"}]})
                grouped.append({"video": v["name"], "audio": a["name"], "frames": [v["start"], v["start"] + v["duration"]]})
    alone = [i["name"] for t in timeline["tracks"] for i in t["items"] if i["type"] == "clip" and id(i) not in paired]

    sequence = ET.SubElement(root, "tractor", {"id": f"tractor{len(ordered)}", "in": clock(0, fps), "out": last})
    first_video = len(audio) if video else -1
    for name, value in (("kdenlive:duration", timecode(total, fps)), ("kdenlive:maxduration", total), ("kdenlive:clipname", timeline["name"]),
                        ("kdenlive:description", None), ("kdenlive:uuid", sequence_uuid), ("kdenlive:producer_type", 17),
                        ("kdenlive:control_uuid", sequence_uuid), ("kdenlive:id", 3), ("kdenlive:clip_type", 0), ("kdenlive:folderid", 2),
                        ("kdenlive:sequenceproperties.activeTrack", max(first_video, 0)),
                        ("kdenlive:sequenceproperties.audioTarget", len(audio) - 1),
                        ("kdenlive:sequenceproperties.disablepreview", 0),
                        ("kdenlive:sequenceproperties.documentuuid", sequence_uuid),
                        ("kdenlive:sequenceproperties.hasAudio", int(bool(audio))),
                        ("kdenlive:sequenceproperties.hasVideo", int(bool(video))),
                        ("kdenlive:sequenceproperties.position", 0),
                        ("kdenlive:sequenceproperties.scrollPos", 0),
                        ("kdenlive:sequenceproperties.tracks", len(ordered) + 1),
                        ("kdenlive:sequenceproperties.tracksCount", len(ordered)),
                        ("kdenlive:sequenceproperties.verticalzoom", 1),
                        ("kdenlive:sequenceproperties.videoTarget", first_video),
                        ("kdenlive:sequenceproperties.zonein", 0),
                        ("kdenlive:sequenceproperties.zoneout", total - 1),
                        ("kdenlive:sequenceproperties.zoom", 3),
                        ("kdenlive:sequenceproperties.groups", json.dumps(groups, indent=4) + "\n"),
                        ("kdenlive:sequenceproperties.guides", "[\n]\n")):
        prop(sequence, name, value)
    ET.SubElement(sequence, "track", {"producer": "producer0"})
    for place in range(len(ordered)):
        ET.SubElement(sequence, "track", {"producer": f"tractor{place}"})
    for place, track in enumerate(ordered):  # Kdenlive's own mix and composite for each track
        node = ET.SubElement(sequence, "transition", {"id": f"transition{place}"})
        prop(node, "a_track", 0)
        prop(node, "b_track", place + 1)
        if track["kind"] == "Audio":
            values = (("mlt_service", "mix"), ("kdenlive_id", "mix"), ("internal_added", INTERNAL), ("always_active", 1), ("accepts_blanks", 1), ("sum", 1))
        else:
            values = (("compositing", 0), ("distort", 0), ("rotate_center", 0), ("mlt_service", "qtblend"), ("kdenlive_id", "qtblend"),
                      ("internal_added", INTERNAL), ("always_active", 1))
        for name, value in values:
            prop(node, name, value)
    internal_filter(sequence, f"filter{filters}", "volume", (("window", 75), ("max_gain", "20dB"), ("channel_mask", -1)))
    internal_filter(sequence, f"filter{filters + 1}", "panner", (("channel", -1), ("start", 0.5)))

    main_bin = ET.SubElement(root, "playlist", {"id": "main_bin"})
    for name, value in (("kdenlive:folder.-1.2", "Sequences"), ("kdenlive:sequenceFolder", 2),
                        ("kdenlive:docproperties.activetimeline", sequence_uuid),
                        ("kdenlive:docproperties.audioChannels", 2),
                        ("kdenlive:docproperties.documentid", int(hashlib.sha256(identity.encode()).hexdigest()[:10], 16)),
                        ("kdenlive:docproperties.enableTimelineZone", 0),
                        ("kdenlive:docproperties.enableexternalproxy", 0),
                        ("kdenlive:docproperties.enableproxy", 0),
                        ("kdenlive:docproperties.generateimageproxy", 0),
                        ("kdenlive:docproperties.generateproxy", 0),
                        ("kdenlive:docproperties.kdenliveversion", KDENLIVE_VERSION),
                        ("kdenlive:docproperties.opensequences", sequence_uuid),
                        ("kdenlive:docproperties.uuid", sequence_uuid),
                        ("kdenlive:docproperties.version", DOCUMENT_VERSION),
                        ("xml_retain", 1)):
        prop(main_bin, name, value)
    for found in media.values():
        ET.SubElement(main_bin, "entry", {"in": clock(0, fps), "out": clock(found["length"] - 1, fps), "producer": found["chain"]})
    ET.SubElement(main_bin, "entry", {"in": clock(0, fps), "out": last, "producer": sequence.get("id")})

    project = ET.SubElement(root, "tractor", {"id": f"tractor{len(ordered) + 1}", "in": clock(0, fps), "out": last})
    prop(project, "kdenlive:projectTractor", 1)
    ET.SubElement(project, "track", {"in": clock(0, fps), "out": last, "producer": sequence.get("id")})

    lost = [{"item": "clip names", "note": "Kdenlive shows a timeline clip under its file name; the names from the timeline are only in this report"},
            {"item": "exact times and clip ids", "note": "metadata.tomada is not stored in the project; cuts are kept as whole frames"}]
    if timeline["audio_rate"]:
        lost.append({"item": "audio rate", "note": f"{timeline['audio_rate']} Hz is not stored in a Kdenlive project; choose it when rendering"})
    report = {
        "sequence": timeline["name"], "frame_rate": str(fps), "canvas": [width, height], "frames": total,
        "render_range": {"in": 0, "out": total - 1,
                         "note": f"frames are numbered from 0; render frames 0 .. {total - 1} for exactly {total} frames. "
                                 "Once Kdenlive has saved the project, name this range when rendering the saved file with melt."},
        "tracks": track_report,
        "media": [{k: m[k] for k in ("link", "sha256", "length", "video_index", "audio_index")} for m in media.values()],
        "grouped": {"rule": "inferred: a video clip and an audio clip with the same file, source frames and timeline frames are grouped as one recording",
                    "pairs": grouped, "left_alone": alone},
        "lost": lost,
    }
    ET.indent(root, space=" ")
    return ET.tostring(root, encoding="unicode", xml_declaration=True) + "\n", report


# ---------------------------------------------------------------- command line

def summary(report, out):
    lines = [f"wrote {out}: {report['frames']} frames at {report['frame_rate']} fps, {report['canvas'][0]}x{report['canvas'][1]}, "
             f"{len(report['tracks'])} tracks, {len(report['media'])} media files",
             f"render range: frames {report['render_range']['in']} .. {report['render_range']['out']} (name it when rendering with melt)"]
    for pair in report["grouped"]["pairs"]:
        lines.append(f"grouped (inferred): {pair['video']!r} + {pair['audio']!r} at frames {pair['frames'][0]} .. {pair['frames'][1]}")
    if report["grouped"]["left_alone"]:
        lines.append("not grouped: " + ", ".join(repr(n) for n in report["grouped"]["left_alone"]))
    lines += [f"lost: {entry['item']}: {entry['note']}" for entry in report["lost"]]
    return "\n".join(lines)


def main(argv=None):
    ap = argparse.ArgumentParser(description="Cuts-only Tomada .otio to an editable Kdenlive project.")
    ap.add_argument("otio", help="timeline written by timeline_export")
    ap.add_argument("out", help="project to write; must end in .kdenlive and must not exist")
    ap.add_argument("--media-root", help="folder the media must be inside, and that relative links resolve against (default: the .otio file's folder)")
    ap.add_argument("--report", help="also write the report as JSON; must not exist")
    ap.add_argument("--ffprobe", default=os.environ.get("TOMADA_FFPROBE", "ffprobe"), help="ffprobe program (default: TOMADA_FFPROBE or ffprobe on PATH)")
    ap.add_argument("--melt", help="measure media with this melt program instead of ffprobe")
    args = ap.parse_args(argv)
    try:
        if not args.out.endswith(".kdenlive"):
            raise Refused("the output must end in .kdenlive")
        targets = [args.out] + ([args.report] if args.report else [])
        if args.report and os.path.realpath(args.report) == os.path.realpath(args.out):
            raise Refused("the report and the project are the same file")
        for target in targets:
            if os.path.lexists(target):
                raise Refused(f"{target} exists; choose another name or remove it yourself")
        media_root = args.media_root or os.path.dirname(os.path.abspath(args.otio))
        timeline = read_timeline(args.otio, media_root)
        if args.melt:
            probe = lambda path, fps: probe_melt(path, fps, args.melt, timeline["canvas"])
        else:
            probe = lambda path, fps: probe_ffprobe(path, fps, args.ffprobe)
        text, report = build(timeline, probe, os.path.dirname(os.path.abspath(args.out)))
        report["measured_with"] = "melt" if args.melt else "ffprobe"
        written = []
        try:
            for target, content in zip(targets, (text, json.dumps(report, indent=2) + "\n")):
                with open(target, "x", encoding="utf-8") as file:  # "x" fails rather than replace a file that appeared meanwhile
                    written.append(target)
                    file.write(content)
        except OSError as error:
            for target in written:
                os.unlink(target)
            raise Refused(f"could not write: {error}")
    except Refused as error:
        print(f"otio_to_kdenlive: refused: {error}", file=sys.stderr)
        return 2
    print(summary(report, args.out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
