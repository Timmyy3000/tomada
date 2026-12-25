//! A trial of ways to pack a frame for the cache. Not for merging.
//!
//! `bits`: what each value differs from the one above it (and beside it), the colours taken apart,
//! in groups of 32 with as many bits as the largest of a group needs.

use sha2::{Digest, Sha256};

pub const WAYS: &[&str] = &["png", "png+body", "png+body-", "png-paeth", "png-avg", "lz4", "bits-up", "bits-plane", "qoi"];

const GROUP: usize = 32;

fn zig(v: u8) -> u8 {
    (v << 1) ^ (((v as i8) >> 7) as u8)
}

fn zag(v: u8) -> u8 {
    (v >> 1) ^ (v & 1).wrapping_neg()
}

/// Rows of R, G, B apart, red and blue as what they differ from green.
fn apart(row: &[u8], out: &mut [u8]) {
    let w = row.len() / 3;
    let (r, rest) = out.split_at_mut(w);
    let (g, b) = rest.split_at_mut(w);
    for (((p, r), g), b) in row.chunks_exact(3).zip(r).zip(g).zip(b) {
        (*r, *g, *b) = (p[0].wrapping_sub(p[1]), p[1], p[2].wrapping_sub(p[1]));
    }
}

fn together(planes: &[u8], row: &mut [u8]) {
    let w = row.len() / 3;
    let (r, rest) = planes.split_at(w);
    let (g, b) = rest.split_at(w);
    for (((p, r), g), b) in row.chunks_exact_mut(3).zip(r).zip(g).zip(b) {
        (p[0], p[1], p[2]) = (r.wrapping_add(*g), *g, b.wrapping_add(*g));
    }
}

/// Eight bytes of which only the low `bits` count, as `bits` bytes: pairs, then fours, then all.
#[inline(always)]
fn squeeze(x: u64, bits: u32) -> u64 {
    let gap = 8 - bits;
    let x = (x & 0x00ff_00ff_00ff_00ff) | (x & 0xff00_ff00_ff00_ff00) >> gap;
    let x = (x & 0x0000_ffff_0000_ffff) | (x & 0xffff_0000_ffff_0000) >> (2 * gap);
    (x & 0xffff_ffff) | (x & 0xffff_ffff_0000_0000) >> (4 * gap)
}

#[inline(always)]
fn spread(x: u64, bits: u32) -> u64 {
    let gap = 8 - bits;
    let low = |n: u32| (1u64 << (n * bits)) - 1;
    let x = (x & low(4)) | (x & !low(4)) << (4 * gap);
    let two = low(2) | low(2) << 32;
    let x = (x & two) | (x & two << (2 * bits)) << (2 * gap);
    let one = low(1) * 0x0001_0001_0001_0001;
    (x & one) | (x & one << bits) << gap
}

/// The groups: a byte for each, its bits, or 0x80 and more for so many groups of nothing; then their values.
fn put(values: &[u8], heads: &mut Vec<u8>, body: &mut Vec<u8>) {
    for g in values.chunks(GROUP) {
        let all = g.iter().fold(0u8, |a, v| a | v);
        let bits = 8 - all.leading_zeros() as usize;
        if bits == 0 {
            match heads.last_mut().filter(|h| (0x80..0xff).contains(*h)) {
                Some(h) => *h += 1,
                None => heads.push(0x80),
            }
            continue;
        }
        heads.push(bits as u8);
        if g.len() < GROUP || bits == 8 {
            body.extend_from_slice(g);
            if g.len() < GROUP { *heads.last_mut().unwrap() = 8; }
            continue;
        }
        // Eight values of `bits` bits are `bits` bytes.
        let at = body.len();
        body.resize(at + bits * 4, 0);
        for (eight, out) in g.chunks_exact(8).zip(body[at..].chunks_exact_mut(bits)) {
            let word = squeeze(u64::from_le_bytes(eight.try_into().unwrap()), bits as u32);
            out.copy_from_slice(&word.to_le_bytes()[..bits]);
        }
    }
}

struct Taker<'a> {
    heads: &'a [u8],
    body: &'a [u8],
    nothing: usize,
}

