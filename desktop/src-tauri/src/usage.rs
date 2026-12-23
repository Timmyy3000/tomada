//! What Tomada uses of this computer, for Settings, Monitoring. Read only while that page asks, once a second: closed, it
//! holds nothing and costs nothing. Of other programs nothing leaves this file.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Window,
    Engine,
    /// The ffmpeg the engine reads and writes video with.
    Video,
    /// The agent host. The agents it starts are programs of their own.
    Agent,
}

/// Of the whole computer: `processor` and `card` in percent, `memory` in bytes. No `card` where Windows doesn't count it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
struct Uses {
    processor: f64,
    memory: u64,
    card: Option<f64>,
}

#[derive(Serialize)]
struct Card {
    /// Two can have one name.
    id: String,
    name: String,
    load: f64,
    memory: u64,
    /// Its own memory. None when it works in the computer's.
    of: Option<u64>,
}

#[derive(Serialize)]
pub struct Usage {
    parts: BTreeMap<Part, Uses>,
    /// The computer's memory.
    memory: u64,
    /// None where Windows doesn't count what the cards do.
    cards: Option<Vec<Card>>,
}

#[derive(Default)]
pub struct Meter(Mutex<Option<os::Meter>>);

/// What Tomada uses now, since the last time it was asked. None while its window is minimised: nobody sees it.
#[tauri::command(async)]
pub fn usage(window: tauri::Window, meter: tauri::State<'_, Meter>) -> Result<Option<Usage>, String> {
    let mut held = meter.0.lock().unwrap_or_else(|e| e.into_inner());
    if window.is_minimized().unwrap_or(false) {
        held.take();
        return Ok(None);
    }
    if held.is_none() {
        // The first answer is of a moment too.
        let mut new = os::Meter::new()?;
        new.read()?;
        std::thread::sleep(std::time::Duration::from_millis(300));
        *held = Some(new);
    }
    held.as_mut().expect("just made").read().map(Some)
}

/// The page is closed. Off the main thread: it may have to wait for a reading to end.
#[tauri::command(async)]
pub fn usage_done(meter: tauri::State<'_, Meter>) {
    meter.0.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// A running program: its number, the one that started it, and its file's name.
struct Program {
    id: u32,
    parent: u32,
    file: String,
}

/// Which of the programs are Tomada's, and what part of it. `after(child, parent)`: whether the child began later; a
/// number is given out again, so the one named as parent may be another program by now.
fn ours(me: u32, all: &[Program], after: impl Fn(u32, u32) -> bool) -> HashMap<u32, Part> {
    let mut parts = HashMap::from([(me, Part::Window)]);
    // With what of Tomada it was started by, if by any: an agent starts engines too.
    let mut next = vec![(me, Some(Part::Window))];
    let mut seen = std::collections::HashSet::from([me]);
    while let Some((id, by)) = next.pop() {
        for p in all.iter().filter(|p| p.parent == id) {
            if seen.contains(&p.id) || !after(p.id, id) {
                continue;
            }
            seen.insert(p.id);
            let file = p.file.to_ascii_lowercase();
            let part = match by {
                _ if file.starts_with("tomada-mcp") => Some(Part::Engine),
                Some(Part::Window) if file.starts_with("tomada-agent") => Some(Part::Agent),
                Some(Part::Window) if file.starts_with("msedgewebview2") => Some(Part::Window),
                Some(Part::Engine | Part::Video) if file.starts_with("ffmpeg") || file.starts_with("ffprobe") => Some(Part::Video),
                _ => None,
            };
            if let Some(part) = part {
                parts.insert(p.id, part);
            }
            next.push((p.id, part));
        }
    }
    parts
}

/// The program, the card and the part of the card that Windows counts under a name such as
/// `pid_10536_luid_0x00000000_0x00014015_phys_0_eng_3_engtype_Compute`.
fn counted(name: &str) -> Option<(u32, u64, &str)> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once("_luid_0x")?;
    let (high, rest) = rest.split_once("_0x")?;
    let (low, rest) = rest.split_once('_').unwrap_or((rest, ""));
    let luid = u64::from(u32::from_str_radix(high, 16).ok()?) << 32 | u64::from(u32::from_str_radix(low, 16).ok()?);
    Some((pid.parse().ok()?, luid, rest))
}

