// The four scenes of the sample film, drawn as SVG for any moment of them. Made for Tomada; no picture of anyone else's in it.
const W = 1920, H = 1080, S = Math.sin, P = Math.PI;
const mix = (a, b, k) => "#" + [1, 3, 5].map((i) => Math.round(parseInt(a.slice(i, i + 2), 16) * (1 - k) + parseInt(b.slice(i, i + 2), 16) * k).toString(16).padStart(2, "0")).join("");
/** A line of water from edge to edge, down to the bottom. */
const wave = (y, high, long, t, speed, fill, o = 1) => { let d = `M-40 ${H + 40}`; for (let x = -40; x <= W + 40; x += 24) d += ` L${x} ${(y + high * S(x / long + t * speed) + high * 0.45 * S(x / (long * 0.43) - t * speed * 1.3)).toFixed(1)}`; return `<path d="${d} L${W + 40} ${H + 40}Z" fill="${fill}" opacity="${o}"/>`; };
const glints = (y0, y1, t, color, many = 26, x0 = 0, x1 = W) => Array.from({ length: many }, (_, i) => { const y = y0 + ((i * 97) % (y1 - y0)), k = 0.35 + 0.35 * S(t * 1.7 + i * 2.1), w = 26 + ((i * 53) % 90) * (y / y1), x = x0 + ((i * 419 + t * 14) % (x1 - x0)); return `<rect x="${x.toFixed(1)}" y="${y}" width="${w}" height="5" rx="2.5" fill="${color}" opacity="${Math.max(0, k * 0.5).toFixed(2)}"/>`; }).join("");
const cloud = (x, y, k, fill, o = 1) => `<g transform="translate(${x.toFixed(1)} ${y}) scale(${k})" fill="${fill}" opacity="${o}"><rect x="0" y="40" width="330" height="62" rx="31"/><circle cx="110" cy="46" r="52"/><circle cx="196" cy="30" r="68"/><circle cx="262" cy="56" r="40"/></g>`;
const gull = (x, y, k, t, c) => { const f = 16 * S(t * 7); return `<path d="M${x - 34 * k} ${y - f * k} Q${x - 14 * k} ${y - 20 * k} ${x} ${y} Q${x + 14 * k} ${y - 20 * k} ${x + 34 * k} ${y - f * k}" fill="none" stroke="${c}" stroke-width="${6 * k}" stroke-linecap="round"/>`; };
/** The boat, folded from one sheet: each side of the paper has a light of its own. */
const boat = (x, y, k, tilt, c = {}) => { const a = { light: "#fffdf6", mid: "#e9e3d3", dark: "#cfc7b3", line: "#b9b09a", ...c }; return `<g transform="translate(${x.toFixed(1)} ${y.toFixed(1)}) rotate(${tilt.toFixed(2)}) scale(${k})">
<path d="M0 -236 L-104 -36 L0 -36Z" fill="${a.light}"/><path d="M0 -236 L104 -36 L0 -36Z" fill="${a.mid}"/>
<path d="M-250 -112 L-104 -36 L0 -8 L-150 62Z" fill="${a.mid}"/><path d="M250 -112 L104 -36 L0 -8 L150 62Z" fill="${a.dark}"/>
<path d="M-250 -112 L-150 62 L150 62 L0 -8 L-104 -36Z" fill="${a.light}"/><path d="M250 -112 L150 62 L0 -8 L104 -36Z" fill="${a.mid}"/>
<path d="M-250 -112 L0 -8 L250 -112" fill="none" stroke="${a.line}" stroke-width="3" stroke-linejoin="round"/><path d="M0 -236 L0 -36" stroke="${a.line}" stroke-width="2.5"/><path d="M0 -8 L-150 62 M0 -8 L150 62" stroke="${a.line}" stroke-width="2" opacity=".5"/></g>`; };
const bob = (t, y, high = 14) => [y + high * S(t * 1.5), 3.4 * S(t * 1.5 + 0.9)];
const sky = (id, a, b, c) => `<defs><linearGradient id="${id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${a}"/><stop offset=".62" stop-color="${b}"/><stop offset="1" stop-color="${c}"/></linearGradient></defs><rect width="${W}" height="${H}" fill="url(#${id})"/>`;