impl Taker<'_> {
    fn take(&mut self, values: &mut [u8]) -> Option<()> {
        for g in values.chunks_mut(GROUP) {
            if self.nothing == 0 {
                let (h, rest) = self.heads.split_first()?;
                self.heads = rest;
                if *h & 0x80 != 0 {
                    self.nothing = (*h & 0x7f) as usize + 1;
                } else {
                    let bits = *h as usize;
                    if bits == 8 {
                        g.copy_from_slice(self.body.get(..g.len())?);
                        self.body = &self.body[g.len()..];
                    } else {
                        if bits == 0 || bits > 8 || g.len() < GROUP { return None; }
                        let packed = self.body.get(..bits * 4)?;
                        for (eight, from) in g.chunks_exact_mut(8).zip(packed.chunks_exact(bits)) {
                            let mut word = [0u8; 8];
                            word[..bits].copy_from_slice(from);
                            eight.copy_from_slice(&spread(u64::from_le_bytes(word), bits as u32).to_le_bytes());
                        }
                        self.body = &self.body[bits * 4..];
                    }
                    continue;
                }
            }
            g.fill(0);
            self.nothing -= 1;
        }
        Some(())
    }
}

fn bits(width: usize, rgb: &[u8], plane: bool) -> Vec<u8> {
    let n = width * 3;
    let (mut above, mut now, mut left) = (vec![0u8; n], vec![0u8; n], vec![0u8; n]);
    let (mut heads, mut body) = (Vec::with_capacity(rgb.len() / GROUP), Vec::with_capacity(rgb.len() / 2));
    for row in rgb.chunks_exact(n) {
        apart(row, &mut now);
        for ((o, v), a) in left.iter_mut().zip(&now).zip(&above) { *o = v.wrapping_sub(*a); }
        if plane {
            // What the difference to the one above differs from that of its neighbour.
            for i in (1..n).rev() { left[i] = left[i].wrapping_sub(left[i - 1]); }
        }
        left.iter_mut().for_each(|v| *v = zig(*v));
        put(&left, &mut heads, &mut body);
        std::mem::swap(&mut above, &mut now);
    }
    let mut out = (heads.len() as u32).to_le_bytes().to_vec();
    out.extend(heads);
    out.extend(body);
    out
}

fn unbits(width: usize, height: usize, packed: &[u8], plane: bool) -> Option<Vec<u8>> {
    let n = width * 3;
    let count = u32::from_le_bytes(packed.get(..4)?.try_into().ok()?) as usize;
    let mut from = Taker { heads: packed.get(4..4 + count)?, body: &packed[4 + count..], nothing: 0 };
    let (mut above, mut now) = (vec![0u8; n], vec![0u8; n]);
    let mut rgb = vec![0u8; n * height];
    for row in rgb.chunks_exact_mut(n) {
        from.take(&mut now)?;
        now.iter_mut().for_each(|v| *v = zag(*v));
        if plane {
            let mut sum = 0u8;
            for v in &mut now { sum = sum.wrapping_add(*v); *v = sum; }
        }
        for (v, a) in now.iter_mut().zip(&above) { *v = v.wrapping_add(*a); }
        together(&now, row);
        std::mem::swap(&mut above, &mut now);
    }
    (from.body.is_empty() && from.heads.is_empty()).then_some(rgb)
}

fn png_of(width: u32, height: u32, rgb: &[u8], filter: png::FilterType) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width, height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.set_filter(filter);
    e.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
    let mut w = e.write_header().unwrap();
    w.write_image_data(rgb).unwrap();
    w.finish().unwrap();
    out
}

fn unpng(width: u32, height: u32, bytes: &[u8], trust: bool) -> Option<Vec<u8>> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    if trust {
        d.ignore_checksums(true);
    }
    let mut r = d.read_info().ok()?;
    let mut rgb = vec![0u8; (width * height * 3) as usize];
    r.next_frame(&mut rgb).ok()?;
    Some(rgb)
}

