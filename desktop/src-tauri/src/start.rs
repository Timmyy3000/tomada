//! A start while the Tomada before it is still going (Windows).
//!
//! The single-instance plugin knows another Tomada by a named lock, and hands over to its window. A Tomada that was ended
//! by force, or is closing, can hold the lock for a moment without having the window any more: then the plugin ends the
//! new start after a second, without a word. So the lock is looked at before the plugin does: such a start waits, and
//! says so when it takes long.

use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(100);

/// Whether the lock is held by something that isn't there for anybody.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lock {
    /// Nobody has it, or a Tomada with its window: the plugin does the rest.
    Settled,
    Left,
}

/// Waits for the lock; false when it is left even then.
fn waits(look: impl Fn() -> Lock, patience: Duration) -> bool {
    let began = Instant::now();
    while look() == Lock::Left {
        if began.elapsed() >= patience {
            return false;
        }
        std::thread::sleep(PAUSE);
    }
    true
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The names are the plugin's (tauri-plugin-single-instance, platform_impl/windows.rs).
fn look(identifier: &str) -> Lock {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let [lock, class, window] = ["sim", "sic", "siw"].map(|end| wide(&format!("{identifier}-{end}")));
    // SAFETY: plain Win32 calls with names that end in a zero and outlive them; the handle is closed at once.
    unsafe {
        let Ok(held) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(lock.as_ptr())) else { return Lock::Settled };
        let _ = CloseHandle(held);
        if FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(window.as_ptr())).is_ok() {
            Lock::Settled
        } else {
            Lock::Left
        }
    }
}

/// Whether this start goes on. Asked for a film to watch, nobody sits before a window to answer: that goes on in any case.
pub fn free(identifier: &str) -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDRETRY, MB_ICONINFORMATION, MB_RETRYCANCEL, MB_SETFOREGROUND};
    let watches = crate::watch::Watch::of(&std::env::args().collect::<Vec<_>>()).is_some();
    let says = wide("The Tomada that was open before hasn’t ended yet, so this one can’t start.\n\nTry again in a moment. If it stays like this, restart your computer. Your films are safe.");
    while !waits(|| look(identifier), PATIENCE) {
        if watches {
            break;
        }
        // SAFETY: both texts end in a zero and outlive the call, which returns once it is answered.
        if unsafe { MessageBoxW(None, PCWSTR(says.as_ptr()), w!("Tomada"), MB_RETRYCANCEL | MB_ICONINFORMATION | MB_SETFOREGROUND) } != IDRETRY {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::CreateMutexW;

    const SHORT: Duration = Duration::from_millis(300);

    #[test]
    fn a_start_waits_for_a_lock_that_was_left_and_no_longer_than_it_may() {
        let name = format!("video.tomada.test-{}", std::process::id());
        assert!(waits(|| look(&name), Duration::ZERO), "nobody holds it");
        let lock = wide(&format!("{name}-sim"));
        // SAFETY: the name ends in a zero and outlives the call.
        let held = unsafe { CreateMutexW(None, true, PCWSTR(lock.as_ptr())) }.unwrap();
        assert!(!waits(|| look(&name), SHORT), "held, and no window to hand over to");
        let held = held.0 as usize;
        let end = std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            // SAFETY: the handle made above, closed once.
            unsafe { CloseHandle(windows::Win32::Foundation::HANDLE(held as _)) }.unwrap();
        });
        assert!(waits(|| look(&name), Duration::from_secs(20)), "let go meanwhile");
        end.join().unwrap();
    }
}
