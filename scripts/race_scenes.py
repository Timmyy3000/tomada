"""The scenes of scripts/race.py, each written once as plain data and then the
way each tool is meant to be used: operations for Tomada, a GSAP page for
HyperFrames, a component for Remotion, a filter graph and subtitles for FFmpeg.

Moves are linear in every tool, so each draws the same picture.
"""
import json, pathlib, subprocess

W, H, FPS, SECONDS = 1920, 1080, 30, 10
FONT = pathlib.Path(__file__).resolve().parent.parent / "fixtures" / "fonts" / "Inter-Bold.otf"
SCENES = ["cut", "words", "layers", "masked", "glow", "page"]
# The frame asked for on its own: mid-dissolve, every word up, mid-move.
STILL = {"cut": 210, "words": 245, "layers": 150, "masked": 150, "glow": 150, "page": 150}
WORDS = "make every single frame count when the story moves fast and nobody wants to wait for a progress bar again".split()
COLORS = ["#ff6b4a", "#ffd166", "#06d6a0", "#4cc9f0", "#b388ff", "#f4f1ea"]
CARD = "M10 0H62A10 10 0 0 1 72 10V38A10 10 0 0 1 62 48H10A10 10 0 0 1 0 38V10A10 10 0 0 1 10 0Z"
BLUR, GLOW, ZOOM, AIM = 40, 0.6, 2.1, (700, 420)  # BLUR is a radius: sigma is a third of it

GLOW_WGSL = """/* tomada effect
{ "name": "halo", "version": "1.0.0", "description": "Lays a soft copy of the picture over it as light.",
  "use_when": "Bright shots that should bloom.", "fails_when": "The shot is already pale.",
  "kind": "filter", "inputs": ["picture"],
  "params": [{ "name": "amount", "type": "number", "label": "Amount", "unit": "fraction", "min": 0, "max": 1, "default": 0.6 }] }
*/
fn effect(uv: vec2f) -> vec4f {
    let c = sample(uv);
    let soft = blur(uv, 16.0).rgb * params.amount;
    return vec4f(1.0 - (1.0 - c.rgb) * (1.0 - soft), c.a);
}
"""


