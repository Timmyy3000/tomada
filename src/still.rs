//! Pictures that hold still: PNG, JPEG and WebP files as media, so that a
//! photo or a logo is a clip on a video track.
//!
//! A picture is read whole once at import, to know that it can be and whether
//! any of it is clear. For drawing it is read at the size it is drawn at: each
//! pixel then stands for the mean of those of the file it covers, so a large
//! photo in a small place neither shimmers nor takes its full size in memory.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::contract::{Code, Error, MediaInfo, Result, Still, Time, VideoInfo};
use crate::image::Rgba;
use crate::media::{self, Index};

/// The names picture files go under.
pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];
/// The most pixels of a file: FFmpeg holds one whole while it is read.
const MOST_PIXELS: u64 = 64_000_000;
/// From here on pictures are read one after the other.
const MANY_PIXELS: u64 = 16_000_000;
/// The longest side of a picture kept for drawing. The canvas is at most this.
pub const LONGEST: u32 = 4096;

fn err(m: impl Into<String>) -> Error {
    Error::new(Code::Media, m)
}

/// What a picture file is, by what it holds: FFmpeg's names for how it is
/// packed. `None`: not one of these.
pub fn demuxer(file: &Path) -> Option<&'static str> {
    let mut head = [0u8; 12];
    std::fs::File::open(file).ok()?.read_exact(&mut head).ok()?;
    match &head {
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => Some("png_pipe"),
        [0xff, 0xd8, 0xff, ..] => Some("jpeg_pipe"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => Some("webp_pipe"),
        _ => None,
    }
}

