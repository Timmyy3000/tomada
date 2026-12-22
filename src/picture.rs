//! The picture a reply carries for its reader to look at: smaller than what
//! is written to a file, since every pixel of it costs an agent more than it
//! costs the engine.

use crate::contract::{Code, Error, Picture, PixelRect, Result};
use crate::image;

/// What is not asked for in full is halved until its longer side is at most this.
const LONGEST: u32 = 1000;
/// The longest side of any picture in a reply, and its most bytes as a PNG.
/// What a caller asks for beyond them is made smaller, and the reply says so.
const MOST_SIDE: u32 = 2000;
const MOST_BYTES: usize = 3 << 20;

/// How much of a picture to look at, and how large.
#[derive(Clone, Debug, Default)]
pub struct Look {
    /// The part of the canvas, in its pixels. None: all of it.
    pub region: Option<PixelRect>,
    /// 1 is a pixel for a pixel. None: 1 for a region, and for the whole
    /// halved until its longer side is at most 1000 pixels.
    pub scale: Option<f64>,
}

impl Look {
    fn scale_of(&self, longer: u32) -> f64 {
        self.scale.unwrap_or_else(|| {
            let mut scale = 1.0;
            while self.region.is_none() && longer as f64 * scale > LONGEST as f64 {
                scale /= 2.0;
            }
            scale
        })
    }

    /// The part of a canvas to look at, or why there is none.
    pub fn part(&self, width: u32, height: u32) -> Result<PixelRect> {
        if self.scale.is_some_and(|s| !(0.01..=1.0).contains(&s)) {
            return Err(Error::new(Code::InvalidRequest, "scale is 0.01 to 1, where 1 is every pixel"));
        }
        let Some(r) = &self.region else { return Ok(PixelRect { x0: 0, y0: 0, x1: width, y1: height }) };
        let r = PixelRect { x0: r.x0, y0: r.y0, x1: r.x1.min(width), y1: r.y1.min(height) };
        if r.x0 >= r.x1 || r.y0 >= r.y1 {
            return Err(Error::new(Code::InvalidRequest, format!("region holds no pixel of the canvas, which is {width} by {height}: give x0 < x1 and y0 < y1 in its pixels")));
        }
        Ok(r)
    }
}

/// The part of `pixels` that `look` asks for, as a PNG in base64. `pixels` has
/// 3 bytes a pixel, or 4 with straight alpha.
pub fn of(width: u32, height: u32, pixels: &[u8], look: &Look) -> Result<Picture> {
    let part = look.part(width, height)?;
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    let longer = w.max(h);
    let asked = look.scale_of(longer);
    let mut scale = asked.min(MOST_SIDE as f64 / longer as f64);
    let channels = pixels.len() / (width as usize * height as usize);
    loop {
        let (sw, sh, small) = reduced(width, pixels, channels, part, scale);
        let png = if channels == 4 { image::encode_rgba_png(sw, sh, &small)? } else { image::encode_png(sw, sh, &small, true)? };
        if png.len() <= MOST_BYTES {
            let region = look.region.as_ref().map(|_| part);
            return Ok(Picture { width: sw, height: sh, scale, region, limited: scale < asked, data: crate::audio::base64(&png) });
        }
        scale *= (MOST_BYTES as f64 / png.len() as f64).sqrt() * 0.95;
    }
}

/// `part` of a picture at `scale`, each pixel the mean of those it stands for.
fn reduced(width: u32, pixels: &[u8], channels: usize, part: PixelRect, scale: f64) -> (u32, u32, Vec<u8>) {
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    let small = |side: u32| ((side as f64 * scale).round() as u32).clamp(1, side);
    let size = (small(w), small(h));
    (size.0, size.1, sized(width, pixels, channels, part, size))
}

