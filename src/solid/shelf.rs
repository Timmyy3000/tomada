//! The pictures of 3D scenes, unpacked only for as long as they are of use.
//!
//! A picture of 2048 pixels a side is 16 MB unpacked and a tenth of that in its file, and a film can have hundreds in
//! its scenes, of which one is on screen. So a scene holds what it takes to get each of them again: the file of the
//! project it is in, and where in it. Unpacked, the ones used last stay on a shelf with a limit, for the card to be
//! given them again. The same picture in several files and scenes is one, here and on the card.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use super::glb::{self, Pic};
use crate::contract::{Code, Error, Result};

/// Where the files of a project are read from again.
pub struct Files {
    /// The project: what one of them holds is no other's, which may be gone by then.
    pub whose: String,
    pub read: Box<dyn Fn(&str) -> Result<Arc<Vec<u8>>> + Send + Sync>,
}

impl Files {
    /// For a scene that is only looked at and never drawn.
    pub fn nowhere() -> Arc<Files> {
        Arc::new(Files { whose: String::new(), read: Box::new(|_| Err(Error::new(Code::Render, "this scene was laid out only to be checked"))) })
    }
}

/// What a picture is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// One in a model's file.
    Model,
    /// The same, with the colours of a material that is clear in part.
    Clear,
    /// A file of its own, laid on a part.
    Alone,
    /// One of many cells, in so many columns and rows.
    Cells(u32, u32),
}

/// How a picture is made of its bytes: `halved` so many times more than it always is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct How {
    pub kind: Kind,
    pub halved: u32,
}

impl How {
    /// The size it is used at, of one that is `whole` in its file.
    pub fn size(self, whole: (u32, u32)) -> (u32, u32) {
        let (width, height) = match self.kind {
            Kind::Model | Kind::Clear => glb::smaller(whole, glb::USED_SIDE),
            Kind::Alone => glb::smaller(whole, ALONE_SIDE),
            Kind::Cells(columns, rows) => glb::cells(whole, columns, rows).0,
        };
        let half = |side: u32| side.checked_shr(self.halved).unwrap_or(0).max(1);
        (half(width), half(height))
    }

    pub fn unpacked(self, bytes: &[u8]) -> Option<Pic> {
        let pic = glb::picture(bytes, u64::MAX)?;
        let pic = match self.kind {
            Kind::Model => glb::small(pic, glb::USED_SIDE),
            Kind::Clear => glb::small(glb::filled(pic), glb::USED_SIDE),
            Kind::Alone => glb::small(glb::filled(pic), ALONE_SIDE),
            Kind::Cells(columns, rows) => glb::tiled(glb::filled(pic), columns, rows).0,
        };
        Some((0..self.halved).fold(pic, |pic, _| pic.half()))
    }
}

/// Longest side of one that is a file of its own.
const ALONE_SIDE: u32 = 4096;

/// A file of a project that a picture is in, and where in it.
#[derive(Clone)]
struct Home {
    files: Arc<Files>,
    file: String,
    at: Range<usize>,
}

impl Home {
    fn same_file(&self, other: &Home) -> bool {
        self.files.whose == other.files.whose && self.file == other.file
    }
}

/// One picture of a scene.
pub struct Leaf {
    pub width: u32,
    pub height: u32,
    from: From,
}

