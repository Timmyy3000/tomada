"""Make a shot: what it is made from in, one film with transparency out. The same for every tool.

A shot is data: tool with its version, source, settings, length. What comes out is kept under a name worked out from all
of that, so what was made once is never made again, and a change never writes over what is on screen.
"""
import hashlib
import json
import os
import pathlib
import shutil
import signal
import subprocess
import time

QUALITY = {"preview": {"width": 320, "height": 180, "samples": 4}, "final": {"width": 960, "height": 540, "samples": 16}}


class Maker:
    def __init__(self, kept, tools, ffmpeg="ffmpeg", around=lambda command, folders: command):
        self.kept, self.tools, self.ffmpeg, self.around = pathlib.Path(kept), tools, ffmpeg, around
        self.kept.mkdir(parents=True, exist_ok=True)

    def make(self, shot, quality):
        settings = {**shot["settings"], "seconds": shot["seconds"], "fps": shot["fps"], **QUALITY[quality]}
        source = pathlib.Path(shot["source"]).read_bytes()
        what = json.dumps([shot["tool"], hashlib.sha256(source).hexdigest(), settings], sort_keys=True)
        film = self.kept / f"{hashlib.sha256(what.encode()).hexdigest()[:16]}.mov"
        if film.exists():
            return film, 0.0
        began = time.time()
        work = self.kept / f"{film.stem}.part"
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir()
        try:
            (work / "source.py").write_bytes(source)
            (work / "settings.json").write_text(json.dumps(settings))
            command, env = self.tools[shot["tool"]](work / "source.py", work / "settings.json", work / "frames")
            env = {**{k: os.environ[k] for k in ("PATH", "LANG") if k in os.environ}, "HOME": str(work), "TMPDIR": str(work), "BLENDER_USER_RESOURCES": str(work / "user"), **env}
            self.job = subprocess.Popen(self.around([str(c) for c in command], [work]), env=env, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", start_new_session=True)
            words = self.job.communicate(timeout=1500)[0]
            made = sorted((work / "frames").glob("*.png"))
            wanted = round(shot["seconds"] * shot["fps"])
            if self.job.returncode or len(made) != wanted:
                raise RuntimeError(f"{shot['tool']} ended with {self.job.returncode} and {len(made)} of {wanted} pictures: {words[-1500:]}")
            subprocess.run([self.ffmpeg, "-v", "error", "-framerate", str(shot["fps"]), "-start_number", "0", "-i", work / "frames" / "%04d.png", "-c:v", "prores_ks", "-profile:v", "4444", "-pix_fmt", "yuva444p10le", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-vf", "scale=out_color_matrix=bt709", work / "film.mov"], check=True)
            (work / "film.mov").rename(film)
        finally:
            shutil.rmtree(work, ignore_errors=True)
        return film, time.time() - began

    def stop(self):
        os.killpg(self.job.pid, signal.SIGKILL)