const house = (x, y, w, h, wall, roof) => `<rect x="${x}" y="${y - h}" width="${w}" height="${h}" fill="${wall}"/><path d="M${x - 14} ${y - h} L${x + w / 2} ${y - h - w * 0.52} L${x + w + 14} ${y - h}Z" fill="${roof}"/><rect x="${x + w * 0.18}" y="${y - h * 0.72}" width="${w * 0.22}" height="${h * 0.26}" rx="4" fill="#4d6478"/><rect x="${x + w * 0.6}" y="${y - h * 0.72}" width="${w * 0.22}" height="${h * 0.26}" rx="4" fill="#4d6478"/><path d="M${x + w * 0.4} ${y} v-${h * 0.34} a${w * 0.1} ${w * 0.1} 0 0 1 ${w * 0.2} 0 v${h * 0.34}Z" fill="#6b4a3a"/>`;

const SCENES = {
  harbour(t) {
    const [y, r] = bob(t, 800, 9), x = 700 + t * 26;
    return sky("s", "#8ec9e8", "#cfe9ee", "#f6eddc") + cloud(160 + t * 9, 120, 1.05, "#ffffff", 0.9) + cloud(1290 + t * 6, 210, 0.8, "#ffffff", 0.75) +
      `<path d="M0 640 C240 520 420 560 640 600 S1080 500 1320 560 S1720 520 ${W} 580 V760 H0Z" fill="#9fc3a4"/><path d="M0 690 C300 620 620 660 900 650 S1500 610 ${W} 660 V780 H0Z" fill="#7fae8c"/>` +
      house(1130, 712, 128, 118, "#f4e7cf", "#c8553d") + house(1284, 712, 112, 150, "#e9c9a2", "#a8483a") + house(1424, 712, 140, 104, "#f7f0e2", "#d5734f") + house(1592, 712, 108, 138, "#dfe6e2", "#5b7f95") +
      `<rect x="1080" y="708" width="${W - 1080}" height="58" fill="#b69b78"/><g fill="#8f7657">${[1120, 1300, 1480, 1660, 1840].map((p) => `<rect x="${p}" y="742" width="26" height="120"/>`).join("")}</g>` +
      gull(420 + t * 48, 250 - t * 6, 1, t, "#5d7383") + gull(540 + t * 44, 300 - t * 5, 0.7, t + 0.7, "#5d7383") +
      wave(770, 7, 170, t, 0.9, "#4f9db4") + boat(x, y, 0.92, r) + wave(838, 9, 210, t, -1.05, "#3f8ba6", 0.93) + glints(850, 1070, t, "#dff4f6") + wave(960, 12, 260, t, 1.15, "#2f7894", 0.85);
  },
  boat(t) {
    const [y, r] = bob(t, 720, 26), x = 860 + 60 * S(t * 0.4);
    return sky("s", "#5fb4de", "#a9dcec", "#e4f3ec") + `<circle cx="1530" cy="210" r="86" fill="#fff3c9"/><circle cx="1530" cy="210" r="150" fill="#fff3c9" opacity=".25"/>` +
      cloud(260 - t * 20, 170, 1.2, "#ffffff", 0.92) + cloud(1080 - t * 13, 330, 0.72, "#ffffff", 0.7) + gull(1180 - t * 40, 300 + 12 * S(t), 1.15, t, "#4c6b80") +
      wave(640, 18, 240, t, 0.8, "#6cbcd0") + wave(700, 24, 300, t, -0.9, "#4aa3c0") + boat(x, y, 1.7, r * 1.7) + wave(806, 30, 330, t, 1.25, "#2f8aad", 0.95) + glints(830, 1060, t, "#d9f3f7", 30) + wave(940, 34, 400, t, -1.35, "#22708f", 0.93);
  },
  lighthouse(t) {
    const [y, r] = bob(t, 836, 12), beam = 0.5 + 0.5 * S(t * 1.3), x = 420 + t * 30;
    return sky("s", "#6f8fb8", "#e7b9a0", "#f8dcae") + cloud(240 + t * 10, 190, 1, "#fbe9dc", 0.8) + cloud(860 + t * 7, 110, 0.7, "#fbe9dc", 0.7) +
      `<path d="M1430 236 L${-100} ${40 + 120 * beam} L${-100} ${330 + 120 * beam}Z" fill="#fff4c2" opacity="${(0.12 + 0.3 * beam).toFixed(2)}"/>` +
      `<path d="M1090 850 C1160 700 1270 690 1330 660 S1560 640 1640 700 S1800 760 ${W + 20} 740 V900 H1060Z" fill="#6d6a78"/><path d="M1180 850 C1250 740 1330 730 1420 716 S1640 720 1720 780 V900 H1160Z" fill="#59566a"/>` +
      `<path d="M1376 676 L1400 292 H1468 L1492 676Z" fill="#fbf4e6"/><path d="M1383 566 L1390 456 H1478 L1485 566Z" fill="#d2533d"/><path d="M1396 356 L1400 292 H1468 L1472 356Z" fill="#d2533d"/><path d="M1434 292 H1468 L1492 676 H1434Z" fill="#4b3f52" opacity=".12"/><rect x="1384" y="276" width="100" height="18" rx="5" fill="#3e4656"/><rect x="1404" y="206" width="60" height="70" fill="${mix("#ffd97a", "#fffbe0", beam)}"/><path d="M1392 206 L1434 160 L1476 206Z" fill="#3e4656"/><path d="M1422 676 v-40 a12 12 0 0 1 24 0 v40Z" fill="#6b4a3a"/>` +
      gull(700 - t * 30, 330, 0.9, t, "#5a5568") + wave(806, 10, 200, t, 0.9, "#7a9cb0") + boat(x, y, 0.95, r, { mid: "#efdcc6", dark: "#d5bda4" }) + wave(872, 13, 240, t, -1.05, "#5d84a0", 0.95) + glints(886, 1070, t, "#ffe9c4") + wave(972, 16, 300, t, 1.2, "#476d8c", 0.92);
  },
  evening(t) {
    const [y, r] = bob(t, 800, 11), sun = 560 + t * 13, x = 1010 + t * 16, k = Math.min(1, t / 8);
    return sky("s", mix("#4a4b86", "#2b2f63", k), mix("#e8836b", "#b8607a", k), mix("#ffcf8a", "#f0a27c", k)) +
      Array.from({ length: 34 }, (_, i) => `<circle cx="${(i * 577) % W}" cy="${(i * 131) % 360}" r="${1.6 + (i % 3)}" fill="#fff" opacity="${Math.max(0, k * (0.5 + 0.4 * S(t * 2 + i))).toFixed(2)}"/>`).join("") +
      `<circle cx="760" cy="${sun}" r="128" fill="#ffe0a3"/><circle cx="760" cy="${sun}" r="210" fill="#ffd9a0" opacity=".22"/>` + cloud(1180 + t * 6, 260, 0.9, "#f3a98d", 0.55) + cloud(150 + t * 8, 360, 0.7, "#f3a98d", 0.5) +
      `<path d="M0 742 C260 690 420 716 560 742Z" fill="#5a4a75"/><path d="M1500 742 C1640 672 1800 690 ${W} 712 V742Z" fill="#5a4a75"/>` +
      wave(738, 6, 220, t, 0.7, "#6d5c92") + glints(752, 1010, t, "#ffd59a", 34, 560, 960) + boat(x, y, 1, r, { light: "#fff0dc", mid: "#eccdb6", dark: "#c9a59c", line: "#ab8a86" }) + wave(852, 9, 260, t, -0.85, "#584a82", 0.95) + glints(866, 1070, t, "#ffcf9a", 22, 520, 1060) + wave(968, 12, 320, t, 1, "#443b70", 0.93);
  },
};
window.draw = (name, t) => { document.getElementById("s").innerHTML = SCENES[name](t); };