/// How busy a card is: as busy as the busiest of its parts, as the Task Manager says it.
fn busiest<'a, K: Eq + std::hash::Hash>(loads: impl Iterator<Item = (K, &'a f64)>) -> f64 {
    let mut by = HashMap::new();
    for (k, v) in loads {
        *by.entry(k).or_insert(0.0) += v;
    }
    by.into_values().fold(0.0, f64::max).min(100.0)
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::mem::size_of;
    use std::time::Instant;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Performance::*;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{GetActiveProcessorCount, GetProcessTimes, OpenProcess, ALL_PROCESSOR_GROUPS, PROCESS_QUERY_LIMITED_INFORMATION};

    /// Its own memory under this is a corner of the computer's, set aside for a card that is part of the processor.
    const OWN: u64 = 1 << 30;

    struct Adapter {
        luid: u64,
        name: String,
        own: u64,
    }

    /// What Windows counts for every program's use of the cards. Absent where it counts none.
    struct Counts {
        query: PDH_HQUERY,
        load: PDH_HCOUNTER,
        dedicated: PDH_HCOUNTER,
        shared: PDH_HCOUNTER,
    }

    pub struct Meter {
        counts: Option<Counts>,
        adapters: Vec<Adapter>,
        memory: u64,
        processors: f64,
        /// When it was last read, and each program's time on the processor by then, in 100 ns.
        last: Option<(Instant, HashMap<u32, u64>)>,
    }
    // The query is used by whoever holds the lock.
    unsafe impl Send for Meter {}

    impl Drop for Counts {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    impl Counts {
        fn new() -> Option<Self> {
            unsafe {
                let mut query = PDH_HQUERY::default();
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let mut counts = Self { query, load: Default::default(), dedicated: Default::default(), shared: Default::default() };
                let all = [
                    (w!(r"\GPU Engine(*)\Utilization Percentage"), &mut counts.load),
                    (w!(r"\GPU Process Memory(*)\Dedicated Usage"), &mut counts.dedicated),
                    (w!(r"\GPU Process Memory(*)\Shared Usage"), &mut counts.shared),
                ];
                for (path, counter) in all {
                    if PdhAddEnglishCounterW(query, path, 0, counter) != 0 {
                        return None;
                    }
                }
                Some(counts)
            }
        }

        /// The counts of our programs alone.
        fn read(&self, counter: PDH_HCOUNTER, ours: &HashMap<u32, Part>) -> Vec<(u32, u64, String, f64)> {
            let (mut bytes, mut count) = (0, 0);
            unsafe {
                PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
                if bytes == 0 {
                    return Vec::new();
                }
                // Room for the names too, which it puts behind the items.
                let mut room = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); bytes as usize / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1];
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(room.as_mut_ptr())) != 0 {
                    return Vec::new();
                }
                room[..count as usize]
                    .iter()
                    .filter(|i| i.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA || i.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA)
                    .filter_map(|i| {
                        let name = i.szName.to_string().ok()?;
                        let (id, luid, of) = counted(&name)?;
                        ours.contains_key(&id).then(|| (id, luid, of.to_owned(), i.FmtValue.Anonymous.doubleValue))
                    })
                    .collect()
            }
        }
    }

    struct Open(HANDLE);
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    fn open(id: u32) -> Option<Open> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok().map(Open)
    }

    /// When it began, and its time on the processor, in 100 ns.
    fn times(p: &Open) -> Option<(u64, u64)> {
        let [mut began, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe { GetProcessTimes(p.0, &mut began, &mut ended, &mut kernel, &mut user) }.ok()?;
        let of = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        Some((of(began), of(kernel) + of(user)))
    }

    /// The memory that is its alone and in use, as the Task Manager says it.
    fn memory(p: &Open) -> u64 {
        let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        if unsafe { GetProcessMemoryInfo(p.0, (&raw mut m).cast(), size) }.is_ok() {
            // An older Windows takes the structure and leaves the field it doesn't know at 0.
            return if m.PrivateWorkingSetSize > 0 { m.PrivateWorkingSetSize } else { m.PrivateUsage } as u64;
        }
        // Or it takes only the first one it had: with what is shared.
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        unsafe { GetProcessMemoryInfo(p.0, &mut m, size) }.map_or(0, |()| m.WorkingSetSize as u64)
    }

    fn programs() -> Result<Vec<Program>, String> {
        let snap = Open(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|e| e.to_string())?);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut out = Vec::new();
        let mut more = unsafe { Process32FirstW(snap.0, &mut e) };
        while more.is_ok() {
            let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push(Program { id: e.th32ProcessID, parent: e.th32ParentProcessID, file: String::from_utf16_lossy(&e.szExeFile[..end]) });
            more = unsafe { Process32NextW(snap.0, &mut e) };
        }
        Ok(out)
    }

    fn adapters() -> Vec<Adapter> {
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
        (0..)
            .map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok())
            .filter_map(|a| unsafe { a.GetDesc1() }.ok())
            .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            .map(|d| Adapter {
                luid: u64::from(d.AdapterLuid.HighPart as u32) << 32 | u64::from(d.AdapterLuid.LowPart),
                name: String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_owned(),
                own: d.DedicatedVideoMemory as u64,
            })
            .collect()
    }

    impl Meter {
        pub fn new() -> Result<Self, String> {
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            unsafe { GlobalMemoryStatusEx(&mut m) }.map_err(|e| e.to_string())?;
            let processors = f64::from(unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1));
            Ok(Self { counts: Counts::new(), adapters: adapters(), memory: m.ullTotalPhys, processors, last: None })
        }

        pub fn read(&mut self) -> Result<Usage, String> {
            let began = |id| open(id).and_then(|p| times(&p)).map(|t| t.0);
            let ours = ours(std::process::id(), &programs()?, |child, parent| matches!((began(child), began(parent)), (Some(c), Some(p)) if c >= p));
            let now = Instant::now();
            let mut parts = BTreeMap::<Part, Uses>::new();
            let mut spent = HashMap::new();
            for (&id, &part) in &ours {
                let Some(p) = open(id) else { continue };
                let uses = parts.entry(part).or_default();
                uses.memory += memory(&p);
                if let Some((_, time)) = times(&p) {
                    spent.insert(id, time);
                    if let Some((at, before)) = &self.last {
                        let share = time.saturating_sub(before.get(&id).copied().unwrap_or(0)) as f64 / 1e7 / now.duration_since(*at).as_secs_f64().max(0.001);
                        uses.processor += share / self.processors * 100.0;
                    }
                }
            }
            self.last = Some((now, spent));

            let mut cards = None;
            if let Some(c) = self.counts.as_ref().filter(|c| !self.adapters.is_empty() && unsafe { PdhCollectQueryData(c.query) } == 0) {
                let mut all = Vec::new();
                let load = c.read(c.load, &ours);
                let [dedicated, shared] = [c.dedicated, c.shared].map(|k| c.read(k, &ours));
                for (part, uses) in &mut parts {
                    uses.card = Some(busiest(load.iter().filter(|(id, ..)| ours.get(id) == Some(part)).map(|(_, luid, of, v)| ((luid, of), v))));
                }
                for a in &self.adapters {
                    let sum = |of: &[(u32, u64, String, f64)]| of.iter().filter(|(_, luid, ..)| *luid == a.luid).map(|(.., v)| *v as u64).sum::<u64>();
                    let own = a.own >= OWN;
                    all.push(Card {
                        id: format!("{:x}", a.luid),
                        name: a.name.clone(),
                        load: busiest(load.iter().filter(|(_, luid, ..)| *luid == a.luid).map(|(_, _, of, v)| (of, v))),
                        memory: sum(&dedicated) + if own { 0 } else { sum(&shared) },
                        of: own.then_some(a.own),
                    });
                }
                cards = Some(all);
            }
            for uses in parts.values_mut() {
                uses.processor = uses.processor.min(100.0);
            }
            Ok(Usage { parts, memory: self.memory, cards })
        }
    }
}

