//! PNG in and out. Encoding is fixed so equal pixels give equal files.

use std::sync::Arc;

use crate::contract::{Code, Error, Result};

#[derive(Clone)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row by row, its colours multiplied by its alpha.
    /// Shared: a frame handed to another thread is not copied.
    pub data: Arc<Vec<u8>>,
}

pub fn decode_png(bytes: &[u8]) -> Result<Rgba> {
    let bad = |e: String| Error::new(Code::InvalidRequest, format!("not a usable PNG image: {e}"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| bad(e.to_string()))?;
    let (width, height) = (reader.info().width, reader.info().height);
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(bad(format!("{width}x{height} is outside 1..8192 pixels")));
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).map_err(|e| bad(e.to_string()))?;
    if (frame.width, frame.height) != (width, height) {
        return Err(bad("its first picture is smaller than the file says".into()));
    }
    let px = &buf[..frame.buffer_size()];
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    let over_black = |v: u8, a: u8| ((v as u32 * a as u32 + 127) / 255) as u8;
    match frame.color_type {
        png::ColorType::Rgb => px.chunks_exact(3).for_each(|p| data.extend_from_slice(&[p[0], p[1], p[2], 255])),
        png::ColorType::Rgba => {
            px.chunks_exact(4).for_each(|p| data.extend_from_slice(&[over_black(p[0], p[3]), over_black(p[1], p[3]), over_black(p[2], p[3]), 255]))
        }
        png::ColorType::Grayscale => px.iter().for_each(|&g| data.extend_from_slice(&[g, g, g, 255])),
        png::ColorType::GrayscaleAlpha => px.chunks_exact(2).for_each(|p| {
            let g = over_black(p[0], p[1]);
            data.extend_from_slice(&[g, g, g, 255])
        }),
        other => return Err(bad(format!("unsupported colour type {other:?}"))),
    }
    Ok(Rgba { width, height, data: Arc::new(data) })
}

/// Encode packed RGB8 as an 8-bit truecolour PNG. The bytes are the same on
/// every run and platform for the same pixels.
///
/// `fast` is for frames of a timeline, which are previews: fast compression
/// with one filter for every row takes milliseconds for a 1080p frame where
/// the default level takes hundreds, for a larger file. Otherwise, for
/// stills, the default level with the Paeth filter: smaller, and the bytes
/// stills have always had.
pub fn encode_png(width: u32, height: u32, rgb: &[u8], fast: bool) -> Result<Vec<u8>> {
    encode(width, height, rgb, png::ColorType::Rgb, fast)
}

/// [`encode_png`] of RGBA8 with straight alpha, fast.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    encode(width, height, rgba, png::ColorType::Rgba, true)
}

fn encode(width: u32, height: u32, pixels: &[u8], color: png::ColorType, fast: bool) -> Result<Vec<u8>> {
    let err = |e: png::EncodingError| Error::new(Code::Io, format!("PNG encoding failed: {e}"));
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    if fast {
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Up);
    } else {
        encoder.set_compression(png::Compression::Default);
        encoder.set_filter(png::FilterType::Paeth);
    }
    encoder.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
    let mut writer = encoder.write_header().map_err(err)?;
    writer.write_image_data(pixels).map_err(err)?;
    writer.finish().map_err(err)?;
    Ok(out)
}

/// A decoded frame for the card: packed RGB8, or when it is `clear` RGBA8 with
/// straight alpha, by which its colours are multiplied here.
pub fn drawn(frame: &[u8], clear: bool) -> Vec<u8> {
    if !clear {
        return rgba_of(frame);
    }
    let mut out = frame.to_vec();
    for p in out.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        // Rounded to the nearest: exact for every pair of bytes.
        let by = |v: u8| {
            let t = u16::from(v) * a + 128;
            ((t + (t >> 8)) >> 8) as u8
        };
        (p[0], p[1], p[2]) = (by(p[0]), by(p[1]), by(p[2]));
    }
    out
}

/// Packed RGB8 as RGBA8 with every pixel opaque.
pub fn rgba_of(rgb: &[u8]) -> Vec<u8> {
    const OPAQUE: u32 = 0xff00_0000;
    let mut out = vec![0u8; rgb.len() / 3 * 4];
    // Four pixels at a time, which are three words there and four here: every frame that is drawn goes through this.
    let (mut to, mut from) = (out.chunks_exact_mut(16), rgb.chunks_exact(12));
    for (o, p) in to.by_ref().zip(from.by_ref()) {
        let [a, b, c] = [0, 4, 8].map(|i| u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]));
        for (o, v) in o.chunks_exact_mut(4).zip([a, a >> 24 | b << 8, b >> 16 | c << 16, c >> 8]) {
            o.copy_from_slice(&(v | OPAQUE).to_le_bytes());
        }
    }
    for (o, p) in to.into_remainder().chunks_exact_mut(4).zip(from.remainder().chunks_exact(3)) {
        o.copy_from_slice(&[p[0], p[1], p[2], 255]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_keep_their_places_beside_an_opaque_alpha() {
        for pixels in 0..23 {
            let rgb: Vec<u8> = (0..pixels * 3).map(|i| (i * 37 + 11) as u8).collect();
            let right: Vec<u8> = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            assert_eq!(rgba_of(&rgb), right, "{pixels} pixels");
        }
    }
}