/// `part` of a picture made `size`, which is no larger than it.
pub fn sized(width: u32, pixels: &[u8], channels: usize, part: PixelRect, (sw, sh): (u32, u32)) -> Vec<u8> {
    let (w, h) = (part.x1 - part.x0, part.y1 - part.y0);
    let row = |y: u32| &pixels[(y as usize * width as usize + part.x0 as usize) * channels..][..w as usize * channels];
    let mut out = Vec::with_capacity(sw as usize * sh as usize * channels);
    if (sw, sh) == (w, h) {
        (part.y0..part.y1).for_each(|y| out.extend_from_slice(row(y)));
        return out;
    }
    let span = |i: u32, small: u32, large: u32| {
        let at = |i: u32| (i as u64 * large as u64 / small as u64) as u32;
        at(i)..at(i + 1)
    };
    let columns: Vec<_> = (0..sw).map(|x| span(x, sw, w)).collect();
    for y in 0..sh {
        let rows: Vec<&[u8]> = span(y, sh, h).map(|y| row(part.y0 + y)).collect();
        for xs in &columns {
            let (mut sum, mut alpha, mut n) = ([0u64; 3], 0u64, 0u64);
            for row in &rows {
                for px in row[xs.start as usize * channels..xs.end as usize * channels].chunks_exact(channels) {
                    let a = px.get(3).map_or(1, |a| *a as u64);
                    (0..3).for_each(|i| sum[i] += px[i] as u64 * a);
                    (alpha, n) = (alpha + a, n + 1);
                }
            }
            out.extend(sum.map(|s| ((s + alpha / 2) / alpha.max(1)) as u8));
            if channels == 4 {
                out.push(((alpha + n / 2) / n) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> Option<PixelRect> {
        Some(PixelRect { x0, y0, x1, y1 })
    }

    #[test]
    fn the_whole_is_halved_and_a_part_is_not() {
        for ((w, h), size, scale) in [((1920, 1080), (960, 540), 0.5), ((640, 360), (640, 360), 1.0), ((1080, 1920), (540, 960), 0.5), ((3840, 2160), (960, 540), 0.25)] {
            let got = of(w, h, &vec![7; (w * h * 3) as usize], &Look::default()).unwrap();
            assert_eq!(((got.width, got.height), got.scale, got.limited, got.region), (size, scale, false, None));
        }
        let px = vec![7; 1920 * 1080 * 3];
        let part = of(1920, 1080, &px, &Look { region: rect(1800, 0, 5000, 200), scale: None }).unwrap();
        assert_eq!(((part.width, part.height), part.scale, part.region), ((120, 200), 1.0, rect(1800, 0, 1920, 200)));
        let half = of(1920, 1080, &px, &Look { region: rect(0, 0, 100, 50), scale: Some(0.5) }).unwrap();
        assert_eq!((half.width, half.height), (50, 25));
        for bad in [Look { region: rect(5, 0, 5, 9), scale: None }, Look { region: rect(1920, 0, 1930, 9), scale: None }, Look { region: None, scale: Some(0.0) }, Look { region: None, scale: Some(1.5) }] {
            assert_eq!(of(1920, 1080, &px, &bad).unwrap_err().code, Code::InvalidRequest);
        }
    }

    #[test]
    fn a_picture_is_never_too_large_for_a_reply() {
        // Noise, which no PNG makes small.
        let mut seed = 1u32;
        let noise: Vec<u8> = (0..2400 * 1400 * 3)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let got = of(2400, 1400, &noise, &Look { region: None, scale: Some(1.0) }).unwrap();
        assert!(got.limited && got.scale < 1.0 && got.data.len() <= MOST_BYTES * 4 / 3 + 4, "{} at {}", got.data.len(), got.scale);
        assert_eq!(got.width, (2400.0 * got.scale).round() as u32);
    }

    #[test]
    fn a_smaller_pixel_is_the_mean_and_what_is_clear_adds_no_colour() {
        let grey = [0, 10, 20, 100, 110, 120, 0, 10, 20, 100, 110, 120];
        assert_eq!(reduced(2, &grey, 3, rect(0, 0, 2, 2).unwrap(), 0.5), (1, 1, vec![50, 60, 70]));
        let clear = [200, 100, 50, 255, 0, 0, 0, 0];
        assert_eq!(reduced(2, &clear, 4, rect(0, 0, 2, 1).unwrap(), 0.5), (1, 1, vec![200, 100, 50, 128]));
    }
}