/// How a picture is to be turned to stand upright: 1 to 8, as EXIF counts.
fn orientation(file: &Path) -> u8 {
    // It comes before the picture; what is further in than this is no camera's.
    let mut bytes = Vec::new();
    let Ok(open) = std::fs::File::open(file) else { return 1 };
    if open.take(64 << 20).read_to_end(&mut bytes).is_err() {
        return 1;
    }
    exif(&bytes).and_then(tag).filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// The EXIF block of a JPEG, PNG or WebP file.
fn exif(b: &[u8]) -> Option<&[u8]> {
    let be = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let le = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    if b.starts_with(&[0xff, 0xd8]) {
        let mut at = 2;
        // Up to the start of the picture itself.
        while *b.get(at)? == 0xff && *b.get(at + 1)? != 0xda {
            let length = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
            let segment = b.get(at + 4..at + 2 + length)?;
            if b[at + 1] == 0xe1 && segment.starts_with(b"Exif\0\0") {
                return Some(&segment[6..]);
            }
            at += 2 + length;
        }
        return None;
    }
    let png = b.starts_with(&[0x89, b'P', b'N', b'G']);
    let mut at = if png { 8 } else { 12 };
    loop {
        let (name, length, from, next) = if png {
            let n = be(at)?;
            (b.get(at + 4..at + 8)?, n, at + 8, (at + 12).checked_add(n)?)
        } else {
            let n = le(at + 4)?;
            (b.get(at..at + 4)?, n, at + 8, (at + 8).checked_add(n + n % 2)?)
        };
        if name == b"eXIf" || name == b"EXIF" {
            let block = b.get(from..from.checked_add(length)?)?;
            return Some(block.strip_prefix(b"Exif\0\0").unwrap_or(block));
        }
        at = next;
    }
}

/// The orientation an EXIF block gives: tag 0x0112 of its first directory.
fn tag(b: &[u8]) -> Option<u8> {
    let little = b.starts_with(b"II");
    let two = |at: usize| b.get(at..at + 2).map(|v| if little { u16::from_le_bytes([v[0], v[1]]) } else { u16::from_be_bytes([v[0], v[1]]) });
    let four = |at: usize| Some(if little { two(at)? as usize | (two(at + 2)? as usize) << 16 } else { (two(at)? as usize) << 16 | two(at + 2)? as usize });
    let directory = four(4)?;
    let entries = two(directory)? as usize;
    (0..entries).map(|i| directory + 2 + i * 12).find(|at| two(*at) == Some(0x0112)).and_then(|at| two(at + 8)).map(|v| v as u8)
}

/// A picture file's record and index: one frame, on screen at every time.
pub fn probe(file: &Path, demuxer: &str, hash: &str, name: &str, path: &str, bytes: u64) -> Result<(MediaInfo, Index)> {
    let stream = media::still_stream(file, demuxer)?;
    let side = |key: &str| stream[key].as_u64().filter(|v| *v > 0).ok_or_else(|| err(format!("{name:?} cannot be read: it is damaged, or larger than the {} million pixels a picture may have. Import a smaller copy", MOST_PIXELS / 1_000_000)));
    let (width, height) = (side("width")?, side("height")?);
    if width.saturating_mul(height) > MOST_PIXELS || width.max(height) > 32_000 {
        return Err(err(format!("{name:?} is {width} by {height}; a picture may have {} million pixels. Import a smaller copy", MOST_PIXELS / 1_000_000)));
    }
    let (turned, clear) = (orientation(file), media::has_alpha(&stream) || stream["pix_fmt"] == "pal8");
    let (width, height) = if turned > 4 { (height, width) } else { (width, height) };
    let mut video = VideoInfo {
        width: width as u32,
        height: height as u32,
        frames: 1,
        frame_rate: Time::int(1),
        codec: stream["codec_name"].as_str().unwrap_or("").to_string(),
        start: Time::ZERO,
        end: Time::int(1),
        still: Some(Still { clear, turned }),
        clear: false,
    };
    // Read once, small: a file that cannot be is refused now, and one with nothing clear in it is as good as solid.
    let mut solid = true;
    decode(file, demuxer, &video, (1, 1), |alpha| solid &= alpha == 255)?;
    video.still = Some(Still { clear: clear && !solid, turned });
    let index = Index { time_base: Some(Time::int(1)), pts: vec![0], matrix: None };
    Ok((MediaInfo { hash: hash.to_string(), name: name.to_string(), path: path.to_string(), bytes, video: Some(video), audio: None, warnings: Vec::new() }, index))
}

/// The size to read a picture at that is drawn `most` canvas pixels large at
/// its largest and `now` in this frame: that largest size, halved while the
/// half is still enough. It depends on the clip alone, not on what else is
/// rendered.
pub fn size(video: &VideoInfo, most: (f64, f64), now: (f64, f64)) -> (u32, u32) {
    let by = (LONGEST as f64 / video.width.max(video.height) as f64).min(1.0);
    let side = |file: u32, most: f64| ((most.ceil().max(1.0)).min((file as f64 * by).round())) as u32;
    let (mut w, mut h) = (side(video.width, most.0).max(1), side(video.height, most.1).max(1));
    while w > 1 && h > 1 && (w / 2) as f64 >= now.0 && (h / 2) as f64 >= now.1 {
        (w, h) = (w / 2, h / 2);
    }
    (w, h)
}

/// The picture upright and at `size`, its colours multiplied by its alpha.
pub fn read(file: &Path, video: &VideoInfo, size: (u32, u32)) -> Result<Rgba> {
    let demuxer = demuxer(file).ok_or_else(|| err(format!("{:?} is no longer a PNG, JPEG or WebP picture", file.file_name().unwrap_or_default().to_string_lossy())))?;
    decode(file, demuxer, video, size, |_| ())
}

/// Read row by row, so only the smaller picture is held whole.
fn decode(file: &Path, demuxer: &str, video: &VideoInfo, (w, h): (u32, u32), mut each: impl FnMut(u8)) -> Result<Rgba> {
    // FFmpeg holds a picture whole. Of large ones it holds one at a time, whoever asks.
    static LARGE: Mutex<()> = Mutex::new(());
    let _one = (u64::from(video.width) * u64::from(video.height) > MANY_PIXELS).then(|| LARGE.lock().unwrap_or_else(|e| e.into_inner()));
    let turned = video.still.map_or(1, |s| s.turned);
    let on_side = turned > 4;
    let swap = |(a, b): (u32, u32)| if on_side { (b, a) } else { (a, b) };
    let ((fw, fh), (sw, sh)) = (swap((video.width, video.height)), swap((w, h)));
    let (fw, sw) = (fw as usize, sw as usize);
    let mut lying = vec![0u8; sw * sh as usize * 4];
    // Along each side a pixel of the file is `small` long and one of the picture `large`: whole
    // numbers, so each is weighed by exactly as much of it as lies in the other.
    let share = |at: usize, small: usize, large: usize| {
        let (from, to) = (at * small, (at + 1) * small);
        let (one, border) = (from / large, (from / large + 1) * large);
        (one, (to.min(border) - from) as u64, to.saturating_sub(border) as u64)
    };
    let (fh, tall) = (fh as usize, sh as usize);
    let columns: Vec<_> = (0..fw).map(|x| share(x, sw, fw)).collect();
    let mut across = vec![[0u64; 4]; sw];
    let mut sums = vec![[0u64; 4]; sw];
    let whole = (fw * fh) as u64;
    let mut close = |at: usize, sums: &mut Vec<[u64; 4]>| {
        for (x, sum) in sums.iter_mut().enumerate() {
            // The colours were weighed by alpha out of 255 as well.
            let color = |v: u64| ((v + whole * 255 / 2) / (whole * 255)) as u8;
            let px = [color(sum[0]), color(sum[1]), color(sum[2]), ((sum[3] + whole / 2) / whole) as u8];
            lying[(at * sw + x) * 4..][..4].copy_from_slice(&px);
            *sum = [0; 4];
        }
    };
    media::still_rows(file, demuxer, fw, fh, |y, row| {
        across.iter_mut().for_each(|sum| *sum = [0; 4]);
        for (px, (x, here, next)) in row.chunks_exact(4).zip(&columns) {
            each(px[3]);
            let a = px[3] as u64;
            let one = [px[0] as u64 * a, px[1] as u64 * a, px[2] as u64 * a, a];
            (0..4).for_each(|i| across[*x][i] += one[i] * here);
            if *next > 0 {
                (0..4).for_each(|i| across[x + 1][i] += one[i] * next);
            }
        }
        let (at, here, next) = share(y, tall, fh);
        let add = |sums: &mut Vec<[u64; 4]>, by: u64| sums.iter_mut().zip(&across).for_each(|(sum, row)| (0..4).for_each(|i| sum[i] += row[i] * by));
        add(&mut sums, here);
        // The last that lies in this row of the picture.
        if (y + 1) * tall >= (at + 1) * fh {
            close(at, &mut sums);
            if next > 0 {
                add(&mut sums, next);
            }
        }
    })?;
    if turned == 1 {
        return Ok(Rgba { width: w, height: h, data: Arc::new(lying) });
    }
    let (sh, w, h) = (sh as usize, w as usize, h as usize);
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            // Where the upright pixel lies in the file.
            let (fx, fy) = match turned {
                2 => (sw - 1 - x, y),
                3 => (sw - 1 - x, sh - 1 - y),
                4 => (x, sh - 1 - y),
                5 => (y, x),
                6 => (y, sh - 1 - x),
                7 => (sw - 1 - y, sh - 1 - x),
                _ => (sw - 1 - y, x),
            };
            data.extend_from_slice(&lying[(fy * sw + fx) * 4..][..4]);
        }
    }
    Ok(Rgba { width: w as u32, height: h as u32, data: Arc::new(data) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(width: u32, height: u32) -> VideoInfo {
        VideoInfo { width, height, frames: 1, frame_rate: Time::int(1), codec: String::new(), start: Time::ZERO, end: Time::int(1), still: None, clear: false }
    }

    #[test]
    fn a_picture_is_read_no_larger_than_it_is_drawn() {
        let photo = video(8000, 6000);
        assert_eq!(size(&photo, (1440.0, 1080.0), (1440.0, 1080.0)), (1440, 1080));
        assert_eq!(size(&photo, (1440.0, 1080.0), (400.0, 300.0)), (720, 540), "a half that is still enough");
        assert_eq!(size(&photo, (90000.0, 67500.0), (90000.0, 67500.0)), (4096, 3072), "never more than this");
        // Never larger than the file, and never nothing.
        assert_eq!(size(&video(40, 20), (400.0, 200.0), (400.0, 200.0)), (40, 20));
        assert_eq!(size(&video(4000, 2), (2.0, 0.001), (0.0, 0.0)), (2, 1));
    }

    #[test]
    fn the_orientation_is_found_where_cameras_write_it() {
        let block = |little: bool, value: u16| {
            let two = |v: u16| if little { v.to_le_bytes() } else { v.to_be_bytes() };
            let four = |v: u32| if little { v.to_le_bytes() } else { v.to_be_bytes() };
            let mut b = if little { b"II".to_vec() } else { b"MM".to_vec() };
            b.extend(two(42));
            b.extend(four(8));
            b.extend(two(2));
            for (tag, value) in [(0x010fu16, 9u16), (0x0112, value)] {
                b.extend(two(tag));
                b.extend(two(3));
                b.extend(four(1));
                b.extend(two(value));
                b.extend([0, 0]);
            }
            b
        };
        for little in [true, false] {
            let b = block(little, 6);
            let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xe1];
            jpeg.extend((b.len() as u16 + 8).to_be_bytes());
            jpeg.extend(b"Exif\0\0");
            jpeg.extend(&b);
            jpeg.extend([0xff, 0xda, 0, 2]);
            assert_eq!(exif(&jpeg).and_then(tag), Some(6));
            let mut webp = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
            webp.extend(3u32.to_le_bytes());
            webp.extend([1, 2, 3, 0]);
            webp.extend(b"EXIF");
            webp.extend((b.len() as u32).to_le_bytes());
            webp.extend(&b);
            assert_eq!(exif(&webp).and_then(tag), Some(6));
            // Cut off anywhere it is no orientation, and no fault.
            (0..jpeg.len()).for_each(|n| _ = exif(&jpeg[..n]).and_then(tag));
            (0..webp.len()).for_each(|n| _ = exif(&webp[..n]).and_then(tag));
        }
        assert_eq!(exif(&[0xff, 0xd8, 0xff, 0xda]), None);
    }
}
