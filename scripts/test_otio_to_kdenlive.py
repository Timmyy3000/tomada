#!/usr/bin/env python3
"""Regression tests for otio_to_kdenlive.py. Standard library only.

    python3 scripts/test_otio_to_kdenlive.py

Media is measured by a stand-in, so most tests need neither ffprobe nor melt.
One test runs the real command when ffmpeg and ffprobe are on PATH.
"""
import contextlib, copy, hashlib, io, json, os, pathlib, shutil, subprocess, sys, tempfile, unittest
import xml.etree.ElementTree as ET
from fractions import Fraction

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import otio_to_kdenlive as convert

FPS = 30


def time(frames):
    return {"OTIO_SCHEMA": "RationalTime.1", "rate": float(FPS), "value": float(frames)}


def span(start, duration):
    return {"OTIO_SCHEMA": "TimeRange.1", "start_time": time(start), "duration": time(duration)}


def gap(duration):
    return {"OTIO_SCHEMA": "Gap.1", "name": "", "effects": [], "markers": [], "metadata": {}, "source_range": span(0, duration)}


def clip(name, file, digest, start, source_in, duration):
    return {"OTIO_SCHEMA": "Clip.1", "name": name, "effects": [], "markers": [], "source_range": span(source_in, duration),
            "media_reference": {"OTIO_SCHEMA": "ExternalReference.1", "name": file, "metadata": {}, "available_range": None, "target_url": file},
            "metadata": {"tomada": {"id": name, "media_sha256": digest, "start": str(Fraction(start, FPS)), "source_in": str(Fraction(source_in, FPS)),
                                    "duration": str(Fraction(duration, FPS))}}}


def track(name, kind, children):
    return {"OTIO_SCHEMA": "Track.1", "name": name, "kind": kind, "children": children, "effects": [], "markers": [], "metadata": {}, "source_range": None}


