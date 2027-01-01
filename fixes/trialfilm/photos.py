"""photos.py OUT : four made landscapes of 6000 x 4000, each in a .glb as a print on a board. Nothing in them is from anybody else."""
import sys, io, json, pathlib, numpy as np
from PIL import Image, ImageFilter
out = pathlib.Path(sys.argv[1]); W, H, FULL = 3000, 2000, (6000, 4000)
def noise(rng, w, h, cells, octaves=5):      # soft noise from 0 to 1
    a = np.zeros((h, w), np.float32); amp = 1.; total = 0.
    for o in range(octaves):
        n = cells * 2 ** o; g = rng.random((max(2, n * h // w + 2), n + 2), dtype=np.float32)
        a += amp * np.asarray(Image.fromarray(g).resize((w, h), Image.BICUBIC)); total += amp; amp *= .5
    return a / total
def ridge(rng, base, rough, cells):
    x = np.zeros(W); amp = 1.
    for o in range(9):
        n = cells * 2 ** o; x += amp * np.interp(np.linspace(0, n, W), np.arange(n + 1), rng.random(n + 1) - .5); amp *= .52
    return (base + rough * x) * H
LOOKS = [("dusk", "#1b2a52", "#f2a65a", "#2a2140"), ("noon", "#2f7fd0", "#d8ecf7", "#20402c"), ("mist", "#8aa0a8", "#f0eee6", "#24343a"), ("dawn", "#3a3f8f", "#f5c2c7", "#40202c")]
rgb = lambda s: np.array([int(s[i:i + 2], 16) for i in (1, 3, 5)], np.float32) / 255
def photo(k):
    _, top, low, near = LOOKS[k]; rng = np.random.default_rng(40 + k); y = np.linspace(0, 1, H, dtype=np.float32)[:, None, None]
    t = np.clip(y / .62, 0, 1) ** 1.3; im = rgb(top) * (1 - t) + rgb(low) * t; im = np.broadcast_to(im, (H, W, 3)).copy()
    c = np.clip((noise(rng, W, H, 5, 6) - .52) * 5, 0, 1)[..., None] * np.clip(1 - y / .6, 0, 1); im = im * (1 - .7 * c) + .7 * c * np.clip(rgb(low) + .15, 0, 1)
    rows = np.arange(H)[:, None]; grain = noise(rng, W, H, 180, 4)[..., None]
    for i in range(5):
        far = 1 - i / 4; line = ridge(rng, .46 + .1 * i, .24 - .02 * i, 4 + 2 * i); m = np.clip(rows - line, 0, 1)[..., None].astype(np.float32)
        col = (rgb(low) * .75 * far + rgb(near) * (1 - far) + .12 * far) * (.55 + .9 * grain); im = im * (1 - m) + m * col
    big = np.asarray(Image.fromarray((np.clip(im, 0, 1) * 255 + .5).astype(np.uint8)).resize(FULL, Image.LANCZOS)).copy(); del im
    for y0 in range(0, FULL[1], 250):           # the grain of a camera, in strips
        s = big[y0:y0 + 250]; s[:] = np.clip(s + rng.standard_normal(s.shape, np.float32) * 6, 0, 255)
    b = io.BytesIO(); Image.fromarray(big).save(b, "JPEG", quality=90); return b.getvalue()
def glb(jpg):       # a print 1.5 wide and 1 high, upright, its lower side at 0
    bin_, views = b"", []
    def add(b):
        nonlocal bin_; bin_ += b"\0" * (-len(bin_) % 4); views.append({"buffer": 0, "byteOffset": len(bin_), "byteLength": len(b)}); bin_ += b
    add(np.array([-.75, 0, 0, .75, 0, 0, .75, 1, 0, -.75, 1, 0], "<f4").tobytes()); add(np.array([0, 1, 1, 1, 1, 0, 0, 0], "<f4").tobytes()); add(np.array([0, 1, 2, 0, 2, 3], "<u2").tobytes()); add(jpg); bin_ += b"\0" * (-len(bin_) % 4)
    js = json.dumps({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}], "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0}]}],
        "materials": [{"name": "print", "doubleSided": True, "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0, "roughnessFactor": .6}}], "textures": [{"source": 0}], "images": [{"bufferView": 3, "mimeType": "image/jpeg"}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-.75, 0, 0], "max": [.75, 1, 0]}, {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"}, {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"}], "bufferViews": views, "buffers": [{"byteLength": len(bin_)}]}).encode()
    js += b" " * (-len(js) % 4); u = lambda n: int(n).to_bytes(4, "little")
    return b"glTF" + u(2) + u(28 + len(js) + len(bin_)) + u(len(js)) + b"JSON" + js + u(len(bin_)) + b"BIN\0" + bin_
for k in map(int, sys.argv[2:] or range(4)):
    j = photo(k); (out / f"print-{LOOKS[k][0]}.glb").write_bytes(glb(j)); Image.open(io.BytesIO(j)).resize((900, 600), Image.LANCZOS).save(out / f"small-{k}.png"); print(LOOKS[k][0], round(len(j) / 1e6, 1), "MB", flush=True)
