# listen.py <out folder> <exports folder>: what the app played of Talk, held against the engine's own mix: is anything of the talk missing at a cut, and does the music go on.
# The app's sound was recorded with a codec, so levels are compared, not samples. `check`: the measures on made-up sounds.
import json, os, sys
import numpy as np

RATE, STEP = 48000, 480  # 10 ms


def wav(path):
    b = open(path, "rb").read()
    at, form = 12, None
    while at + 8 <= len(b):
        name, n = b[at:at + 4], int.from_bytes(b[at + 4:at + 8], "little")
        if name == b"fmt ":
            form = (int.from_bytes(b[at + 10:at + 12], "little"), int.from_bytes(b[at + 12:at + 16], "little"))
        if name == b"data":
            assert form and form[1] == RATE, form
            x = np.frombuffer(b[at + 8:at + 8 + n - n % (4 * form[0])], "<f4")
            return x.reshape(-1, form[0]).mean(axis=1)
        at += 8 + n + n % 2
    raise SystemExit("no sound in " + path)


def band(x, low, high):
    f = np.fft.rfft(x)
    hz = np.fft.rfftfreq(len(x), 1 / RATE)
    f[(hz < low) | (hz > high)] = 0
    return np.fft.irfft(f, len(x))


def level(x):
    n = len(x) // STEP
    return np.sqrt((x[:n * STEP].reshape(n, STEP) ** 2).mean(axis=1) + 1e-14)


def lag(a, b, most=400):
    """By how many steps a comes later than b."""
    n = min(len(a), len(b)) - most
    p, q = np.log(a + 1e-4), np.log(b + 1e-4)
    best = [(np.corrcoef(p[max(0, d):max(0, d) + n], q[max(0, -d):max(0, -d) + n])[0, 1], d) for d in range(-most, most + 1)]
    return max(best)


def runs(mask):
    out, start = [], None
    for i, m in enumerate(list(mask) + [False]):
        if m and start is None:
            start = i
        if not m and start is not None:
            out.append((start, i - start))
            start = None
    return out


def compare(app, mix):
    """Seconds of the mix. missing: stretches where the mix is loud and the app silent; holes: where the music isn't there."""
    voice, true = level(band(app, 120, 6000)), level(band(mix, 120, 6000))
    fit, d = lag(voice, true)
    a, t = voice[max(0, d):], true[max(0, -d):]
    n = min(len(a), len(t))
    a, t = a[:n], t[:n]
    loud = t > np.percentile(t, 95) * 0.1
    gain = np.median(a[loud] / t[loud])
    # The loudest within 40 ms on both sides: a step earlier or later is not missing.
    near = np.max([np.roll(a, k) for k in range(-4, 5)], axis=0)
    miss = [(s * STEP / RATE, k * 10) for s, k in runs(loud & (near < t * gain * 0.1))]
    # Its own lag around each second: the talk's own place against the mix.
    drift = []
    for s in range(200, n - 500, 200):
        if loud[s:s + 300].mean() > 0.3:
            drift.append((lag(a[s:s + 300], t[s:s + 300], 30)[1] * 10, round(s * STEP / RATE, 1)))
    tone = level(band(app, 9900, 10100))[max(0, d):][:n]
    usual = np.median(tone)
    holes = [(s * STEP / RATE, k * 10) for s, k in runs(tone < usual * 0.5) if 30 < s and s + k < n - 30]
    return dict(fit=round(float(fit), 3), seconds=n * STEP / RATE, missing=[(round(s, 2), k) for s, k in miss], drift=drift, music=round(float(usual), 4), holes=[(round(s, 2), k) for s, k in holes])


