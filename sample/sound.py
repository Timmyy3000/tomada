"""sound.py <out> voice: what is said in each scene, with its pauses, in several recordings where there is an um (<out>/tries).
sound.py <out> music <seconds>: the music.
The voice is Kokoro 82M's (Apache 2.0); the guitar and the sea are worked out here."""
import os, sys
import numpy as np, soundfile as sf
out, what = sys.argv[1:3]; R = 48000
if what == "voice":
    from kokoro_onnx import Kokoro
    # What is said, and seconds of quiet between.
    # Where there are several, Tomada takes the first whose um it would cut: it does so only where the words beside it are placed well.
    SAID = {
        "harbour": [[0.5, before, 1.9, "Um.", 0.6, "I folded it this morning.", 0.5] for before in ("This is my boat, and this is the harbour.", "This is the boat, and that is the harbour.", "This is the harbour, and this is my paper boat.", "This is the boat that I made yesterday.")],
        "boat": [[0.4, "And this is the sea in the afternoon.", 2.1, "It's bigger than I thought, but the boat floats!", 0.5]],
        "lighthouse": [[0.4, "That is the lighthouse.", 1.7, "Um.", quiet, after, 0.5] for quiet, after in ((0.7, "It shows us the way home."), (1.0, "It shows us the way home."), (0.7, "I know the way home from there."), (0.7, "We can find the way home now."))],
        "evening": [[0.4, "And then the sun goes down.", 2.0, "Good night, little boat.", 1.4]],
    }
    k = Kokoro("kokoro-v1.0.onnx", "voices-v1.0.bin")
    # This release of the program gives the speed as a whole number, and the model wants what it says it wants.
    wants = {i.name: {"tensor(float)": np.float32, "tensor(int64)": np.int64, "tensor(int32)": np.int32}[i.type] for i in k.sess.get_inputs()}; run = k.sess.run; speed_now = [1.0]
    class Session:
        def __getattr__(self, name): return getattr(inner, name)
        def run(self, names, feed, *more): return run(names, {n: np.asarray([speed_now[0]] if n == "speed" else v, dtype=wants[n]) for n, v in feed.items()}, *more)
    inner = k.sess; k.sess = Session()
    def say(text):
        speed_now[0] = 0.95 if len(text) > 4 else 0.8
        s, r = k.create(text, voice="af_heart", speed=1.0, lang="en-us")
        return trim(np.asarray(s, dtype=np.float64), r)
    def trim(s, r):
        loud = np.flatnonzero(np.abs(s) > 0.01); s = s[max(0, loud[0] - 300): loud[-1] + 700]
        s = np.interp(np.arange(0, len(s), r / R), np.arange(len(s)), s); f = min(200, len(s) // 4); s[:f] *= np.linspace(0, 1, f); s[-f:] *= np.linspace(1, 0, f)
        return s
    import onnx_asr
    heard = onnx_asr.load_model("nemo-parakeet-tdt-0.6b-v3", quantization="int8")
    def hear(s): return heard.recognize(np.interp(np.arange(0, len(s), 3), np.arange(len(s)), s).astype(np.float32), sample_rate=16000)
    plain = lambda t: "".join(c for c in t.lower().replace("it is", "its").replace("harbor", "harbour") if c.isalpha() or c == " ").split()
    # A short um is hard for the voice. These ways of it are tried until the listener hears an um in its place, and nothing else.
    WAYS = [(t, v, f) for v in ("af_heart", "af_bella", "af_sarah") for f in (0.7, 0.9) for t in ("ʌm", "ʌːm", "ˈʌm.", "əm")]
    def um(way):
        text, voice, speed_now[0] = way
        s, r = k.create(text, voice=voice, speed=1.0, lang="en-us", is_phonemes=True)
        return trim(np.asarray(s, dtype=np.float64), r) * 0.8
    os.makedirs(out + "/tries", exist_ok=True)
    def keep(s, name, n):
        frames = int(np.ceil(len(s) / R * 30)); s = np.pad(s, (0, frames * R // 30 - len(s))) * (0.5 / np.abs(s).max())
        sf.write(f"{out}/tries/{name}-{n}.wav", np.stack([s, s], 1), R, subtype="PCM_16")
    for name, ways_to_say in SAID.items():
        n = 0
        for parts in ways_to_say:
            if "Um." not in parts: keep(np.concatenate([np.zeros(int(p * R)) if isinstance(p, float) else say(p) for p in parts]), name, "00"); n = 1; continue
            at = parts.index("Um."); want = [w for p in parts if isinstance(p, str) for w in plain(p)]; here = 0
            for way in WAYS:
                s = np.concatenate([um(way) if i == at else np.zeros(int(p * R)) if isinstance(p, float) else say(p) for i, p in enumerate(parts)]); got = plain(hear(s))
                if ["um" if w == "uh" else w for w in got] == want: keep(s, name, f"{n:02}"); print(name, n, parts[1], way, flush=True); n += 1; here += 1
                if here == 4: break
        if not n: raise SystemExit("no um was heard as one in " + name)
else:
    # A plucked guitar: a noise in a loop that loses its edge.
    rng = np.random.default_rng(7)
    def pluck(freq, seconds, soft):
        n = int(R / freq); a = rng.uniform(-1, 1, n); a = np.convolve(np.concatenate([a, a[:8]]), np.ones(8) / 8, "valid")[:n]; o = np.empty(int(R * seconds)); i = 0
        while i < len(o):
            m = min(n, len(o) - i); o[i:i + m] = a[:m]; a = 0.4985 * (a + np.roll(a, 1)); i += m
        return o * soft
    total = float(sys.argv[3]) + 1; music = np.zeros((int(R * total), 2)); beat = 60 / 76
    note = lambda m: 440 * 2 ** ((m - 69) / 12)
    CHORDS = [[48, 55, 60, 64, 67], [43, 55, 59, 62, 67], [45, 52, 57, 60, 64], [41, 53, 57, 60, 65]]; ORDER = [0, 2, 3, 4, 3, 2, 3, 2]; at = 0.0; bar = 0
    while at < total - 2.5:
        for i, o in enumerate(ORDER):
            t0 = int((at + i * beat / 2) * R)
            if t0 >= len(music): break
            s = pluck(note(CHORDS[bar % 4][o]), 2.6, 0.5 if o == 0 else 0.34)[: len(music) - t0]; pan = 0.35 + 0.08 * o
            music[t0:t0 + len(s), 0] += s * (1 - pan); music[t0:t0 + len(s), 1] += s * pan
        at += beat * 4; bar += 1
    for d, g in ((0.031, 0.22), (0.047, 0.18), (0.083, 0.12)):
        n = int(d * R); music[n:] += g * music[:-n, ::-1]
    n = len(music); sea = np.cumsum(rng.normal(size=(n, 2)), 0); sea -= np.stack([np.convolve(sea[:, c], np.ones(400) / 400, "same") for c in (0, 1)], 1); sea /= np.abs(sea).max(); t = np.arange(n) / R
    sea *= (0.35 + 0.3 * np.sin(2 * np.pi * t / 6.3) + 0.12 * np.sin(2 * np.pi * t / 3.9))[:, None]
    mix = music / np.abs(music).max() * 0.55 + sea * 0.16; f = int(R * 1.8); mix[-f:] *= np.linspace(1, 0, f)[:, None]; mix[:R // 4] *= np.linspace(0, 1, R // 4)[:, None]
    sf.write(f"{out}/music.wav", mix * 0.5 / np.abs(mix).max(), R, subtype="PCM_16")