class Case(unittest.TestCase):
    """The first-cut shape: four seconds of talk with its voice, and a one-second insert
    from half a second into another file, on timeline frames 39 .. 69."""

    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix="otio-to-kdenlive-"))
        self.addCleanup(shutil.rmtree, self.tmp)
        self.media = self.tmp / "media"
        self.media.mkdir()
        self.hashes = {}
        for name, content in (("founder.mp4", b"founder bytes"), ("screen.mp4", b"screen bytes")):
            (self.media / name).write_bytes(content)
            self.hashes[name] = hashlib.sha256(content).hexdigest()
        self.lengths = {"founder.mp4": 120, "screen.mp4": 90}
        self.timeline = {
            "OTIO_SCHEMA": "Timeline.1", "name": "cut r2", "global_start_time": time(0),
            "metadata": {"tomada": {"audio_rate": 48000, "canvas": {"width": 320, "height": 180}, "contract": "0.2.0", "frame_rate": str(FPS)}},
            "tracks": {"OTIO_SCHEMA": "Stack.1", "name": "", "effects": [], "markers": [], "metadata": {}, "source_range": None, "children": [
                track("V1", "Video", [clip("talk", "founder.mp4", self.hashes["founder.mp4"], 0, 0, 120)]),
                track("V2", "Video", [gap(39), clip("insert", "screen.mp4", self.hashes["screen.mp4"], 39, 15, 30), gap(51)]),
                track("A1", "Audio", [clip("voice", "founder.mp4", self.hashes["founder.mp4"], 0, 0, 120)]),
            ]},
        }

    def probe(self, path, fps):
        return {"length": self.lengths[os.path.basename(path)], "video_index": 0, "audio_index": 1}

    def write(self, timeline=None, name="cut.otio"):
        path = self.media / name
        path.write_text(json.dumps(timeline or self.timeline))
        return str(path)

    def build(self, timeline=None, out_dir=None):
        model = convert.read_timeline(self.write(timeline), str(self.media))
        text, report = convert.build(model, self.probe, str(out_dir or self.media))
        return ET.fromstring(text), report, text

    def refused(self, change, message):
        timeline = copy.deepcopy(self.timeline)
        change(timeline)
        with self.assertRaises(convert.Refused) as caught:
            self.build(timeline)
        self.assertIn(message, str(caught.exception))

    def children(self, timeline=None):
        return (timeline or self.timeline)["tracks"]["children"]

    def run_main(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = convert.main(list(args))
        return code, out.getvalue(), err.getvalue()


class Written(Case):
    def test_cuts_and_trims(self):
        root, _, _ = self.build()
        tracks = {}
        for tractor in root.findall("tractor"):
            name = [p.text for p in tractor.findall("property") if p.get("name") == "kdenlive:track_name"]
            if name:
                playlist = next(p for p in root.findall("playlist") if p.get("id") == tractor.find("track").get("producer"))
                tracks[name[0]] = [(n.tag, n.get("length") or (n.get("in"), n.get("out"))) for n in playlist if n.tag in ("entry", "blank")]
        self.assertEqual(tracks["V1"], [("entry", ("00:00:00.000", "00:00:03.967"))])
        self.assertEqual(tracks["A1"], [("entry", ("00:00:00.000", "00:00:03.967"))])
        # the insert starts at frame 39 and plays source frames 15 .. 44; the trailing gap is not written
        self.assertEqual(tracks["V2"], [("blank", "00:00:01.300"), ("entry", ("00:00:00.500", "00:00:01.467"))])

    def test_no_frame_past_the_end(self):
        """Every end is the last frame, 119. Writing 120 here made a plain melt render one black frame too long."""
        root, report, _ = self.build()
        ends = [root.find("producer").get("out"), root.find("playlist[@id='main_bin']").findall("entry")[-1].get("out")]
        ends += [t.get("out") for t in root.findall("tractor")[-2:]] + [root.findall("tractor")[-1].find("track").get("out")]
        self.assertEqual(ends, ["00:00:03.967"] * 5)
        self.assertEqual((report["frames"], report["render_range"]["in"], report["render_range"]["out"]), (120, 0, 119))
        props = {p.get("name"): p.text for p in root.findall("tractor")[-2].findall("property")}
        self.assertEqual((props["kdenlive:sequenceproperties.zonein"], props["kdenlive:sequenceproperties.zoneout"]), ("0", "119"))

    def test_links_are_relative(self):
        out_dir = self.tmp / "projects" / "deep"
        out_dir.mkdir(parents=True)
        root, report, text = self.build(out_dir=out_dir)
        links = {p.text for chain in root.findall("chain") for p in chain.findall("property") if p.get("name") == "resource"}
        self.assertEqual(links, {"../../media/founder.mp4", "../../media/screen.mp4"})
        self.assertIsNone(root.get("root"))
        self.assertNotIn(str(self.tmp), text)
        self.assertNotIn(str(self.tmp), json.dumps(report))

    def test_same_input_same_bytes(self):
        self.assertEqual(self.build()[2], self.build()[2])

    def test_report_names_grouping_and_losses(self):
        root, report, _ = self.build()
        self.assertIn("inferred", report["grouped"]["rule"])
        self.assertEqual(report["grouped"]["pairs"], [{"video": "talk", "audio": "voice", "frames": [0, 120]}])
        self.assertEqual(report["grouped"]["left_alone"], ["insert"])
        self.assertEqual([entry["item"] for entry in report["lost"]], ["clip names", "exact times and clip ids", "audio rate"])
        self.assertEqual([c["name"] for t in report["tracks"] for c in t["clips"]], ["voice", "talk", "insert"])
        sequence = root.findall("tractor")[-2]
        groups = json.loads(next(p.text for p in sequence.findall("property") if p.get("name") == "kdenlive:sequenceproperties.groups"))
        # track 0 is A1 and track 1 is V1 in Kdenlive's bottom-to-top order; both clips start at frame 0
        self.assertEqual([[leaf["data"] for leaf in g["children"]] for g in groups], [["0:0:-1", "1:0:-1"]])

    def test_sound_cut_differently_is_not_grouped(self):
        timeline = copy.deepcopy(self.timeline)
        self.children(timeline)[2]["children"] = [gap(3), clip("voice", "founder.mp4", self.hashes["founder.mp4"], 3, 0, 117)]
        _, report, _ = self.build(timeline)
        self.assertEqual(report["grouped"]["pairs"], [])
        self.assertEqual(sorted(report["grouped"]["left_alone"]), ["insert", "talk", "voice"])


class Refusals(Case):
    def test_unsupported_features(self):
        def effect(t): self.children(t)[0]["children"][0]["effects"] = [{"OTIO_SCHEMA": "Effect.1"}]
        def marker(t): self.children(t)[1]["markers"] = [{"OTIO_SCHEMA": "Marker.2"}]
        def transition(t): self.children(t)[0]["children"].append({"OTIO_SCHEMA": "Transition.1", "name": "dissolve"})
        def nested(t): self.children(t)[0] = {"OTIO_SCHEMA": "Stack.1", "children": []}
        def generated(t): self.children(t)[0]["children"][0]["media_reference"] = {"OTIO_SCHEMA": "GeneratorReference.1"}
        def trimmed(t): self.children(t)[0]["source_range"] = span(0, 10)
        def offset(t): t["global_start_time"] = time(30)
        def half(t): self.children(t)[0]["children"][0]["source_range"]["duration"]["value"] = 119.5
        def between(t): self.children(t)[1]["children"][1]["metadata"]["tomada"]["source_in"] = "31/60"
        def rate(t): t["metadata"]["tomada"]["frame_rate"] = "30000/1001"
        def canvas(t): del t["metadata"]["tomada"]["canvas"]
        def empty(t): t["tracks"]["children"] = []
        for change, message in ((effect, "effects are not supported"), (marker, "markers are not supported"), (transition, "Transition.1 is not supported"),
                                (nested, "only flat tracks"), (generated, "GeneratorReference.1 media reference"), (trimmed, "trimmed track"),
                                (offset, "does not start at zero"), (half, "falls between frames"), (between, "fall between frames"),
                                (rate, "frame rate 30000/1001 is not supported"), (canvas, "canvas are required"), (empty, "no clips")):
            with self.subTest(change.__name__):
                self.refused(change, message)

    def test_media_must_be_the_exported_local_file(self):
        outside = self.tmp / "outside.mp4"
        outside.write_bytes(b"founder bytes")
        os.symlink(outside, self.media / "link.mp4")
        def url(value):
            def change(t): self.children(t)[0]["children"][0]["media_reference"]["target_url"] = value
            return change
        def no_hash(t): del self.children(t)[0]["children"][0]["metadata"]["tomada"]["media_sha256"]
        def wrong_hash(t): self.children(t)[0]["children"][0]["metadata"]["tomada"]["media_sha256"] = "0" * 64
        for name, change, message in (("remote", url("https://example.com/founder.mp4"), "remote media"),
                                      ("other host", url("file://server/share/founder.mp4"), "another host"),
                                      ("parent folder", url("../outside.mp4"), "outside the media folder"),
                                      ("absolute", url(outside.as_uri()), "outside the media folder"),
                                      ("symlink out", url("link.mp4"), "outside the media folder"),
                                      ("missing", url("gone.mp4"), "media not found"),
                                      ("folder", url("."), "media not found"),
                                      ("no hash", no_hash, "media_sha256 is required"),
                                      ("changed file", wrong_hash, "SHA-256 differs")):
            with self.subTest(name):
                self.refused(change, message)

    def test_file_url_inside_the_media_folder_is_accepted(self):
        timeline = copy.deepcopy(self.timeline)
        spaced = self.media / "my founder.mp4"
        spaced.write_bytes(b"founder bytes")
        self.lengths["my founder.mp4"] = 120
        for index in (0, 2):
            self.children(timeline)[index]["children"][0]["media_reference"]["target_url"] = spaced.as_uri()
        _, report, _ = self.build(timeline)
        self.assertEqual(report["media"][0]["link"], "my founder.mp4")

    def test_trim_past_the_end_and_missing_stream(self):
        self.lengths["screen.mp4"] = 44
        self.refused(lambda t: None, "run past the end")
        self.lengths["screen.mp4"] = 90
        self.probe = lambda path, fps: {"length": 120, "video_index": 0, "audio_index": -1}
        self.refused(lambda t: None, "has no audio stream")


class CommandLine(Case):
    def setUp(self):
        super().setUp()
        self.otio = self.write()
        self.out = str(self.tmp / "cut.kdenlive")
        real = convert.probe_ffprobe
        convert.probe_ffprobe = lambda path, fps, program: self.probe(path, fps)
        self.addCleanup(setattr, convert, "probe_ffprobe", real)

    def test_writes_project_and_report(self):
        report = str(self.tmp / "cut.report.json")
        code, out, _ = self.run_main(self.otio, self.out, "--report", report)
        self.assertEqual(code, 0)
        self.assertIn("render range: frames 0 .. 119", out)
        self.assertIn("grouped (inferred): 'talk' + 'voice'", out)
        self.assertIn("not grouped: 'insert'", out)
        self.assertIn("lost: clip names", out)
        self.assertEqual(json.loads(pathlib.Path(report).read_text())["measured_with"], "ffprobe")
        self.assertEqual(ET.parse(self.out).getroot().tag, "mlt")

    def test_never_replaces_a_file(self):
        report = self.tmp / "cut.report.json"
        for existing in (pathlib.Path(self.out), report):
            with self.subTest(existing.name):
                existing.write_text("keep me")
                code, _, err = self.run_main(self.otio, self.out, "--report", str(report))
                self.assertEqual(code, 2)
                self.assertIn("exists", err)
                self.assertEqual(existing.read_text(), "keep me")
                self.assertEqual(sorted(p.name for p in self.tmp.iterdir()), sorted(["media", existing.name]))
                existing.unlink()
        os.symlink(self.tmp / "nowhere", self.out)  # a dangling link is still somebody's file
        self.assertEqual(self.run_main(self.otio, self.out)[0], 2)

    def test_refusal_writes_nothing(self):
        timeline = copy.deepcopy(self.timeline)
        self.children(timeline)[0]["children"][0]["effects"] = [{"OTIO_SCHEMA": "Effect.1"}]
        code, _, err = self.run_main(self.write(timeline, "fx.otio"), self.out, "--report", str(self.tmp / "r.json"))
        self.assertEqual(code, 2)
        self.assertIn("refused", err)
        self.assertEqual([p.name for p in self.tmp.iterdir()], ["media"])
        self.assertEqual(self.run_main(self.otio, str(self.tmp / "cut.xml"))[0], 2)
        self.assertEqual(self.run_main(str(self.tmp / "none.otio"), self.out)[0], 2)


@unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "needs ffmpeg and ffprobe")
class RealMedia(unittest.TestCase):
    def test_ffprobe_measures_length_and_streams(self):
        with tempfile.TemporaryDirectory() as tmp:
            file = os.path.join(tmp, "clip.mp4")
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=d=2", "-f", "lavfi", "-i", "testsrc=s=64x36:r=25:d=2",
                            "-map", "0", "-map", "1", "-c:v", "mpeg4", "-c:a", "aac", file], check=True)
            self.assertEqual(convert.probe_ffprobe(file, Fraction(30)), {"length": 60, "video_index": 1, "audio_index": 0})
            self.assertEqual(convert.probe_ffprobe(file, Fraction(24))["length"], 48)


if __name__ == "__main__":
    unittest.main()
