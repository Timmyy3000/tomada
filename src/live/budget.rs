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

/// What each may hold, in bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shares {
    pub decoders: u64,
    pub frames: usize,
    pub copies: usize,
}

/// The limit on a computer with so much memory.
pub fn limit(memory: Option<u64>) -> u64 {
    memory.map_or(MOST, |memory| (memory / PART).clamp(LEAST, MOST))
}

pub fn shares(limit: u64) -> Shares {
    let part = limit / 12;
    Shares { decoders: limit - super::MOST_BYTES as u64 - 2 * part, frames: part as usize, copies: part as usize }
}

/// What a decoder of pictures of so many pixels takes, its buffer in this process included.
pub fn decoder(pixels: u64, threads: u32) -> u64 {
    // The program itself; then pictures as they are decoded, one and a half bytes to a pixel,
    // and as they are handed on, three.
    let decoded = pixels * 3 / 2 * (6 + 5 * u64::from(threads) / 2);
    let handed = pixels * 3 * (3 + u64::from(queue(threads)));
    (45 << 20) + decoded + handed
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
            assert!(s.decoders >= 2 * decoder(1920 * 1080, 1), "{limit}: two of 1080p fit");
        }
        #[cfg(any(windows, target_os = "linux"))]
        assert!(memory().is_some_and(|m| m > 1 << 29));
    }

    #[test]
    fn eight_clips_of_1080p_fit() {
        assert!(8 * decoder(1920 * 1080, 1) <= shares(MOST).decoders, "{} MB each", decoder(1920 * 1080, 1) >> 20);
    }
}