fn qoi(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 2);
    let (mut seen, mut last, mut run) = ([[0u8; 3]; 64], [0u8; 3], 0u8);
    for p in rgb.chunks_exact(3) {
        let p = [p[0], p[1], p[2]];
        if p == last {
            run += 1;
            if run == 62 { out.push(0xc0 | (run - 1)); run = 0; }
            continue;
        }
        if run > 0 { out.push(0xc0 | (run - 1)); run = 0; }
        let h = (p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7) & 63;
        if seen[h] == p {
            out.push(h as u8);
        } else {
            seen[h] = p;
            let d = |i: usize| p[i].wrapping_sub(last[i]) as i8;
            let (r, g, b) = (d(0), d(1), d(2));
            let (rg, bg) = (r.wrapping_sub(g), b.wrapping_sub(g));
            if (-2..2).contains(&r) && (-2..2).contains(&g) && (-2..2).contains(&b) {
                out.push(0x40 | ((r + 2) as u8) << 4 | ((g + 2) as u8) << 2 | (b + 2) as u8);
            } else if (-32..32).contains(&g) && (-8..8).contains(&rg) && (-8..8).contains(&bg) {
                out.extend([0x80 | (g + 32) as u8, ((rg + 8) as u8) << 4 | (bg + 8) as u8]);
            } else {
                out.extend([0xfe, p[0], p[1], p[2]]);
            }
        }
        last = p;
    }
    if run > 0 { out.push(0xc0 | (run - 1)); }
    out
}

fn unqoi(len: usize, packed: &[u8]) -> Option<Vec<u8>> {
    let mut rgb = Vec::with_capacity(len);
    let (mut seen, mut last) = ([[0u8; 3]; 64], [0u8; 3]);
    let mut at = packed.iter().copied();
    while rgb.len() < len {
        let b = at.next()?;
        match b {
            0xfe => last = [at.next()?, at.next()?, at.next()?],
            _ if b >> 6 == 0 => last = seen[b as usize],
            _ if b >> 6 == 1 => last = [last[0].wrapping_add(b >> 4 & 3).wrapping_sub(2), last[1].wrapping_add(b >> 2 & 3).wrapping_sub(2), last[2].wrapping_add(b & 3).wrapping_sub(2)],
            _ if b >> 6 == 2 => {
                let (c, g) = (at.next()?, (b & 63).wrapping_sub(32));
                last = [last[0].wrapping_add(g).wrapping_add(c >> 4).wrapping_sub(8), last[1].wrapping_add(g), last[2].wrapping_add(g).wrapping_add(c & 15).wrapping_sub(8)];
            }
            _ => {
                for _ in 0..(b & 63) + 1 { rgb.extend(last); }
                continue;
            }
        }
        seen[(last[0] as usize * 3 + last[1] as usize * 5 + last[2] as usize * 7) & 63] = last;
        rgb.extend(last);
    }
    (rgb.len() == len).then_some(rgb)
}

pub fn way() -> &'static str {
    static WAY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    WAY.get_or_init(|| std::env::var("TOMADA_TRIAL_WAY").unwrap_or("png".into()))
}

/// The packed frame and the checksum that is kept with it: of the pixels as today, or for every other way of the packed bytes.
pub fn pack(way: &str, width: u32, height: u32, rgb: &[u8]) -> (Vec<u8>, [u8; 32]) {
    let body = match way {
        "png" | "png+body" | "png+body-" => png_of(width, height, rgb, png::FilterType::Up),
        "png-paeth" => png_of(width, height, rgb, png::FilterType::Paeth),
        "png-avg" => png_of(width, height, rgb, png::FilterType::Avg),
        "lz4" => {
            let n = width as usize * 3;
            let mut up = rgb.to_vec();
            for i in (n..rgb.len()).rev() { up[i] = rgb[i].wrapping_sub(rgb[i - n]); }
            lz4_flex::block::compress(&up)
        }
        "bits-up" => bits(width as usize, rgb, false),
        "bits-plane" => bits(width as usize, rgb, true),
        "qoi" => qoi(rgb),
        _ => panic!("{way}"),
    };
    let sum = if way == "png" { Sha256::digest(rgb) } else { Sha256::digest(&body) };
    (body, sum.into())
}

pub fn unpack(way: &str, width: u32, height: u32, body: &[u8], sum: &[u8]) -> Option<Vec<u8>> {
    let len = (width * height * 3) as usize;
    if way != "png" && Sha256::digest(body)[..] != *sum { return None; }
    let rgb = match way {
        "lz4" => {
            let (mut up, n) = (lz4_flex::block::decompress(body, len).ok()?, width as usize * 3);
            for i in n..len { up[i] = up[i].wrapping_add(up[i - n]); }
            up
        }
        "bits-up" => unbits(width as usize, height as usize, body, false)?,
        "bits-plane" => unbits(width as usize, height as usize, body, true)?,
        "qoi" => unqoi(len, body)?,
        _ => unpng(width, height, body, way == "png+body-")?,
    };
    (way != "png" || Sha256::digest(&rgb)[..] == *sum).then_some(rgb)
}