enum From {
    There(Arc<Pic>),
    Packed {
        /// Where it can be had, the newest last: a project may be gone by now, or be another one of that name.
        homes: Mutex<Vec<Home>>,
        how: How,
        /// Bytes it takes while it is unpacked, before it is made smaller, once it is as large as it ever is used,
        /// and as it lies in the file.
        work: usize,
        laid: usize,
        whole: usize,
        pic: Mutex<Weak<Pic>>,
    },
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Leaf {
    /// One that is unpacked and stays so, as a frame of a video does.
    pub fn there(pic: Arc<Pic>) -> Arc<Leaf> {
        Arc::new(Leaf { width: pic.width, height: pic.height, from: From::There(pic) })
    }

    /// The picture that the bytes `at` of a file of the project are: `whole` as it lies there, and made as
    /// large as it is used. One that is known by `name`, the hash of those bytes, is that one, whichever file it was in.
    pub fn packed(files: &Arc<Files>, file: &str, name: [u8; 32], at: Range<usize>, how: How, whole: (u32, u32)) -> Arc<Leaf> {
        type Known = HashMap<(How, [u8; 32]), Weak<Leaf>>;
        static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
        let name = (how, name);
        let home = Home { files: files.clone(), file: file.to_string(), at };
        let mut known = held(&KNOWN);
        let known = known.get_or_insert_default();
        if let Some(there) = known.get(&name).and_then(Weak::upgrade) {
            if let From::Packed { homes, .. } = &there.from {
                let mut homes = held(homes);
                homes.retain(|h| !h.same_file(&home));
                homes.push(home);
            }
            return there;
        }
        known.retain(|_, leaf| leaf.strong_count() > 0);
        let (width, height) = how.size(whole);
        // As it is before it is halved.
        let laid = How { halved: 0, ..how }.size(whole);
        // A picture without transparency is there twice while it gets some, and one of cells while they are parted.
        let pixels = whole.0 as usize * whole.1 as usize;
        let work = (pixels * 7).max((pixels + laid.0 as usize * laid.1 as usize) * 4);
        let new = Arc::new(Leaf { width, height, from: From::Packed { homes: Mutex::new(vec![home]), how, work, laid: laid.0 as usize * laid.1 as usize * 4, whole: pixels * 4, pic: Mutex::default() } });
        known.insert(name, Arc::downgrade(&new));
        new
    }

    /// Bytes it takes unpacked.
    pub fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// What it counts for where some are unpacked in one go: that takes as long however small it is made after it.
    fn load(&self) -> usize {
        if let From::Packed { laid, .. } = &self.from { *laid } else { self.bytes() }
    }

    /// Bytes as it lies in its file, unpacked: how long it takes at least, for what may keep nobody waiting.
    pub fn whole(&self) -> usize {
        if let From::Packed { whole, .. } = &self.from { *whole } else { self.bytes() }
    }

    /// Whether unpacking it takes more memory than is spent on what nobody has asked for.
    pub fn too_large(&self) -> bool {
        matches!(&self.from, From::Packed { work, .. } if *work > AT_WORK)
    }

    fn now(&self) -> Option<Arc<Pic>> {
        match &self.from {
            From::There(pic) => Some(pic.clone()),
            From::Packed { pic, .. } => held(pic).upgrade(),
        }
    }
}

/// Unpacked, the ones used last at the end.
struct Shelf {
    most: usize,
    pics: Vec<Arc<Pic>>,
    /// Goes up whenever it is cleared: what was begun before that is not put there after it.
    cleared: u64,
}

/// What an engine keeps when nobody said how much.
const MOST: usize = 128 << 20;
/// What may be unpacked side by side, in bytes, and how much of a file in one go.
const AT_WORK: usize = 256 << 20;
const AT_ONCE: usize = 64 << 20;
static SHELF: Mutex<Shelf> = Mutex::new(Shelf { most: MOST, pics: Vec::new(), cleared: 0 });

impl Shelf {
    fn put(&mut self, pic: &Arc<Pic>) {
        self.pics.retain(|there| !Arc::ptr_eq(there, pic));
        self.pics.push(pic.clone());
        self.fit();
    }

