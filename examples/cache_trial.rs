//! Times each way to pack a frame. `cache_trial NAME WIDTH HEIGHT FRAMES.rgb ...`
use std::time::Instant;
use tomada::packed::{pack, unpack, WAYS};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    for set in a.chunks(4) {
        let (w, h): (u32, u32) = (set[1].parse().unwrap(), set[2].parse().unwrap());
        let raw = std::fs::read(&set[3]).unwrap();
        let frames: Vec<&[u8]> = raw.chunks_exact((w * h * 3) as usize).collect();
        for way in WAYS {
            let (mut p, mut u, mut size, mut most) = (Vec::new(), Vec::new(), 0, 0);
            for turn in 0..2 {
                for f in &frames {
                    let t = Instant::now();
                    let (body, sum) = pack(way, w, h, f);
                    let packed = t.elapsed();
                    let t = Instant::now();
                    let back = unpack(way, w, h, &body, &sum).expect("it reads back");
                    let read = t.elapsed();
                    assert!(back == *f, "{way} gives another picture back");
                    if turn == 1 { p.push(packed.as_secs_f64() * 1e3); u.push(read.as_secs_f64() * 1e3); size += body.len(); most = most.max(body.len()); }
                }
            }
            let mid = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
            println!("{:14}{:12}{:7.1} ms to pack {:7.1} ms to read {:8.3} MB a frame, {:8.3} at most", set[0], way, mid(&mut p), mid(&mut u), size as f64 / frames.len() as f64 / 1e6, most as f64 / 1e6);
        }
    }
}
