//! How much memory is free on this computer.

/// In bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Free {
    /// To be had without putting anything out to disk.
    pub quick: u64,
    /// To be had at all: more than this fails, or ends the program.
    pub at_all: u64,
    pub total: u64,
}

#[cfg(target_os = "linux")]
pub fn free() -> Option<Free> {
    let said = std::fs::read_to_string("/proc/meminfo").ok()?;
    let of = |name: &str| -> Option<u64> {
        let line = said.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        Some(line.trim().trim_end_matches("kB").trim().parse::<u64>().ok()? << 10)
    };
    let quick = of("MemAvailable")?;
    Some(Free { quick, at_all: quick + of("SwapFree").unwrap_or(0), total: of("MemTotal")? })
}

#[cfg(windows)]
pub fn free() -> Option<Free> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain numbers, for which zero is a value.
    let mut said: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    said.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: it is as long as it says.
    let done = unsafe { GlobalMemoryStatusEx(&mut said) } != 0;
    // Windows gives a program no more than it has room for in memory and its page file together.
    done.then_some(Free { quick: said.ullAvailPhys, at_all: said.ullAvailPageFile, total: said.ullTotalPhys })
}

#[cfg(target_os = "macos")]
pub fn free() -> Option<Free> {
    let mut total = 0u64;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: the name ends in a zero, and `total` is as long as `size` says.
    let known = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut total as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
    // SAFETY: plain numbers, for which zero is a value.
    let mut said: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    #[allow(deprecated)]
    // SAFETY: `said` has room for `count` numbers.
    let done = unsafe { libc::host_statistics64(libc::mach_host_self(), libc::HOST_VM_INFO64, (&mut said as *mut libc::vm_statistics64).cast(), &mut count) } == libc::KERN_SUCCESS;
    // SAFETY: asks for a number.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
    // What nobody has, and what is only kept because nobody wanted the room: the speculative pages are among the free.
    let quick = (said.free_count as u64 + said.inactive_count as u64 + said.purgeable_count as u64) * page;
    // It packs and swaps what does not fit, as long as the disk has room.
    (known && done).then_some(Free { quick: quick.min(total), at_all: total, total })
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn free() -> Option<Free> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_free_is_less_than_there_is() {
        let free = super::free();
        if cfg!(any(target_os = "linux", windows, target_os = "macos")) {
            let free = free.unwrap();
            assert!(free.quick > 1 << 20 && free.quick <= free.total && free.total > 1 << 29, "{free:?}");
        }
    }
}