/// ponytail: Windows only, as the app is. Elsewhere the page says that it can't tell.
#[cfg(not(windows))]
mod os {
    pub struct Meter;
    impl Meter {
        pub fn new() -> Result<Self, String> {
            Err("only on Windows".into())
        }
        pub fn read(&mut self) -> Result<super::Usage, String> {
            Err("only on Windows".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(id: u32, parent: u32, file: &str) -> Program {
        Program { id, parent, file: file.into() }
    }

    #[test]
    fn counts_what_tomada_runs_and_nothing_else() {
        let all = [
            program(1, 0, "explorer.exe"),
            program(2, 1, "ffmpeg.exe"),
            program(10, 1, "Tomada.exe"),
            program(11, 10, "msedgewebview2.exe"),
            program(12, 11, "msedgewebview2.exe"),
            program(13, 10, "tomada-mcp.exe"),
            program(14, 13, "FFMPEG.EXE"),
            program(15, 10, "tomada-agent.exe"),
            // An agent, what it runs for itself, and the engine it was given.
            program(16, 15, "claude.exe"),
            program(17, 16, "ffmpeg.exe"),
            program(18, 16, "tomada-mcp.exe"),
            program(19, 18, "ffprobe.exe"),
            program(20, 10, "explorer.exe"),
            // Names a program that ended long ago, whose number the app has now.
            program(21, 10, "tomada-mcp.exe"),
        ];
        let ours = ours(10, &all, |child, _| child != 21);
        let mut of = BTreeMap::<Part, Vec<u32>>::new();
        for (id, part) in ours {
            of.entry(part).or_default().push(id);
        }
        of.values_mut().for_each(|v| v.sort());
        assert_eq!(of, BTreeMap::from([(Part::Window, vec![10, 11, 12]), (Part::Engine, vec![13, 18]), (Part::Video, vec![14, 19]), (Part::Agent, vec![15])]));
    }

    #[test]
    fn programs_that_name_each_other_end() {
        assert_eq!(ours(1, &[program(1, 2, "a"), program(2, 1, "b")], |_, _| true).len(), 1);
    }

    #[test]
    fn reads_what_windows_counts_under() {
        assert_eq!(counted("pid_10536_luid_0x00000000_0x00014015_phys_0_eng_3_engtype_Compute 1"), Some((10536, 0x14015, "phys_0_eng_3_engtype_Compute 1")));
        assert_eq!(counted("pid_7_luid_0x00000001_0x000172af_phys_0"), Some((7, 0x1_0001_72af, "phys_0")));
        for no in ["", "_Total", "pid_x_luid_0x0_0x1_phys_0", "pid_1"] {
            assert_eq!(counted(no), None, "{no:?}");
        }
    }

    #[test]
    fn a_card_is_as_busy_as_its_busiest_part() {
        assert_eq!(busiest([("3d", &20.0), ("copy", &5.0), ("3d", &12.5)].into_iter()), 32.5);
        assert_eq!(busiest([("3d", &80.0), ("3d", &40.0)].into_iter()), 100.0);
        assert_eq!(busiest(std::iter::empty::<(u8, &f64)>()), 0.0);
    }

    /// Of this test itself, which has no cards to speak of on a build machine.
    #[cfg(windows)]
    #[test]
    fn reads_this_computer() {
        let mut meter = os::Meter::new().unwrap();
        meter.read().unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_millis(400);
        while std::time::Instant::now() < until {
            std::hint::spin_loop();
        }
        let usage = meter.read().unwrap();
        let window = usage.parts[&Part::Window];
        assert!(window.processor > 0.0 && window.processor <= 100.0, "{window:?}");
        assert!(window.memory > 100_000 && window.memory < usage.memory, "{window:?} of {}", usage.memory);
        assert!(usage.cards.iter().flatten().all(|c| c.load <= 100.0 && !c.name.is_empty()));
    }
}