def words(change=None):
    out = [{"text": w, "x": 330 + 420 * (i % 4), "y": 230 + 190 * (i // 4), "size": 92, "start": i * 0.4} for i, w in enumerate(WORDS)]
    if change:
        out[7]["text"] = change
    return out


def layers(change=None):
    out = []
    for i in range(300):
        x, y = 48 + 96 * (i % 20), 36 + 72 * (i // 20)
        out.append({"text": f"{i:03d}" if i % 2 else None, "color": COLORS[i // 2 % 6], "x": x, "y": y, "dx": i * 37 % 81 - 40, "dy": i * 53 % 61 - 30, "turn": i * 29 % 91 - 45})
    if change:
        out[151]["text"] = change
    return out


def behind(change=None):
    return [{"text": change or "BEHIND", "size": 420, "y": 640, "x0": 1100, "x1": 820}, {"text": "in between", "size": 120, "y": 860, "x0": 700, "x1": 1000}]


def run(*command, **options):
    subprocess.run([str(c) for c in command], check=True, timeout=900, **options)


def metrics():
    """Ascent and descent of the font per em, and libass's size for one em: it measures by the Windows metrics."""
    from fontTools.ttLib import TTFont
    f = TTFont(FONT)
    em = f["head"].unitsPerEm
    return f["hhea"].ascent / em, -f["hhea"].descent / em, (f["OS/2"].usWinAscent + f["OS/2"].usWinDescent) / em


def page_svg():
    """A page of 120 cards with outlined labels, bars and lines: some 600 paths."""
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTFont
    font = TTFont(FONT)
    glyphs, cmap, em = font.getGlyphSet(), font.getBestCmap(), font["head"].unitsPerEm

    def label(text, x, y, size):
        k, out = size / em, ""
        for ch in text:
            pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.2f}")
            glyphs[cmap[ord(ch)]].draw(TransformPen(pen, (k, 0, 0, -k, x, y)))
            out += pen.getCommands()
            x += glyphs[cmap[ord(ch)]].width * k
        return out
    box = lambda x, y, w, h: f"M{x:.1f} {y:.1f}H{x + w:.1f}V{y + h:.1f}H{x:.1f}Z"
    path = lambda d, fill: f'<path d="{d}" fill="{fill}"/>'
    parts = [path(box(0, 0, W, H), "#f4f1ea")]
    for i in range(120):
        x, y, color = 12 + 158.5 * (i % 12), 10 + 107 * (i // 12), COLORS[i % 5]
        bars = [box(x + 8 + 17 * b, y + 88 - (i * 7 + b * 13) % 50, 12, (i * 7 + b * 13) % 50 + 1) for b in range(8)]
        parts += [path(box(x, y, 148, 97), "#ffffff"), path(box(x, y, 148, 4), color), path(label(f"{WORDS[i % 20]} {i:03d}", x + 8, y + 24, 13), "#1d1d1f"), path("".join(bars[::2]), "#1d1d1f"), path("".join(bars[1::2]), color)]
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}">{"".join(parts)}</svg>'


# ---- Media every tool reads -------------------------------------------------

def make_media(out):
    out.mkdir(parents=True, exist_ok=True)
    tags = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]
    camera = ["-c:v", "libx264", "-preset", "medium", "-crf", "18", "-g", "60", *tags]
    yuv = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
    ff = ["ffmpeg", "-v", "error", "-y"]
    # Moving, detailed, with grain, as a camera's footage has.
    if not (out / "a.mp4").exists():
        run(*ff, "-f", "lavfi", "-i", f"mandelbrot=s={W}x{H}:rate={FPS}:start_scale=2:end_scale=0.05:end_pts=400:inner=mincol", "-t", 12, "-vf", f"noise=alls=7:allf=t,{yuv}", *camera, out / "a.mp4")
    if not (out / "b.mp4").exists():
        run(*ff, "-f", "lavfi", "-i", f"gradients=s={W}x{H}:rate={FPS}:n=6:speed=0.03:seed=7:c0=0x264653:c1=0x2a9d8f:c2=0xe9c46a:c3=0xf4a261:c4=0xe76f51:c5=0x1d3557", "-t", 12, "-vf", f"noise=alls=7:allf=t,{yuv}", *camera, out / "b.mp4")
    # A rough walking figure, white on black, soft at the edge.
    if not (out / "matte.mp4").exists():
        figure = r"{\an7\pos(0,0)\move(620,0,1040,0)\bord0\shad0\blur2\c&HFFFFFF&\p1}m 0 1080 b -20 700 40 520 200 500 b 90 470 80 180 230 180 b 380 180 370 470 260 500 b 420 520 480 700 460 1080{\p0}"
        (out / "matte.ass").write_text(ass(["Dialogue: 0,0:00:00.00,0:00:12.00,D,,0,0,0,," + figure]))
        run(*ff, "-f", "lavfi", "-i", f"color=black:s={W}x{H}:r={FPS}:d=12", "-vf", f"ass=matte.ass,{yuv}", "-c:v", "libx264", "-crf", "10", "-g", "60", *tags, "matte.mp4", cwd=out)
    # The same cutout for tools that take a transparent video.
    if not (out / "person.webm").exists():
        run(*ff, "-i", out / "a.mp4", "-i", out / "matte.mp4", "-filter_complex", "[1]format=gray,scale=in_range=tv:out_range=pc[m];[0][m]alphamerge,format=yuva420p", "-t", 10,
            "-c:v", "libvpx-vp9", "-crf", "16", "-b:v", "0", "-g", "60", "-deadline", "good", "-cpu-used", "5", "-row-mt", "1", "-tile-columns", "2", "-threads", "12", *tags, out / "person.webm")
    if not (out / "page.svg").exists():
        (out / "page.svg").write_text(page_svg())


# ---- Tomada -----------------------------------------------------------------

def tomada(scene, engine, project, media, change=None):
    """Builds the scene, or with `change` edits its one word. Media is imported once."""
    if change:
        layer, text = {"words": ("w7", change), "layers": ("l151", change), "masked": ("t0", change)}[scene]
        head = engine.call("project_status", project=project)["revision"]
        return engine.call("edit_apply", project=project, expected_revision=head, ops=[{"op": "update_text", "id": layer, "text": text}])
    engine.call("project_create", project=project, width=W, height=H, frame_rate=FPS)
    video = lambda name: engine.call("media_import", project=project, path=f"{media}/{name}.mp4")["hash"]
    asset = lambda path, kind: engine.call("asset_import", project=project, path=path, kind=kind)["hash"]
    clip = lambda id, hash, start, duration, source_in=0, track=0: {"op": "add_clip", "id": id, "media": hash, "stream": "video", "track": track, "start": start, "duration": duration, "source_in": source_in}
    keys = lambda layer, prop, *at: {"op": "set_keyframes", "layer": layer, "property": prop, "keys": [{"at": t, "value": v, "ease": e} for t, v, e in at]}
    tenths = lambda t: f"{round(t * 10)}/10"
    ops = []
    if scene == "cut":
        a, b = video("a"), video("b")
        ops = [clip("one", a, 0, 4), clip("two", b, 4, 3), clip("three", a, 7, 3, 6), {"op": "add_transition", "transition": "dissolve", "from": "two", "to": "three", "before": "1/2", "after": "1/2"}]
    if scene in ("words", "masked"):
        font = asset(f"{media}/font.otf", "font")
    if scene == "words":
        ops = [clip("under", video("a"), 0, 10)]
        for i, w in enumerate(words()):
            ops += [{"op": "add_text", "id": f"w{i}", "text": w["text"], "font": font, "size_px": w["size"], "x": w["x"], "y": w["y"], "align": "center", "start": tenths(w["start"]), "duration": tenths(10 - w["start"])},
                    keys(f"w{i}", "position", (0, {"x": w["x"], "y": w["y"] + 80}, "linear"), ("2/5", {"x": w["x"], "y": w["y"]}, "linear")),
                    keys(f"w{i}", "scale", (0, 0.8, "linear"), ("2/5", 1, "linear")), keys(f"w{i}", "opacity", (0, 0, "linear"), ("2/5", 1, "linear"))]
    if scene == "layers":
        font = asset(f"{media}/font.otf", "font")
        cards = [asset(f"{media}/card{i}.svg", "svg") for i in range(6)]
        for i, l in enumerate(layers()):
            x, y = l["x"], l["y"]
            if l["text"]:
                y += 11
                ops.append({"op": "add_text", "id": f"l{i}", "text": l["text"], "font": font, "size_px": 30, "color": l["color"], "x": x, "y": y, "align": "center", "start": 0, "duration": 10})
            else:
                x, y = x - 36, y - 24
                ops.append({"op": "add_vector", "id": f"l{i}", "svg": cards[i // 2 % 6], "x": x, "y": y, "start": 0, "duration": 10})
            ops += [keys(f"l{i}", "position", (0, {"x": x, "y": y}, "linear"), (10, {"x": x + l["dx"], "y": y + l["dy"]}, "linear")), keys(f"l{i}", "rotation", (0, 0, "linear"), (10, l["turn"], "linear"))]
    if scene == "masked":
        a = video("a")
        ops = [clip("soft", a, 0, 10), {"op": "add_effect", "clip": "soft", "effect": "blur", "radius": BLUR}, clip("sharp", a, 0, 10, track=1), {"op": "set_mask", "clip": "sharp", "mask": {"matte": video("matte")}}]
        for i, w in enumerate(behind()):
            ops += [{"op": "add_text", "id": f"t{i}", "text": w["text"], "font": font, "size_px": w["size"], "x": w["x1"], "y": w["y"], "align": "center", "start": 0, "duration": 10, "below_track": 1},
                    keys(f"t{i}", "position", (0, {"x": w["x0"], "y": w["y"]}, "linear"), (10, {"x": w["x1"], "y": w["y"]}, "linear"))]
    if scene == "glow":
        engine.call("effect_create", project=project, source=GLOW_WGSL)
        ops = [clip("shot", video("a"), 0, 10), {"op": "add_effect", "clip": "shot", "effect": "halo", "params": {"amount": GLOW}}]
    if scene == "page":
        ops = [{"op": "add_vector", "id": "page", "svg": asset(f"{media}/page.svg", "svg"), "x": 0, "y": 0, "start": 0, "duration": 10},
               {"op": "set_layer", "layer": "page", "anchor": {"x": AIM[0] / W, "y": AIM[1] / H}}, keys("page", "scale", (0, 1, "linear"), (10, ZOOM, "linear"))]
    engine.call("edit_apply", project=project, expected_revision=0, ops=ops)


# ---- The two that draw in a browser -----------------------------------------

def text_style(size):
    """A line of no height at (left, top) whose middle is the middle of the font's line box, which is what Tomada turns and scales about."""
    return f"position:absolute;white-space:pre;line-height:0;height:0;font:700 {size}px/0 Race;color:#fff"


def middle(y, size):
    up, down, _ = metrics()
    return y - (up - down) / 2 * size


HEAD = "*{margin:0;padding:0}@font-face{font-family:Race;src:url(media/font.otf);font-weight:700}video,.full{position:absolute;left:0;top:0;width:1920px;height:1080px}"
GLOW_SVG = f'<svg width="0" height="0" style="position:absolute"><filter id="halo" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="8" edgeMode="duplicate" result="s"/><feComponentTransfer in="s" result="d"><feFuncR type="linear" slope="{GLOW}"/><feFuncG type="linear" slope="{GLOW}"/><feFuncB type="linear" slope="{GLOW}"/></feComponentTransfer><feBlend in="d" in2="SourceGraphic" mode="screen"/></filter></svg>'


def hyperframes(scene, out, media, change=None):
    video = lambda id, src, start, length, media_start=0, track=0, style="": f'<video id="{id}" class="clip" src="media/{src}" muted playsinline data-start="{start}" data-duration="{length}" data-media-start="{media_start}" data-track-index="{track}" style="{style}"></video>'
    body, moves = "", []
    tween = lambda id, a, b, length, at: moves.append(f"tl.fromTo('#{id}',{json.dumps(a)},{json.dumps({**b, 'duration': length, 'ease': 'none'})},{at:g});")
    if scene == "cut":
        body = video("one", "a.mp4", 0, 4) + video("two", "b.mp4", 4, 3.5, track=1) + '<div id="fade" class="full" style="opacity:0">' + video("three", "a.mp4", 6.5, 3.5, 5.5, 2) + "</div>"
        tween("fade", {"opacity": 0}, {"opacity": 1}, 1, 6.5)
    if scene == "words":
        body = video("under", "a.mp4", 0, 10)
        for i, w in enumerate(words(change)):
            body += f'<div id="w{i}" style="{text_style(w["size"])};left:{w["x"]}px;top:{middle(w["y"], w["size"]):.3f}px;opacity:0">{w["text"]}</div>'
            tween(f"w{i}", {"xPercent": -50, "y": 80, "scale": .8, "opacity": 0}, {"y": 0, "scale": 1, "opacity": 1}, .4, w["start"])
    if scene == "layers":
        for i, l in enumerate(layers(change)):
            if l["text"]:
                body += f'<div id="l{i}" style="{text_style(30)};color:{l["color"]};left:{l["x"]}px;top:{middle(l["y"] + 11, 30):.3f}px">{l["text"]}</div>'
            else:
                body += f'<svg id="l{i}" style="position:absolute;left:{l["x"] - 36}px;top:{l["y"] - 24}px" width="72" height="48" viewBox="0 0 72 48"><path d="{CARD}" fill="{l["color"]}"/></svg>'
            tween(f"l{i}", {"xPercent": -50 if l["text"] else 0, "x": 0, "y": 0, "rotation": 0}, {"x": l["dx"], "y": l["dy"], "rotation": l["turn"]}, 10, 0)
    if scene == "masked":
        body = f'<div class="full" style="filter:blur({BLUR / 3:.3f}px)">' + video("soft", "a.mp4", 0, 10) + "</div>"
        for i, w in enumerate(behind(change)):
            body += f'<div id="t{i}" style="{text_style(w["size"])};left:0;top:{middle(w["y"], w["size"]):.3f}px">{w["text"]}</div>'
            tween(f"t{i}", {"xPercent": -50, "x": w["x0"]}, {"x": w["x1"]}, 10, 0)
        body += video("person", "person.webm", 0, 10, track=1)
    if scene == "glow":
        body = GLOW_SVG + '<div class="full" style="filter:url(#halo)">' + video("shot", "a.mp4", 0, 10) + "</div>"
    if scene == "page":
        body = f'<div id="page" class="full" style="transform-origin:{AIM[0]}px {AIM[1]}px">{(media / "page.svg").read_text()}</div>'
        tween("page", {"scale": 1}, {"scale": ZOOM}, 10, 0)
    out.mkdir(parents=True, exist_ok=True)
    (out / "index.html").write_text(f"""<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{scene}</title><script src="gsap.min.js"></script><style>{HEAD}
#root{{position:relative;width:{W}px;height:{H}px;overflow:hidden;background:#000}}</style></head><body>
<div id="root" data-composition-id="root" data-start="0" data-width="{W}" data-height="{H}" data-duration="{SECONDS}" data-fps="{FPS}">{body}</div>
<script>window.__timelines=window.__timelines||{{}};const tl=gsap.timeline({{paused:true}});{"".join(moves)}tl.set({{}},{{}},{SECONDS});window.__timelines["root"]=tl;</script></body></html>""")


def remotion(out):
    """One project with every scene as a composition. The changed word is an input prop, so nothing is bundled again for it."""
    (out / "src").mkdir(parents=True, exist_ok=True)
    data = {"words": words(), "layers": layers(), "behind": behind(), "card": CARD, "aim": AIM, "zoom": ZOOM, "blur": BLUR / 3}
    up, down, _ = metrics()
    (out / "src" / "index.jsx").write_text("""import React from 'react';
import {AbsoluteFill, Composition, Sequence, continueRender, delayRender, interpolate, registerRoot, staticFile, useCurrentFrame} from 'remotion';
import {Video} from '@remotion/media';
const D = %s;
const MID = %f;
const wait = delayRender('font');
new FontFace('Race', `url(${staticFile('font.otf')})`, {weight: '700'}).load().then((f) => { document.fonts.add(f); continueRender(wait); });
const clamp = {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'};
const V = ({src, from = 0, length = 300, trim = 0, style}) => <Sequence from={from} durationInFrames={length} layout="none"><Video src={staticFile(src)} trimBefore={trim} muted style={{position: 'absolute', left: 0, top: 0, width: 1920, height: 1080, ...style}} /></Sequence>;
const T = ({x, y, size, color = '#fff', transform = '', opacity = 1, children}) => <div style={{position: 'absolute', whiteSpace: 'pre', font: `700 ${size}px/0 Race`, height: 0, color, left: x, top: y - MID * size, opacity, transform: `translateX(-50%%) ${transform}`}}>{children}</div>;
const Black = ({children}) => <AbsoluteFill style={{background: '#000'}}>{children}</AbsoluteFill>;
const cut = () => { const f = useCurrentFrame(); return <Black><V src="a.mp4" length={120} /><V src="b.mp4" from={120} length={105} /><V src="a.mp4" from={195} length={105} trim={165} style={{opacity: interpolate(f, [195, 225], [0, 1], clamp)}} /></Black>; };
const words = ({word}) => { const f = useCurrentFrame(); return <Black><V src="a.mp4" />{D.words.map((w, i) => { const p = interpolate(f / 30 - w.start, [0, 0.4], [0, 1], clamp); return p > 0 && <T key={i} x={w.x} y={w.y} size={w.size} opacity={p} transform={`translateY(${80 * (1 - p)}px) scale(${0.8 + 0.2 * p})`}>{i === 7 && word ? word : w.text}</T>; })}</Black>; };
const layers = ({word}) => { const p = useCurrentFrame() / 300; return <Black>{D.layers.map((l, i) => l.text
  ? <T key={i} x={l.x} y={l.y + 11} size={30} color={l.color} transform={`translate(${l.dx * p}px,${l.dy * p}px) rotate(${l.turn * p}deg)`}>{i === 151 && word ? word : l.text}</T>
  : <svg key={i} width="72" height="48" viewBox="0 0 72 48" style={{position: 'absolute', left: l.x - 36, top: l.y - 24, transform: `translate(${l.dx * p}px,${l.dy * p}px) rotate(${l.turn * p}deg)`}}><path d={D.card} fill={l.color} /></svg>)}</Black>; };
const masked = ({word}) => { const p = useCurrentFrame() / 300; return <Black><V src="a.mp4" style={{filter: `blur(${D.blur}px)`}} />{D.behind.map((w, i) => <T key={i} x={w.x0 + (w.x1 - w.x0) * p} y={w.y} size={w.size}>{i === 0 && word ? word : w.text}</T>)}<V src="person.webm" /></Black>; };
const glow = () => <Black><div dangerouslySetInnerHTML={{__html: %s}} /><V src="a.mp4" style={{filter: 'url(#halo)'}} /></Black>;
const page = () => { const p = useCurrentFrame() / 300; const [svg, set] = React.useState(null); const [h] = React.useState(() => delayRender('page')); React.useEffect(() => { fetch(staticFile('page.svg')).then((r) => r.text()).then((t) => { set(t); continueRender(h); }); }, []);
  return <Black><div style={{position: 'absolute', width: 1920, height: 1080, transformOrigin: `${D.aim[0]}px ${D.aim[1]}px`, transform: `scale(${1 + (D.zoom - 1) * p})`}} dangerouslySetInnerHTML={{__html: svg || ''}} /></Black>; };
registerRoot(() => <>{Object.entries({cut, words, layers, masked, glow, page}).map(([id, c]) => <Composition key={id} id={id} component={c} durationInFrames={300} fps={30} width={1920} height={1080} defaultProps={{word: ''}} />)}</>);
""" % (json.dumps(data), (up - down) / 2, json.dumps(GLOW_SVG)))


# ---- FFmpeg -----------------------------------------------------------------

def ass(events, size=100):
    return f"""[Script Info]
ScriptType: v4.00+
PlayResX: {W}
PlayResY: {H}
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: D,Inter,{size},&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
""" + "\n".join(events) + "\n"


def ffmpeg(scene, out, change=None):
    """(inputs, filter graph ending in [v]). Runs with `out` as its directory, beside a `media` folder."""
    out.mkdir(parents=True, exist_ok=True)
    clock = lambda t: f"0:00:{t:05.2f}"
    em = metrics()[2]
    bgr = lambda c: f"&H{c[5:7]}{c[3:5]}{c[1:3]}&"
    lines, tail = [], ""
    if scene == "words":
        for w in words(change):
            x, y, ms = w["x"], middle(w["y"], w["size"]), 400
            lines.append(f"Dialogue: 0,{clock(w['start'])},0:00:10.00,D,,0,0,0,,{{\\fs{w['size'] * em:.2f}\\move({x},{y + 80:.2f},{x},{y:.2f},0,{ms})\\fad({ms},0)\\fscx80\\fscy80\\t(0,{ms},\\fscx100\\fscy100)}}{w['text']}")
    if scene == "layers":
        for l in layers(change):
            x, y = l["x"], middle(l["y"] + 11, 30) if l["text"] else l["y"]
            move = f"\\move({x},{y:.2f},{x + l['dx']},{y + l['dy']:.2f},0,10000)\\t(0,10000,\\frz{-l['turn']})\\c{bgr(l['color'])}"
            shape = f"{{\\fs{30 * em:.2f}{move}}}{l['text']}" if l["text"] else f"{{\\an5{move}\\p1}}m 10 0 l 62 0 b 67.5 0 72 4.5 72 10 l 72 38 b 72 43.5 67.5 48 62 48 l 10 48 b 4.5 48 0 43.5 0 38 l 0 10 b 0 4.5 4.5 0 10 0{{\\p0}}"
            lines.append(f"Dialogue: 0,0:00:00.00,0:00:10.00,D,,0,0,0,,{shape}")
    if scene == "masked":
        for w in behind(change):
            y = middle(w["y"], w["size"])
            lines.append(f"Dialogue: 0,0:00:00.00,0:00:10.00,D,,0,0,0,,{{\\fs{w['size'] * em:.2f}\\move({w['x0']},{y:.2f},{w['x1']},{y:.2f},0,10000)}}{w['text']}")
    if lines:
        (out / f"{scene}.ass").write_text(ass(lines))
        tail = f"ass={scene}.ass:fontsdir=media"
    a, b, matte = (["-i", f"media/{n}.mp4"] for n in ("a", "b", "matte"))
    rgb = "scale=in_color_matrix=bt709:in_range=tv,format=gbrp"
    return {
        "cut": ([*a, *b, "-ss", "5.5", *a], "[0]trim=duration=4,setpts=PTS-STARTPTS[x];[1]trim=duration=3.5,setpts=PTS-STARTPTS[y];[x][y]concat=n=2,settb=1/30,fps=30[z];[2]trim=duration=3.5,setpts=PTS-STARTPTS,settb=1/30,fps=30[w];[z][w]xfade=transition=fade:duration=1:offset=6.5[v]"),
        "words": (a, f"[0]{tail}[v]"),
        "layers": (["-f", "lavfi", "-i", f"color=black:s={W}x{H}:r={FPS}"], f"[0]{tail}[v]"),
        "masked": ([*a, *matte], f"[0]split[p][q];[p]gblur=sigma={BLUR / 3:.3f},{tail}[under];[1]format=gray,scale=in_range=tv:out_range=pc[m];[q][m]alphamerge[person];[under][person]overlay=format=yuv420[v]"),
        "glow": (a, f"[0]{rgb},split[p][q];[q]gblur=sigma=8,lutrgb=r=val*{GLOW}:g=val*{GLOW}:b=val*{GLOW}[s];[p][s]blend=all_mode=screen[v]"),
        "page": (["-i", "media/page.png"], f"[0]zoompan=z='1+{ZOOM - 1:g}*on/300':x='{AIM[0] / W:.6f}*iw*(1-1/zoom)':y='{AIM[1] / H:.6f}*ih*(1-1/zoom)':d=300:s={W}x{H}:fps={FPS}[v]"),
    }[scene]
