//! Regenerates the synthetic still: `cargo run --example make_fixture -- fixtures/still.png`
//! Integer maths only, so the file is the same on every machine.

fn main() {
    let path = std::env::args().nth(1).expect("usage: make_fixture <out.png>");
    let (w, h) = (1280u32, 720u32);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            // Diagonal gradient, a coarse grid, a flat panel and a disc.
            let mut px = [(20 + x * 60 / w) as u8, (28 + y * 70 / h) as u8, (60 + (x + y) * 90 / (w + h)) as u8];
            if x % 160 == 0 || y % 120 == 0 {
                px = [px[0] + 14, px[1] + 14, px[2] + 14];
            }
            if (140..520).contains(&x) && (470..620).contains(&y) {
                px = [226, 120, 54];
            }
            let (dx, dy) = (x as i64 - 1010, y as i64 - 250);
            if dx * dx + dy * dy <= 130 * 130 {
                px = [52, 168, 150];
            }
            rgb.extend_from_slice(&px);
        }
    }
    std::fs::write(&path, tomada::image::encode_png(w, h, &rgb, false).unwrap()).unwrap();
    println!("{path}: {w}x{h}");
}
