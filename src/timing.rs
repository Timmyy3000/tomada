//! Where a render spends its time. With `TOMADA_TIMING=1` in the
//! environment the engine adds up the seconds of each stage and prints one
//! line per pass over a range of frames on standard error. Without it this
//! costs one check of a flag per stage and changes nothing that is drawn.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static TOTALS: Mutex<Vec<(&'static str, f64, u64)>> = Mutex::new(Vec::new());

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("TOMADA_TIMING").is_ok_and(|v| !v.is_empty() && v != "0"))
}

/// The moment a stage starts, when timing is on.
pub fn start() -> Option<Instant> {
    on().then(Instant::now)
}

/// Add the time since `since` to `stage`, and give back the moment now so
/// that stages can follow one another.
pub fn add(stage: &'static str, since: Option<Instant>) -> Option<Instant> {
    let since = since?;
    let now = Instant::now();
    let mut totals = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    match totals.iter_mut().find(|t| t.0 == stage) {
        Some(t) => (t.1, t.2) = (t.1 + (now - since).as_secs_f64(), t.2 + 1),
        None => totals.push((stage, (now - since).as_secs_f64(), 1)),
    }
    Some(now)
}

/// Add `n` to what `stage` counts, such as bytes copied, with no time.
pub fn count(stage: &'static str, n: u64) {
    if !on() {
        return;
    }
    let mut totals = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    match totals.iter_mut().find(|t| t.0 == stage) {
        Some(t) => t.2 += n,
        None => totals.push((stage, 0.0, n)),
    }
}

/// Print what has been added up since the last report, and start again.
pub fn report(what: &str, frames: i64) {
    if !on() {
        return;
    }
    let totals = std::mem::take(&mut *TOTALS.lock().unwrap_or_else(|e| e.into_inner()));
    if totals.is_empty() {
        return;
    }
    let parts: Vec<String> = totals.iter().map(|(stage, seconds, count)| format!("{stage} {:.1} ms x{count} ({:.2} ms each)", seconds * 1000.0, seconds * 1000.0 / *count as f64)).collect();
    eprintln!("[tomada] timing, {what}, {frames} frames: {}", parts.join(" | "));
}