    fn fit(&mut self) {
        let mut bytes: usize = self.pics.iter().map(|p| p.data.len()).sum();
        let mut gone = 0;
        while bytes > self.most && gone < self.pics.len() {
            bytes -= self.pics[gone].data.len();
            gone += 1;
        }
        self.pics.drain(..gone);
    }
}

/// How much stays unpacked from now on.
pub fn limit(bytes: usize) {
    let mut shelf = held(&SHELF);
    shelf.most = bytes;
    shelf.fit();
}

pub fn clear() {
    let mut shelf = held(&SHELF);
    shelf.pics.clear();
    shelf.cleared += 1;
    drop(shelf);
    let_go();
}

static UNPACKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many pictures this process has unpacked. For tests and measurements.
pub fn count() -> u64 {
    UNPACKED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Bytes unpacked and kept.
pub fn kept() -> usize {
    let shelf: usize = held(&SHELF).pics.iter().map(|p| p.data.len()).sum();
    let mut beside = held(&BESIDE);
    beside.settle();
    shelf + beside.made.iter().map(|p| p.data.len()).sum::<usize>()
}

/// These, unpacked. Those of a file that are not there are made side by side, a few at a time.
pub fn unpacked(leaves: &[Arc<Leaf>]) -> Result<Vec<Arc<Pic>>> {
    let cleared = held(&SHELF).cleared;
    made(leaves, cleared, &mut None)
}

/// What is unpacked for the card while nobody waits for it: one thread at a time, and what the last one made, until it is
/// asked for or let go of.
struct Beside {
    thread: Option<std::thread::JoinHandle<Result<Vec<Arc<Pic>>>>>,
    made: Vec<Arc<Pic>>,
}
static BESIDE: Mutex<Beside> = Mutex::new(Beside { thread: None, made: Vec::new() });

impl Beside {
    /// Takes what the thread made, if it has ended. An error of it, or None.
    fn settle(&mut self) -> Option<Error> {
        let thread = self.thread.take_if(|t| t.is_finished())?;
        match thread.join().unwrap_or_else(|_| Err(unreadable())) {
            Ok(pics) => self.made = pics,
            Err(e) => return Some(e),
        }
        None
    }
}

/// Those that such a thread has at work: whoever needs one of them waits for it, and for no other.
static AT_IT: (Mutex<Vec<usize>>, std::sync::Condvar) = (Mutex::new(Vec::new()), std::sync::Condvar::new());

struct AtIt(Vec<usize>);

impl AtIt {
    fn new(leaves: &[Arc<Leaf>]) -> AtIt {
        let these: Vec<usize> = leaves.iter().map(|l| Arc::as_ptr(l) as usize).collect();
        held(&AT_IT.0).extend(&these);
        AtIt(these)
    }

    /// Waits until none of these is at work.
    fn wait(leaves: &[Arc<Leaf>]) {
        let mut at = held(&AT_IT.0);
        while leaves.iter().any(|l| l.now().is_none() && at.contains(&(Arc::as_ptr(l) as usize))) {
            at = AT_IT.1.wait(at).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for AtIt {
    fn drop(&mut self) {
        let mut at = held(&AT_IT.0);
        for this in &self.0 {
            if let Some(k) = at.iter().position(|a| a == this) {
                at.swap_remove(k);
            }
        }
        AT_IT.1.notify_all();
    }
}

/// These, unpacked beside the caller and not kept: for the card, which then has them. None when `stop` ended the wait: a
/// large picture takes as long as it takes, and whoever asks for another one does not wait for it. These are made to their
/// end all the same, and are there when they are asked for again or drawn, until [`let_go`].
pub fn beside(leaves: &[Arc<Leaf>], stop: &dyn Fn() -> bool) -> Result<Option<Vec<Arc<Pic>>>> {
    let mut beside = held(&BESIDE);
    let mut begun = false;
    loop {
        // Of an earlier one it is told when that is asked for again.
        if let Some(e) = beside.settle().filter(|_| begun) {
            return Err(e);
        }
        if beside.thread.is_none() {
            let there: Option<Vec<Arc<Pic>>> = leaves.iter().map(|l| l.now()).collect();
            if there.is_some() || begun {
                beside.made.clear();
                return there.map(Some).ok_or_else(unreadable);
            }
            // What was made before stays until then: some of these may be among it.
            let (these, at_it) = (leaves.to_vec(), AtIt::new(leaves));
            let work = move || {
                let made = made_by(&these, None, &mut None);
                // Only now: whoever waited for them finds them.
                drop(at_it);
                made
            };
            match std::thread::Builder::new().name("tomada-scene-pictures".into()).spawn(work) {
                Ok(thread) => (beside.thread, begun) = (Some(thread), true),
                Err(_) => return made_by(leaves, None, &mut None).map(Some),
            }
        }
        if stop() {
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Nobody will ask for what was made beside, as the film plays, is another one, or has all its scenes on the card. What is
/// at work is made to its end and goes then: so nobody waits for that either, and who needs one makes it.
pub fn let_go() {
    *held(&BESIDE) = Beside { thread: None, made: Vec::new() };
    held(&AT_IT.0).clear();
    AT_IT.1.notify_all();
}

/// How many drawings wait for pictures: what is unpacked ahead stands back until there is none.
static WAITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// For as long as this is there, a drawing needs pictures now.
pub struct Now(());

pub fn now() -> Now {
    WAITING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Now(())
}

impl Drop for Now {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn unreadable() -> Error {
    Error::new(Code::Corrupt, "a picture of a 3D scene cannot be read: import its model or picture again")
}

/// `open`: the file read last, as more of it may be wanted next.
fn made(leaves: &[Arc<Leaf>], cleared: u64, open: &mut Option<(Home, Arc<Vec<u8>>)>) -> Result<Vec<Arc<Pic>>> {
    made_by(leaves, Some(cleared), open)
}

/// [`made`], or without `cleared` for the card alone: then they don't go on the shelf, and are made beside those of others.
/// So no more than two lots are at work at once, each within [`AT_WORK`] but for a single picture that somebody needs.
fn made_by(leaves: &[Arc<Leaf>], cleared: Option<u64>, open: &mut Option<(Home, Arc<Vec<u8>>)>) -> Result<Vec<Arc<Pic>>> {
    // Some of one file at a time, so that a picture that is needed waits for no more than those being made ahead.
    static OPENING: Mutex<()> = Mutex::new(());
    let mut out: Vec<Option<Arc<Pic>>> = leaves.iter().map(|s| s.now()).collect();
    while let Some(first) = out.iter().position(Option::is_none) {
        let _alone = cleared.map(|_| {
            AtIt::wait(leaves);
            held(&OPENING)
        });
        // Made meanwhile, some of them perhaps.
        for (o, leaf) in out.iter_mut().zip(leaves).filter(|(o, _)| o.is_none()) {
            *o = leaf.now();
        }
        if out[first].is_some() {
            continue;
        }
        let homes = |i: usize| match &leaves[i].from {
            From::Packed { homes, .. } => held(homes).clone(),
            From::There(_) => Vec::new(),
        };
        let mut wrong = unreadable();
        let mut found = None;
        for home in homes(first).into_iter().rev() {
            let there = open.as_ref().filter(|(h, _)| h.same_file(&home)).map(|(_, bytes)| Ok(bytes.clone()));
            match there.unwrap_or_else(|| (home.files.read)(&home.file)) {
                Ok(bytes) => {
                    found = Some((home, bytes));
                    break;
                }
                Err(e) => wrong = e,
            }
        }
        let (home, bytes) = found.ok_or(wrong)?;
        // The first and those that are in the same file, each once, for as long as they are not many.
        let mut some: Vec<(usize, Range<usize>, How, usize)> = Vec::new();
        let mut room = AT_ONCE;
        for i in (first..leaves.len()).filter(|i| out[*i].is_none()) {
            let From::Packed { how, work, .. } = &leaves[i].from else { continue };
            if some.iter().any(|(s, ..)| Arc::ptr_eq(&leaves[*s], &leaves[i])) {
                continue;
            }
            let Some(here) = homes(i).into_iter().find(|h| h.same_file(&home)) else { continue };
            if !some.is_empty() && leaves[i].load() > room {
                break;
            }
            room = room.saturating_sub(leaves[i].load());
            some.push((i, here.at, *how, *work));
        }
        let largest = some.iter().map(|(.., work)| *work).max().unwrap_or(1).max(1);
        let threads = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).min(4).min(some.len()).min(AT_WORK / largest).max(1);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || -> Vec<(usize, Option<Arc<Pic>>)> {
            let mut made = Vec::new();
            while let Some((i, at, how, _)) = some.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                made.push((*i, bytes.get(at.clone()).and_then(|b| how.unpacked(b)).map(Arc::new)));
            }
            made
        };
        let pics: Vec<_> = std::thread::scope(|scope| {
            // Without a thread this one does it all.
            let others: Vec<_> = (1..threads).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok()).collect();
            work().into_iter().chain(others.into_iter().flat_map(|t| t.join().unwrap_or_default())).collect()
        });
        UNPACKED.fetch_add(pics.len() as u64, std::sync::atomic::Ordering::Relaxed);
        for (i, pic) in pics {
            let leaf = &leaves[i];
            let pic = pic.filter(|p| (p.width, p.height) == (leaf.width, leaf.height)).ok_or_else(unreadable)?;
            if let From::Packed { pic: kept, .. } = &leaf.from {
                let mut kept = held(kept);
                // Made twice at once, it is the one that was there first.
                out[i] = Some(kept.upgrade().unwrap_or_else(|| {
                    *kept = Arc::downgrade(&pic);
                    pic
                }));
            }
        }
        // One whose thread fell over.
        if out[first].is_none() {
            return Err(unreadable());
        }
        *open = Some((home, bytes));
    }
    let out: Vec<Arc<Pic>> = out.into_iter().flatten().collect();
    let mut shelf = held(&SHELF);
    if Some(shelf.cleared) == cleared {
        for (leaf, pic) in leaves.iter().zip(&out) {
            if matches!(leaf.from, From::Packed { .. }) {
                shelf.put(pic);
            }
        }
    }
    Ok(out)
}

/// A few at a time, each lot on the shelf before the next is begun: what lay there goes meanwhile, and both are never
/// there in full.
fn some_by_some(mut leaves: &[Arc<Leaf>], cleared: u64) -> Result<()> {
    let mut open = None;
    while !leaves.is_empty() {
        while WAITING.load(std::sync::atomic::Ordering::SeqCst) > 0 && held(&SHELF).cleared == cleared {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if held(&SHELF).cleared != cleared {
            return Ok(());
        }
        let mut bytes = 0;
        let count = leaves.iter().take_while(|l| { bytes += l.load(); bytes <= AT_ONCE }).count().max(1);
        made(&leaves[..count], cleared, &mut open)?;
        leaves = &leaves[count..];
    }
    Ok(())
}

/// Unpack these on a thread of their own, for a scene that comes soon. Whether that needs no more asking: it began, or
/// they are there, or they are more than stay. False while others are being unpacked so.
pub fn ahead(leaves: Vec<Arc<Leaf>>) -> bool {
    static AT_IT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    let (most, cleared) = {
        let shelf = held(&SHELF);
        (shelf.most, shelf.cleared)
    };
    if leaves.iter().map(|s| s.bytes()).sum::<usize>() > most || leaves.iter().all(|s| s.now().is_some()) {
        return true;
    }
    if AT_IT.swap(true, SeqCst) {
        return false;
    }
    let begun = std::thread::Builder::new().name("tomada-scene-pictures".into()).spawn(move || {
        // What is wrong with one is said where it is drawn.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| some_by_some(&leaves, cleared)));
        AT_IT.store(false, SeqCst);
    });
    if begun.is_err() {
        AT_IT.store(false, SeqCst);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Arc<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        let pixels: Vec<u8> = (0..width * height).flat_map(|i| [(i % width) as u8, (i / width) as u8, 90]).collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        Arc::new(out)
    }

    fn one(name: &str, bytes: &Arc<Vec<u8>>, kind: Kind) -> Arc<Leaf> {
        halved(name, bytes, How { kind, halved: 0 })
    }

    fn halved(name: &str, bytes: &Arc<Vec<u8>>, how: How) -> Arc<Leaf> {
        use sha2::{Digest, Sha256};
        let there = bytes.clone();
        let files = Arc::new(Files { whose: name.into(), read: Box::new(move |_| Ok(there.clone())) });
        Leaf::packed(&files, "f", Sha256::digest(&bytes[..]).into(), 0..bytes.len(), how, glb::measured(bytes).unwrap())
    }

    /// What a picture is said to be before it is unpacked is what it then is, for the room of a scene and the card.
    #[test]
    fn a_picture_is_as_large_as_was_said_before_it_was_unpacked() {
        for (width, height) in [(1, 1), (61, 34), (640, 366), (2050, 3), (4099, 5), (8192, 2)] {
            let bytes = picture(width, height);
            for (kind, times) in [Kind::Model, Kind::Alone, Kind::Cells(1, 1), Kind::Cells(10, 2), Kind::Cells(7, 3), Kind::Cells(100, 100)].into_iter().flat_map(|kind| [0, 1, 3].map(|times| (kind, times))) {
                let how = How { kind, halved: times };
                let leaf = halved("sizes", &bytes, how);
                let pic = unpacked(&[leaf.clone()]).unwrap().remove(0);
                assert_eq!((pic.width, pic.height, pic.data.len()), (leaf.width, leaf.height, leaf.bytes()), "{width}x{height} {how:?}");
                assert_eq!(how.size((width, height)), (leaf.width, leaf.height));
            }
        }
        // So it is at another size, and whole and as cells: two on the card.
        let bytes = picture(640, 366);
        let (whole, cells) = (one("sizes", &bytes, Kind::Alone), one("sizes", &bytes, Kind::Cells(10, 2)));
        let small = halved("sizes", &bytes, How { kind: Kind::Alone, halved: 1 });
        assert!(!Arc::ptr_eq(&whole, &small) && small.width == 320);
        assert!(!Arc::ptr_eq(&whole, &cells) && Arc::ptr_eq(&cells, &one("another project", &bytes, Kind::Cells(10, 2))));
    }

    /// One that is unpacked for nobody holds up whoever needs it, until it is there, and nobody else.
    #[test]
    fn only_who_needs_a_picture_waits_for_it() {
        use sha2::Digest;
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let how = How { kind: Kind::Alone, halved: 0 };
        let (bytes, reads) = (picture(41, 23), Arc::new(AtomicUsize::new(0)));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (there, counted, wait) = (bytes.clone(), reads.clone(), Mutex::new(wait));
        let read = move |_: &str| {
            counted.fetch_add(1, SeqCst);
            held(&wait).recv().unwrap();
            Ok(there.clone())
        };
        let files = Arc::new(Files { whose: "slow".into(), read: Box::new(read) });
        let slow = Leaf::packed(&files, "f", sha2::Sha256::digest(bytes.as_slice()).into(), 0..bytes.len(), how, (41, 23));
        // Given up as soon as it is at work.
        assert!(beside(&[slow.clone()], &|| reads.load(SeqCst) > 0).unwrap().is_none());
        // Another is unpacked although that one never gets on.
        assert_eq!(unpacked(&[one("quick", &picture(19, 11), Kind::Alone)]).unwrap().len(), 1);
        // Who needs that one waits, and has it without reading it again.
        let needs = std::thread::spawn({
            let slow = slow.clone();
            move || unpacked(&[slow]).unwrap().remove(0)
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!needs.is_finished());
        go.send(()).unwrap();
        // For the case that another test let go of it meanwhile.
        go.send(()).unwrap();
        assert_eq!(needs.join().unwrap().width, 41);
        // Let go of, it is waited for by nobody: who needs it reads it.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let first = Arc::new(AtomicUsize::new(0));
        let (there, counted, wait) = (bytes.clone(), first.clone(), Mutex::new(wait));
        let read = move |_: &str| {
            if counted.fetch_add(1, SeqCst) == 0 {
                held(&wait).recv().unwrap();
            }
            Ok(there.clone())
        };
        let files = Arc::new(Files { whose: "gone".into(), read: Box::new(read) });
        let gone = Leaf::packed(&files, "f", [8; 32], 0..bytes.len(), how, (41, 23));
        assert!(beside(&[gone.clone()], &|| first.load(SeqCst) > 0).unwrap().is_none());
        let_go();
        assert_eq!(unpacked(&[gone]).unwrap()[0].width, 41);
        go.send(()).unwrap();
        // One that cannot be read is an error for whoever asks for it, also after it was given up once.
        let broken = Arc::new(bytes[..bytes.len() / 2].to_vec());
        let files = Arc::new(Files { whose: "broken".into(), read: Box::new(move |_| Ok(broken.clone())) });
        let bad = Leaf::packed(&files, "f", [7; 32], 0..bytes.len(), how, (41, 23));
        assert!(beside(&[bad.clone()], &|| true).unwrap().is_none());
        assert!(beside(&[bad.clone()], &|| false).is_err() && unpacked(&[bad]).is_err());
        // And the next is not taken for it.
        assert_eq!(beside(&[one("next", &picture(23, 29), Kind::Alone)], &|| false).unwrap().unwrap().len(), 1);
    }

    /// What was begun before a rest and is done after it is not kept.
    #[test]
    fn a_rest_is_not_undone_by_what_was_begun_before_it() {
        let leaf = one("rest", &picture(33, 21), Kind::Alone);
        let begun = held(&SHELF).cleared;
        clear();
        assert_eq!(made(&[leaf.clone()], begun, &mut None).unwrap().len(), 1);
        assert!(leaf.now().is_none());
    }
}
