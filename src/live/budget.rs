//! How much memory a live preview may hold, and how it is shared out: to the
//! decoders, the source frames kept of the picture, the small copies and the
//! ring the page reads. FFmpeg's part is reckoned, not asked for: what one takes
//! was counted (`tests/live_memory.rs`) and depends on its picture and threads.

/// The most of all of it together.
pub const MOST: u64 = 1 << 30;
/// And the least, however little the computer has: one clip of 1080p and the next.
const LEAST: u64 = 400 << 20;
/// The part of the computer's memory it may take, where that is less.
const PART: u64 = 10;

/// Threads a decoder may have, the most first. Each holds pictures of its own.
pub const THREADS: [u32; 4] = [8, 4, 2, 1];

/// The most decoders at once, however small their pictures.
pub const DECODERS: usize = 16;

/// How many threads of the processor it takes to decode so many pictures a second, of so many
/// pixels and so many bits each: H.264 on one of GitHub's machines, colours and all. A guess for any other.
pub fn load(rate: f64, pixels: u64, bits: f64) -> f64 {
    rate * (pixels as f64 * 3.6e-9 + bits * 8.5e-9)
}

/// As much of that as a live preview may count on: half of what there is. Two threads of one core
/// do little more than one, and the film is drawn and heard besides.
pub fn cores() -> f64 {
    std::thread::available_parallelism().map_or(2.0, |n| n.get() as f64) / 2.0
}

/// What each may hold, in bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shares {
    pub decoders: u64,
    pub frames: usize,
    pub copies: usize,
    /// Of the decoders' part, what a film with pictures in it keeps for those.
    pub pictures: usize,
    /// And what one with 3D scenes keeps for their triangles and pictures.
    pub scenes: usize,
}

/// The limit on a computer with so much memory.
pub fn limit(memory: Option<u64>) -> u64 {
    memory.map_or(MOST, |memory| (memory / PART).clamp(LEAST, MOST))
}

pub fn shares(limit: u64) -> Shares {
    let part = limit / 16;
    Shares { decoders: limit - super::MOST_BYTES as u64 - 2 * part, frames: part as usize, copies: part as usize, pictures: 2 * part as usize, scenes: 4 * part as usize }
}

/// The largest project that is kept in memory, which the decoders then have less: no more than a quarter of theirs, and
/// never what the clip of 1080p that is shown and the next one need. Only Windows needs it: see `Film::let_go`.
pub fn project(decoders: u64) -> u64 {
    if cfg!(windows) { decoders.saturating_sub(2 * decoder(1920 * 1080, 1)).min(decoders / 4) } else { 0 }
}

/// The program itself, and bytes to a pixel: whatever its threads, and more for each of them.
/// Counted with H.264 of four pictures to refer to. The first is FFmpeg 9.0.2 as the app
/// ships it for Windows, the second Ubuntu's 8.0.1, whose pictures take twice the room.
#[cfg(windows)]
const TAKES: (u64, u64, u64) = (24 << 20, 35, 5);
#[cfg(not(windows))]
const TAKES: (u64, u64, u64) = (60 << 20, 62, 5);

/// What a decoder of pictures of so many pixels takes, its buffer in this process included.
pub fn decoder(pixels: u64, threads: u32) -> u64 {
    let (program, pixel, thread) = TAKES;
    program + pixels * (pixel + thread * u64::from(threads))
}

/// The pixels to reckon a decoder by: two and a quarter times as many as there are for a video read with its
/// transparency, whose pictures are deeper and have a fourth plane. Counted with ProRes 4444.
pub fn weight(pixels: u64, clear: bool) -> u64 {
    if clear { pixels * 9 / 4 } else { pixels }
}

/// Finished pictures that wait in FFmpeg for the pipe. It would keep eight.
pub fn queue(threads: u32) -> u32 {
    (threads / 2).max(1)
}

/// The memory this computer has, where that can be asked.
#[cfg(target_os = "linux")]
pub fn memory() -> Option<u64> {
    let said = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = said.lines().find_map(|line| line.strip_prefix("MemTotal:"))?;
    Some(line.trim().trim_end_matches("kB").trim().parse::<u64>().ok()? << 10)
}

#[cfg(windows)]
pub fn memory() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain numbers, for which zero is a value.
    let mut said: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    said.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: it is as long as it says.
    (unsafe { GlobalMemoryStatusEx(&mut said) } != 0).then_some(said.ullTotalPhys)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn memory() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_a_gigabyte_and_less_on_a_small_computer() {
        let of = |gb: u64| limit(Some(gb << 30)) >> 20;
        assert_eq!([of(64), of(16), of(8), of(4), of(2)], [1024, 1024, 819, 409, 400]);
        assert_eq!(limit(None), MOST);
        for limit in [LEAST, 700 << 20, MOST] {
            let s = shares(limit);
            assert_eq!(s.decoders + s.frames as u64 + s.copies as u64 + super::super::MOST_BYTES as u64, limit);
            assert!(s.decoders - project(s.decoders) >= if cfg!(windows) { 2 } else { 1 } * decoder(1920 * 1080, 1), "{limit}");
        }
        #[cfg(any(windows, target_os = "linux"))]
        assert!(memory().is_some_and(|m| m > 1 << 29));
    }

    #[test]
    fn as_many_clips_fit_as_the_docs_say() {
        let most = shares(MOST).decoders;
        let fit = |pixels: u64, threads: u32| most / decoder(pixels, threads);
        let (hd, uhd) = (1920 * 1080, 3840 * 2160);
        match cfg!(windows) {
            true => assert_eq!((fit(hd, 1), fit(hd, 8), fit(uhd, 2), fit(uhd, 8)), (8, 4, 2, 1)),
            false => assert_eq!((fit(hd, 1), fit(hd, 8), fit(uhd, 1), fit(uhd, 4)), (4, 3, 1, 1)),
        }
    }
}