def check():
    r = np.random.default_rng(1)
    n = 40 * RATE
    talk = r.normal(0, 0.1, n) * np.repeat(r.random(n // 9600) > 0.3, 9600)
    tone = 0.05 * np.sin(2 * np.pi * 10000 * np.arange(n) / RATE)
    late = lambda x: np.concatenate([np.zeros(14400), x])
    good = compare(late(talk + tone), talk + tone)
    assert good["fit"] > 0.95 and not good["missing"] and not good["holes"], good
    on = next(i for i in range(200, 390) if np.abs(talk[i * 4800:i * 4800 + 9600]).min() >= 0 and talk[i * 4800:i * 4800 + 9600].std() > 0.09)
    cut, gone = talk.copy(), tone.copy()
    cut[on * 4800:on * 4800 + 9600] = 0
    gone[30 * RATE:30 * RATE + 4800] = 0
    bad = compare(late(cut + gone), talk + tone)
    assert len(bad["missing"]) == 1 and abs(bad["missing"][0][0] - on / 10) < 0.1 and bad["missing"][0][1] >= 100, bad
    assert len(bad["holes"]) == 1 and abs(bad["holes"][0][0] - 30) < 0.1 and 80 <= bad["holes"][0][1] <= 120, bad
    print("check ok")
    # A burst of 10 ms at 20 s, and 100 ms that are not there at 10.
    top = np.percentile(fine(band(talk, 120, 8000)), 95)
    odd = talk.copy()
    q = next(i for i in range(200, 390) if talk[i * 4800:i * 4800 + 9600].std() < 0.01)
    odd[q * 4800 + 4800:q * 4800 + 5280] = r.normal(0, 0.15, 480)
    more, less = bursts(late(odd), talk, [q / 10 + 0.1], top)
    assert len(more) == 1 and more[0][3] <= 0.02 and 5 <= more[0][1] <= 20 and not less, (more, less)
    more, less = bursts(late(cut), talk, [on / 10], top)
    assert len(less) == 1 and less[0][1] >= 100 and not more, (more, less)
    print("check of the bursts ok")
    # The second piece comes 40 ms late.
    talk = r.normal(0, 0.1, 6 * RATE)
    got = joints(late(np.concatenate([talk[:3 * RATE], np.zeros(1920), talk[3 * RATE:]])), talk, [3])
    assert got[0][1] is not None and abs(got[0][1] - 40) < 1, got
    print("check of the joints ok")
    held = 0.05 * np.sin(2 * np.pi * 10000 * np.arange(4 * RATE) / RATE)
    assert steady(held)[20:-20].min() > 0.95
    held[2 * RATE:2 * RATE + 480] = 0  # 10 ms
    assert steady(held)[20:-20].min() < 0.5, steady(held)[20:-20].min()
    print("check of the tone ok")




def fine(x, s=240):
    n = len(x) // s  # 5 ms
    return np.sqrt((x[:n * s].reshape(n, s) ** 2).mean(axis=1) + 1e-14)


def bursts(app, mix, cuts, top, faint=0.25, over=1.8):
    """What the app plays louder than anything the mix has within 40 ms, and what it leaves out: (s, ms, dB against loud speech, s from the nearest cut)."""
    a, m = band(app, 120, 8000), band(mix, 120, 8000)
    d = lag(level(a), level(m), 100)[1]
    a = a[max(0, d) * STEP:]
    n = min(len(a), len(m))
    a, m = a[:n], m[:n]
    a = a * np.sqrt((m ** 2).mean() / (a ** 2).mean())
    ea, em = fine(a), fine(m)
    wide = np.max([np.roll(em, j) for j in range(-8, 9)], axis=0)
    more = runs((ea > top * faint) & (ea > wide * over))
    wa = np.max([np.roll(ea, j) for j in range(-8, 9)], axis=0)
    less = [q for q in runs((em > top * 0.25) & (wa < em * 0.25)) if q[1] >= 2]
    say = lambda q, e: (round(q[0] * 0.005, 3), q[1] * 5, round(20 * float(np.log10(e[q[0]:q[0] + q[1]].max() / top)), 1), round(min(abs(q[0] * 0.005 - c) for c in cuts), 2))
    edge = lambda q: 40 < q[0] < len(ea) - 60
    return [say(q, ea) for q in more if edge(q)], [say(q, em) for q in less if edge(q)]


def shift(app, mix, frm, to, near):
    """Milliseconds by which this stretch of the app comes later than the mix's, looked for within 150 ms of `near` (samples); None where they don't fit."""
    a, m = app[max(0, frm + near - 7200):to + near + 7200], mix[frm:to]
    if len(a) < len(m) + 14400 or m.std() < 1e-4:
        return None
    n = len(a) + len(m)
    x = np.fft.irfft(np.fft.rfft(a, n) * np.conj(np.fft.rfft(m, n)), n)[:len(a) - len(m) + 1]
    run = np.cumsum(np.concatenate([[0], a ** 2]))
    e = np.sqrt(np.maximum(run[len(m):] - run[:-len(m)], 1e-12))
    c = x / (e * np.sqrt((m ** 2).sum()) + 1e-12)
    i = int(np.argmax(c))
    return (near + i - 7200) / 48 if c[i] > 0.5 else None


def steady(app):
    """The high tone's level each 5 ms, against its usual one."""
    e = fine(band(app, 9000, 11000))
    return e / np.median(e)


def joints(app, mix, cuts):
    """At each cut: by how many ms the next piece comes later than the one before it did, so how long nothing is heard (less than 0: both at once)."""
    a, m = band(app, 120, 6000), band(mix, 120, 6000)
    d = lag(level(a), level(m), 100)[1] * STEP
    out = []
    for c in cuts:
        k = int(c * RATE)
        before, after = shift(a, m, max(0, k - 48000), k - 2400, d), shift(a, m, k + 4800, k + 52800, d)
        out.append((round(c, 2), None if before is None or after is None else round(after - before, 1)))
    return out


if sys.argv[1:] == ["check"]:
    check()
    sys.exit()
OUT, EXPORTS = sys.argv[1:3]
if sys.argv[3:] == ["splits"]:
    e = steady(np.fromfile(f"{OUT}/splits-1-8-14.f32", "<f4").astype(float))
    on = np.flatnonzero(e > 0.5)
    e = e[on[0] + 40:on[-1] - 40]
    down = next((i for i in range(len(e)) if e[i:i + 60].max(initial=0) < 0.7), None)
    print(f"Cut: a measure: the tone's level in each half second: {[round(float(e[i:i + 100].mean()), 2) for i in range(0, len(e), 100)]}")
    if down is None:
        sys.exit("WRONG the piece never got quieter: nothing is measured here")
    low = float(e[:down - 10].min())
    print("good " if low > 0.8 else "WRONG", f"the music carries on over both splits: at its lowest {low:.2f} of its level before it is made quieter, {down * 0.005 + 0.2 + 8:.1f} s into the film")
    sys.exit(low <= 0.8)
if sys.argv[3:] == ["early"]:
    import glob, re
    cuts, whole = json.load(open(f"{EXPORTS}/Cut.json")), wav(f"{EXPORTS}/Cut.wav").astype(float)
    top = np.percentile(fine(band(whole, 120, 8000)), 95)
    for way in sorted({os.path.basename(f).split("-")[0] for f in glob.glob(f"{OUT}/Cut@*.f32")}):
        ticks, late, less_at, plays, faint = [], {}, [], {}, []
        for f in glob.glob(f"{OUT}/{way}-*.f32"):
            k, start, sec = map(int, re.findall(r"-(\d+)", os.path.basename(f)))
            near = [c - start for c in cuts if start < c < start + sec]
            app, mix = np.fromfile(f, "<f4").astype(float)[:int((sec + 0.2) * RATE)], whole[start * RATE:(start + sec) * RATE]
            more, less = bursts(app, mix, near, top)
            plays[start] = plays.get(start, 0) + 1
            ticks += [(start, ms, db) for s, ms, db, off in more if off <= 0.15]
            faint += [(start, ms, db) for s, ms, db, off in bursts(app, mix, near, top, 0.08, 1.4)[0] if off <= 0.15]
            less_at += [(round(start + s, 2), ms, db, off) for s, ms, db, off in less]
            for c, ms in joints(app, mix, near):
                late.setdefault(round(start + c, 2), []).append(ms)
        print(f"Cut: a measure: {way}: plays {plays}; {len(ticks)} ticks (from, ms, dB): {ticks}; {len(faint)} counting faint ones: {faint}; missing (s, ms, dB, from a cut): {less_at}; the next piece late by (ms): {late}")
    sys.exit()
if sys.argv[3:] == ["cuts"]:
    import glob, re
    for film in ("Cut", "CutMixed"):
        cuts, whole = json.load(open(f"{EXPORTS}/{film}.json")), wav(f"{EXPORTS}/{film}.wav").astype(float)
        top = np.percentile(fine(band(whole, 120, 8000)), 95)
        passes = extra = 0
        for f in sorted(glob.glob(f"{OUT}/{film}-*-*-*.f32")):
            k, start, sec = map(int, re.findall(r"-(\d+)", os.path.basename(f)))
            near = [c - start for c in cuts if start < c < start + sec]
            passes += len(near)
            more, less = bursts(np.fromfile(f, "<f4").astype(float)[:int((sec + 0.2) * RATE)], whole[start * RATE:(start + sec) * RATE], near, top)
            extra += sum(q[3] <= 0.15 for q in more)
            for what, qs in (("more than the mix", more), ("missing", less)):
                for s, ms, db, off in qs:
                    print(f"{film}: play {k}, at {start + s:.2f} s, {off} s from a cut: {what} for {ms} ms, {db} dB against loud speech")
        print(f"{film}: a measure: {passes} passes over a cut, a burst at {extra} of them")
    sys.exit()
cuts = json.load(open(OUT + "/cuts.json"))
wrong = 0
print("cuts at", [round(c, 2) for c in cuts])
for name, mix, at in (("before", "before", []), ("after", "after", cuts), ("after-mixed", "after", cuts)):
    if not os.path.exists(f"{OUT}/{name}.f32"):
        print("WRONG", name, "was not recorded")
        wrong += 1
        continue
    # The last second goes: the recorder still ran after Pause.
    q = compare(np.fromfile(f"{OUT}/{name}.f32", "<f4").astype(float)[:-RATE], wav(f"{EXPORTS}/{mix}.wav").astype(float))
    by = [(s, ms, round(min((abs(s - c) for c in at), default=99), 2)) for s, ms in q["missing"]]
    print(f"{name}: a measure: fits the mix {q['fit']}, {q['seconds']:.1f} s; the talk against the mix (ms, at s): {q['drift']}")
    for what, bad, more in (("nothing of the talk is missing", any(ms >= 60 for _, ms in q["missing"]), f"stretches missing (s, ms, s from the nearest cut): {by}"), ("the music never stops", bool(q["holes"]), f"holes (s, ms): {q['holes']}")):
        print("WRONG" if bad else "good ", f"{name}: {what};", more)
        wrong += bad
sys.exit(1 if wrong else 0)
