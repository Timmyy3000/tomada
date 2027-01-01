//! Whether two pictures are the same one.

/// Elsewhere to the byte. On a Mac the same words drawn beside something else, or another way, are off by 1 of 255 in up to 6
/// pixels of a picture: measured on two machines on 1 January 2027, the same in every run, and in 0.9.11 as well. So much
/// is let pass there, for a few more pixels, and no more.
#[allow(dead_code)]
pub fn alike(a: &[u8], b: &[u8]) -> bool {
    a == b || cfg!(target_os = "macos") && a.len() == b.len() && {
        let steps = |(p, q): (&[u8], &[u8])| p.iter().zip(q).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
        let off: Vec<u8> = a.chunks_exact(3).zip(b.chunks_exact(3)).map(steps).filter(|step| *step > 0).collect();
        off.len() <= 12 && off.iter().all(|step| *step == 1)
    }
}

/// Whether a pixel is another one: on a Mac not for a step of 1, for the same reason.
#[allow(dead_code)]
pub fn differs(p: &[u8], q: &[u8]) -> bool {
    p.iter().zip(q).any(|(p, q)| p.abs_diff(*q) > cfg!(target_os = "macos") as u8)
}
