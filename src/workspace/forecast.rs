//! About how long an export takes, said before anybody waits for it: from a few of its own frames.
//! A guess, so it is lenient, and where there is none the export just begins.

use std::time::{Duration, Instant};

use super::*;
use crate::paths::Pending;
use crate::solid::draw::LOOKS;

/// What an export asked for by a tool may take when nothing else was agreed.
pub(super) const MINUTES: u32 = 10;
/// So many times as long as agreed it has to be before it is refused.
const LENIENT: f64 = 1.5;
/// With so few frames to draw nobody waits long: without a graphics card, and with one.
const FEW: (usize, usize) = (30, 900);
/// Kinds of frames that are tried, only the costliest of a range up to so short, and how long trying goes on.
const KINDS: usize = 3;
const SHORT: usize = 300;
const PATIENCE: Duration = Duration::from_secs(10);
/// Neighbouring frames that are drawn of each.
const TRIED: usize = 3;
/// Of a run that is drawn as the export draws it: at most so many frames, for so long once it is on its way,
/// which it is after so many. By then what was read ahead at the beginning is used up.
const RUN: usize = 60;
const SPELL: f64 = 0.2;
const SETTLED: usize = FRAMES_AHEAD + 1;
/// With a graphics card no more kinds of frames are tried after that, when there was one of each sort.
const HASTE: Duration = Duration::from_millis(1500);
/// So many seconds of the sound are mixed to know how long all of it takes.
const HEARD: i64 = 10;
/// A computer has other things to do as well. For a time that is told, rather too much than too little.
const BESIDE: f64 = 1.2;
/// The draft that is named as the other way.
const DRAFT: f64 = 0.33;

/// One frame of a range, before anything is drawn.
pub(super) struct Due {
    /// Not in the cache, not a source frame as it is, not the one before it again.
    pub drawn: bool,
    /// The clips and the layers it shows.
    pub like: (Vec<usize>, Vec<usize>),
    /// The 3D scenes that are not as in the frame before. One that rests is not drawn again.
    pub scenes: usize,
    /// Whether one of its scenes has a video on it, which is read as well.
    pub filmed: bool,
}

/// How much there is to draw.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Work {
    frames: usize,
    scenes: usize,
}

/// The frames that show the same clips and layers.
struct Kind {
    film: Work,
    /// A draft takes nothing from the cache.
    draft: Work,
    filmed: bool,
    /// Its longest run: the first frame, and how many.
    run: (usize, usize),
}

/// Seconds that a frame of a kind takes without its 3D scenes, and one look at one of those: in a draft, all looks.
/// Without a look, a frame with all that is in it: see [`Workspace::run`].
struct Tried {
    kind: usize,
    base: f64,
    look: Option<f64>,
}

/// What an export takes beside drawing: seconds of its encoder for a frame, those to begin with a clip, those that
/// are more for the first, and those of all its sound.
#[derive(Clone, Copy, Default, Debug)]
struct Besides {
    encode: f64,
    begin: f64,
    once: f64,
    sound: f64,
}

/// The file an export makes.
pub(super) struct Made<'a> {
    /// Where the trial of it is written: not that of the export itself, which finds its place empty.
    pub pending: &'a Pending,
    pub format: Format,
    pub samples: (i64, i64),
}

struct Forecast {
    /// Of the film as asked for, and of a draft when it is too long.
    seconds: f64,
    /// The least it may be, by which it is refused or not.
    least: f64,
    draft: Option<f64>,
    software: bool,
}

/// The kinds of frames there are, the costliest in all first.
fn kinds(plan: &[Due], cost: fn(&Kind) -> Work) -> Vec<Kind> {
    let mut found: HashMap<&(Vec<usize>, Vec<usize>), Kind> = HashMap::new();
    let mut from = 0;
    while from < plan.len() {
        // Neighbours from the cache belong to a run: to find out how long one takes they are drawn as well.
        let run = plan[from..].iter().take_while(|d| d.like == plan[from].like).count();
        let k = found.entry(&plan[from].like).or_insert(Kind { film: Work::default(), draft: Work::default(), filmed: plan[from].filmed, run: (from, 0) });
        for d in &plan[from..from + run] {
            k.draft = Work { frames: k.draft.frames + 1, scenes: k.draft.scenes + d.scenes };
            if d.drawn {
                k.film = Work { frames: k.film.frames + 1, scenes: k.film.scenes + d.scenes };
            }
        }
        if run > k.run.1 {
            k.run = (from, run);
        }
        from += run;
    }
    let mut kinds: Vec<Kind> = found.into_values().collect();
    // A look counts for about as much as all the rest of a frame.
    kinds.sort_by_key(|k| (std::cmp::Reverse(cost(k).frames + LOOKS * cost(k).scenes), k.run.0));
    kinds
}

/// Frames without a 3D scene say nothing of those with one, nor these of those with a video on it.
fn sort(k: &Kind, cost: fn(&Kind) -> Work) -> (bool, bool) {
    (cost(k).scenes > 0, k.filmed)
}

/// Which are tried: the costliest of each sort, and then the others by what they cost.
fn chosen(kinds: &[Kind], cost: fn(&Kind) -> Work) -> Vec<usize> {
    // A run that is too short says nothing of how long a frame takes.
    let some: Vec<usize> = (0..kinds.len()).filter(|i| kinds[*i].run.1 >= TRIED && cost(&kinds[*i]).frames > 0).collect();
    let mut sorts = HashSet::new();
    let (first, rest): (Vec<_>, Vec<_>) = some.into_iter().partition(|i| sorts.insert(sort(&kinds[*i], cost)));
    [first, rest].concat()
}

/// Seconds for drawing all of them. `likely`: one that was not tried counts as the mean of those that were, or else
/// as the quickest, which is the least it may be. `looks`: how many of what was tried a scene takes.
fn total(kinds: &[Kind], tried: &[Tried], cost: fn(&Kind) -> Work, looks: f64, likely: bool) -> f64 {
    let of = |all: Vec<f64>| match all.len() {
        0 => 0.0,
        n if likely => all.iter().sum::<f64>() / n as f64,
        _ => all.into_iter().fold(f64::MAX, f64::min),
    };
    // A time that has the scenes in it is that of its own sort, and no other.
    let within = tried.iter().any(|t| t.look.is_none() && cost(&kinds[t.kind]).scenes > 0);
    let base = |k: &Kind| {
        // Where only the costliest was tried, nothing is known of the others.
        if tried.len() < 2 && !likely {
            return 0.0;
        }
        let near: Vec<f64> = tried.iter().filter(|t| !within || sort(&kinds[t.kind], cost) == sort(k, cost)).map(|t| t.base).collect();
        of(if near.is_empty() { tried.iter().map(|t| t.base).collect() } else { near })
    };
    let look = of(tried.iter().filter_map(|t| t.look).collect());
    let one = |(i, k): (usize, &Kind)| {
        let own = tried.iter().find(|t| t.kind == i);
        let work = cost(k);
        work.frames as f64 * own.map_or_else(|| base(k), |t| t.base) + work.scenes as f64 * looks * own.map_or(look, |t| t.look.unwrap_or(0.0))
    };
    kinds.iter().enumerate().map(one).sum()
}

/// Seconds of a frame and those before the first, of a run that was ready then, from its beginning.
fn paced(ready: &[f64]) -> Option<(f64, f64)> {
    let (first, last) = (*ready.first()?, ready.len() - 1);
    // Of only one the next was drawn before it was handed over.
    let from = if last > SETTLED { SETTLED } else { 0 };
    let each = if last == 0 { first / 2.0 } else { (ready[last] - ready[from]) / (last - from) as f64 };
    Some((each, (first - each).max(0.0)))
}

/// What a few neighbouring frames say of any one like them: its seconds without 3D scenes, and those of a look.
/// `ready`: when each was, from the beginning; the one after the last of these was drawn by then too, if there is one.
/// `looks`: how long one took at each scene, in the order they were drawn, each `two` times in the time of its frame.
/// `anew`: how many scenes each frame draws.
///
/// While one frame is on the card the next is prepared, so a frame takes what lies between the first two being
/// ready: all that the third needs, and the second's rest. What only a first frame takes is left out: starting
/// decoders, and layers that rest.
fn reckoned(ready: &[f64], looks: &[f64], anew: &[usize], two: f64) -> Option<(f64, Option<f64>)> {
    let last = anew[ready.len().min(anew.len() - 1)];
    let own = &looks[looks.len().saturating_sub(last)..];
    // A computer has slow moments: of the frames that drew a scene anew the middle one counts, of two the quicker.
    // The first drew those that rest as well, which are not what the moving ones take: then it is left out.
    let (mut rest, mut each) = (looks, Vec::new());
    for (i, n) in anew.iter().enumerate().take(ready.len() + 1).rev().filter(|(_, n)| **n > 0) {
        if i > 0 || rest.len() == *n && *n == last {
            let (before, these) = rest.split_at(rest.len().saturating_sub(*n));
            each.push(these.iter().sum::<f64>() / these.len().max(1) as f64);
            rest = before;
        }
    }
    each.sort_by(f64::total_cmp);
    let look = each.get(each.len().saturating_sub(1) / 2).copied().or_else(|| looks.iter().copied().reduce(f64::min));
    let base = match ready {
        [] => return None,
        // The next was drawn before the first was handed over.
        [a] => (a - two * looks.iter().sum::<f64>()) / 2.0,
        [a, b, ..] => b - a - two * own.iter().sum::<f64>(),
    };
    Some((base.max(0.0), look))
}

/// As people say it.
fn spoken(seconds: f64) -> String {
    let minutes = (seconds / 60.0).ceil().max(1.0) as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// `1 minute`, `2 minutes`.
fn many(minutes: u32) -> String {
    format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
}

/// Said of an export that took clearly longer than it was given. `too_low`: an estimate said that
/// it would not.
pub(super) fn overrun(seconds: f64, minutes: u32, too_low: bool) -> Option<String> {
    let given = minutes as f64 * 60.0;
    let why = if too_low { ": the estimate before it was too low" } else { "" };
    (seconds > given * 1.2).then(|| format!("this export took {}, longer than the {} it was given{why}", spoken(seconds), many(minutes)))
}

/// Minutes to ask for: with room, so that the next estimate, a little different, is not refused.
fn room(seconds: f64) -> u64 {
    ((seconds / 60.0 * 1.25 / 10.0).ceil() as u64).max(1) * 10
}

/// `None`: it is begun. Otherwise why not, or with `false` what is said of it when it is done.
fn verdict(f: &Forecast, minutes: u32) -> Option<(bool, String)> {
    let given = minutes as f64 * 60.0;
    if f.least <= given {
        return None;
    }
    let about = spoken(f.seconds);
    if f.least <= given * LENIENT {
        return Some((false, format!("this export was expected to take about {about}, more than the {} it was given", many(minutes))));
    }
    let here = if f.software { ", which draws without a graphics card" } else { "" };
    let mut said = format!("this export would take about {about} on this computer{here}, going by a few of its frames, and it was given {}. Nothing was drawn. Tell the person how long it takes, and when they want that call again with minutes: {}", many(minutes), room(f.seconds));
    if let Some(draft) = f.draft.filter(|d| *d < f.seconds * 0.7) {
        said += &format!(". Or offer a smaller draft: with scale: {DRAFT} it takes about {}", spoken(draft));
        if draft > given {
            said += &format!(", which is long as well: with minutes: {}", room(draft));
        }
    }
    Some((true, said))
}

impl Workspace {
    /// Refuses an export that clearly takes longer than `minutes`. What it gives is said with the finished one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn agreed(&mut self, minutes: u32, conn: &Connection, state: &State, library: &Library, range: (i64, i64), clean: bool, scale: Option<f64>, made: &Made) -> Result<(bool, Option<String>)> {
        // What is drawn to find out is not progress of the export.
        self.job.stage(0.0, 0.0);
        let found = self.forecast(conn, state, library, range, clean, scale, made, minutes as f64 * 60.0 * LENIENT);
        self.job.check()?;
        let estimated = found.is_some();
        match found.and_then(|f| verdict(&f, minutes)) {
            Some((true, said)) => Err(Error::new(Code::InvalidRequest, said)),
            said => Ok((estimated, said.map(|(_, said)| said))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn forecast(&mut self, conn: &Connection, state: &State, library: &Library, (first, end): (i64, i64), clean: bool, scale: Option<f64>, made: &Made, most: f64) -> Option<Forecast> {
        let mut told = Told { plan: Some(Vec::new()), ..Default::default() };
        let planned = self.frames_held(conn, state, library, first, end, clean, false, None, &mut told, |_, _| Ok(()));
        if let Some(cache) = self.cache.as_mut() {
            cache.release();
        }
        planned.ok()?;
        let (plan, [film, small]) = (told.plan?, told.long);
        let cost: fn(&Kind) -> Work = if scale.is_some() { |k| k.draft } else { |k| k.film };
        let kinds = kinds(&plan, cost);
        let due: usize = kinds.iter().map(|k| cost(k).frames).sum();
        if due <= FEW.0 {
            return None;
        }
        let software = self.renderer().ok()?.adapter().software;
        if !software && due <= FEW.1 {
            return None;
        }
        let sound = self.sound_of(state, library, made)?;
        // How many clips are begun with, each once.
        let clips = plan.iter().filter(|d| d.drawn || scale.is_some()).flat_map(|d| &d.like.0).collect::<HashSet<_>>().len();
        // Enough of them to know, or `None`.
        let try_all = |ws: &mut Self, way: Coarse, cost: fn(&Kind) -> Work, these: &[usize], part: usize| -> Option<(Vec<Tried>, Besides)> {
            let (begun, mut tried, mut begin) = (Instant::now(), Vec::new(), Vec::new());
            let long = if matches!(way, Coarse::Sample(_)) { &small } else { &film };
            let mut encoder = None;
            let sorts = these.iter().map(|i| sort(&kinds[*i], cost)).collect::<HashSet<_>>().len();
            let mut try_one = |i: usize| -> Option<bool> {
                if !tried.is_empty() && begun.elapsed() > if software || tried.len() < sorts { PATIENCE } else { HASTE } {
                    return Some(false);
                }
                // Where a scene takes seconds, two of its looks have to do.
                if software && cost(&kinds[i]).scenes > 0 {
                    tried.push(ws.tried(conn, state, library, first, &plan, (i, &kinds[i]), part, way, long)?);
                    return Some(true);
                }
                if encoder.is_none() {
                    encoder = Some(ws.encoder(state, way, made)?);
                }
                let (each, before) = ws.run(conn, state, library, first, &kinds[i], part, way, long, &encoder.as_ref()?.hand)?;
                tried.push(Tried { kind: i, base: each, look: None });
                begin.push(before);
                Some(true)
            };
            let went = these.iter().map(|i| try_one(*i)).find(|on| *on != Some(true)).unwrap_or(Some(false));
            // Ended in any case: a file that is still written to does not go.
            let encode = encoder.map_or(Some(0.0), |e| e.pace().ok());
            let encode = went.and(encode)?;
            // The first of them also sets up what is needed once.
            let least = begin.iter().copied().reduce(f64::min).unwrap_or(0.0);
            let besides = Besides { encode, begin: least, once: begin.iter().copied().fold(least, f64::max) - least, sound };
            if timing::on() {
                for t in &tried {
                    eprintln!("[tomada] estimate, {way:?}: of {:?} {:.4} s a frame, and {:.4} s a look", cost(&kinds[t.kind]), t.base, t.look.unwrap_or(0.0));
                }
                eprintln!("[tomada] estimate, {way:?}: {} kinds, {} tried, {clips} clips, {besides:.4?}, {:.1} s", kinds.len(), tried.len(), begun.elapsed().as_secs_f64());
            }
            (!tried.is_empty()).then_some((tried, besides))
        };
        // Every frame goes to the encoder, which works while the next are drawn: the slower of the two counts.
        let whole = |tried: &[Tried], b: Besides, cost: fn(&Kind) -> Work, looks: f64, likely: bool| total(&kinds, tried, cost, looks, likely).max(b.encode * plan.len() as f64) + b.begin * clips as f64 + b.once + b.sound;
        let some = |cost: fn(&Kind) -> Work| -> Vec<usize> { chosen(&kinds, cost).into_iter().take(if due <= SHORT { 1 } else { KINDS }).collect() };
        let (way, looks) = scale.map_or((Coarse::Taste, LOOKS as f64), |s| (Coarse::Sample(s), 1.0));
        let (mut tried, besides) = try_all(self, way, cost, &some(cost), 2)?;
        let seconds = whole(&tried, besides, cost, looks, true) * BESIDE;
        if timing::on() {
            eprintln!("[tomada] estimate: {seconds:.1} s");
        }
        if seconds <= most {
            return Some(Forecast { seconds, least: whole(&tried, besides, cost, looks, false), draft: None, software });
        }
        // How long a draft takes only its own frames tell: shadows and shapes cost the same at any size.
        let draft = if scale.is_none() { try_all(self, Coarse::Sample(DRAFT), |k| k.draft, &some(|k| k.draft), 2) } else { None };
        let draft = draft.map(|(t, b)| whole(&t, b, |k| k.draft, 1.0, true) * BESIDE);
        // One place may have an effect at its height. Before it is refused for that, another is looked at.
        let costliest = tried[0].kind;
        if kinds[costliest].run.1 >= 4 * TRIED {
            let (other, _) = try_all(self, way, cost, &[costliest], 4)?;
            tried[0].base = tried[0].base.min(other[0].base);
            tried[0].look = [tried[0].look, other[0].look].into_iter().flatten().reduce(f64::min);
        }
        Some(Forecast { seconds, least: whole(&tried, besides, cost, looks, false), draft, software })
    }

    /// About how long all the sound takes, going by some of it from the middle, which is then the file beside.
    fn sound_of(&mut self, state: &State, library: &Library, made: &Made) -> Option<f64> {
        let (tl, (first, end)) = (timeline::of(state).ok()?, made.samples);
        let some = (end - first).min(HEARD * tl.audio_rate as i64);
        let from = first + (end - first - some) / 2;
        let begun = Instant::now();
        let mut sound = SoundFile::new(made.pending.side(), some as usize, None).ok()?;
        self.mix_through(tl, library, from, from + some, None, 1.0, true, |pcm| sound.write(pcm)).ok()?;
        sound.finish().ok()?;
        self.job.stage(0.0, 0.0);
        Some(begun.elapsed().as_secs_f64() * (end - first) as f64 / some.max(1) as f64)
    }

    /// The export's encoder, on its way to a file that goes again.
    fn encoder(&self, state: &State, way: Coarse, made: &Made) -> Option<Handing> {
        let tl = timeline::of(state).ok()?;
        let (width, height) = drafted(state.canvas, if let Coarse::Sample(s) = way { Some(s) } else { None });
        let encoder = Encoder::start(made.pending.tmp(), made.format, width, height, tl.frame_rate, made.pending.side(), tl.audio_rate).ok()?;
        Handing::new(encoder, false).ok()
    }

    /// Frames of its longest run just as the export draws them, with the encoder at work beside: how long each takes,
    /// and what comes before the first. `part` as in [`Workspace::tried`].
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, of: &Kind, part: usize, way: Coarse, long: &HashSet<String>, hand: &Hand) -> Option<(f64, f64)> {
        let count = of.run.1.min(RUN);
        let at = first + (of.run.0 + (of.run.1 - count) / part) as i64;
        let scale = if let Coarse::Sample(s) = way { Some(s) } else { None };
        (self.view, self.coarse, self.long) = (scale.map(|_| drafted(state.canvas, scale)), scale.map(Coarse::Draft), Some(long.clone()));
        let (begun, mut ready, mut enough) = (Instant::now(), Vec::new(), false);
        let drawn = self.frames(conn, state, library, at, at + count as i64, true, |_, pixels| {
            hand.send(packed(pixels, scale.is_some())).map_err(|_| Error::new(Code::Render, "the encoder stopped taking frames"))?;
            let now = begun.elapsed().as_secs_f64();
            ready.push(now);
            enough = match ready.len() {
                // So slow that what a beginning takes hardly counts.
                1 => begun.elapsed() > 2 * PATIENCE,
                n if n > SETTLED + 1 => now - ready[SETTLED] > SPELL,
                n => n >= TRIED && now - ready[0] > 2.0 * SPELL,
            };
            if enough { Err(Error::new(Code::Cancelled, "these are enough to know")) } else { Ok(()) }
        });
        (self.view, self.coarse, self.long) = (None, None, None);
        if !enough {
            drawn.ok()?;
        }
        paced(&ready)
    }

    /// Three neighbours from its longest run: from the middle with `part` 2, a quarter into it with 4.
    /// `long`: the files whose colours the card makes in the export, and so here.
    #[allow(clippy::too_many_arguments)]
    fn tried(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, plan: &[Due], (kind, of): (usize, &Kind), part: usize, way: Coarse, long: &HashSet<String>) -> Option<Tried> {
        let from = of.run.0 + (of.run.1 - TRIED) / part;
        self.renderer().ok()?.tasted();
        self.coarse = Some(way);
        // Made smaller as a draft is, which takes its time as well.
        let part = |side: u32, s: f64| ((side as f64 * s).round() as u32).max(2);
        self.view = if let Coarse::Sample(s) = way { Some((part(state.canvas.width, s), part(state.canvas.height, s))) } else { None };
        self.long = Some(long.clone());
        let (begun, at) = (Instant::now(), first + from as i64);
        let (mut ready, mut slow) = (Vec::new(), false);
        let drawn = self.frames(conn, state, library, at, at + TRIED as i64, true, |_, _| {
            ready.push(begun.elapsed().as_secs_f64());
            // So slow that what a beginning takes hardly counts.
            slow = ready.len() == 1 && begun.elapsed() > 2 * PATIENCE;
            if slow { Err(Error::new(Code::Cancelled, "one frame is enough to know")) } else { Ok(()) }
        });
        (self.view, self.coarse, self.long) = (None, None, None);
        if !slow {
            drawn.ok()?;
        }
        let looks = self.renderer().ok()?.tasted();
        let anew: Vec<usize> = plan[from..from + TRIED].iter().map(|d| d.scenes).collect();
        let (base, look) = reckoned(&ready, &looks, &anew, way.times())?;
        Some(Tried { kind, base, look })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(drawn: bool, layers: &[usize], scenes: usize) -> Due {
        Due { drawn, like: (vec![0], layers.to_vec()), scenes, filmed: false }
    }

    #[test]
    fn the_costly_frames_are_tried_and_the_others_reckoned() {
        // 100 plain frames; a scene that turns for 10, rests for 60 that are in the cache and turns for 30; 5 with two scenes.
        let plan: Vec<Due> = (0..205).map(|i| match i {
            0..100 => due(true, &[], 0),
            100..110 => due(true, &[1], 1),
            110..170 => due(false, &[1], 0),
            170..200 => due(true, &[1], 1),
            _ => due(true, &[1, 2], 2),
        }).collect();
        let film: fn(&Kind) -> Work = |k| k.film;
        let kinds = kinds(&plan, film);
        let work = |frames, scenes| Work { frames, scenes };
        assert_eq!(kinds.iter().map(|k| (k.film, k.draft, k.run)).collect::<Vec<_>>(), [(work(40, 40), work(100, 40), (100, 100)), (work(5, 10), work(5, 10), (200, 5)), (work(100, 0), work(100, 0), (0, 100))]);
        // Two were tried: the rest of a frame takes a second or two, a look half a second.
        let tried = [Tried { kind: 0, base: 2.0, look: Some(0.5) }, Tried { kind: 2, base: 1.0, look: None }];
        assert_eq!(total(&kinds, &tried, film, 32.0, false), 40.0 * 2.0 + 40.0 * 16.0 + 5.0 * 1.0 + 10.0 * 16.0 + 100.0 * 1.0);
        // With one tried the others are not taken for as costly.
        assert_eq!(total(&kinds, &tried[..1], film, 32.0, false), 40.0 * 2.0 + 40.0 * 16.0 + 10.0 * 16.0);
        // The time that is told takes them for the mean of the others, here a second and a half.
        assert_eq!(total(&kinds, &tried, film, 32.0, true), 40.0 * 2.0 + 40.0 * 16.0 + 5.0 * 1.5 + 10.0 * 16.0 + 100.0 * 1.0);
        // A draft draws those in the cache as well, with cheaper looks.
        assert_eq!(total(&kinds, &tried, |k| k.draft, 2.0, false), 100.0 * 2.0 + 40.0 * 1.0 + 5.0 * 1.0 + 10.0 * 1.0 + 100.0 * 1.0);
    }

    #[test]
    fn a_frame_takes_what_it_takes_and_not_what_a_beginning_does() {
        let near = |got: Option<(f64, Option<f64>)>, base: f64, look: Option<f64>| {
            let (b, l) = got.unwrap();
            assert!((b - base).abs() < 1e-9 && l.zip(look).map_or(l.is_none() && look.is_none(), |(a, b)| (a - b).abs() < 1e-9), "{b} {l:?}, not {base} {look:?}");
        };
        // A table that rests, at 4 s a look, and a logo that turns, at 0.4: only the logo is drawn for each frame.
        near(reckoned(&[13.0, 14.8, 16.0], &[4.0, 0.4, 0.4, 0.4], &[2, 1, 1], 2.0), 1.0, Some(0.4));
        // As measured on a server: three frames alike, and the last at a slow moment. Neither the scene nor the rest
        // of the frame is taken for as slow.
        let got = reckoned(&[4.0, 14.145, 14.3], &[2.5, 2.52, 9.983], &[1, 1, 1], 1.0).unwrap();
        assert!((got.0 - 0.162).abs() < 1e-9 && got.1 == Some(2.52), "{got:?}");
        // The first drew a scene that rests as well: of the other two the quicker counts.
        assert_eq!(reckoned(&[4.0, 14.145, 14.3], &[7.0, 2.5, 9.983, 2.52], &[2, 1, 1], 1.0).unwrap().1, Some(2.52));
        // All of it rests: the frames take what is over it, and a look the least that was seen.
        near(reckoned(&[13.0, 14.0, 15.0], &[4.0, 3.0], &[2, 0, 0], 2.0), 1.0, Some(3.0));
        // No scene at all, after a slow beginning.
        near(reckoned(&[9.0, 9.5, 10.0], &[], &[0, 0, 0], 2.0), 0.5, None);
        // So slow that it stopped after one, when two were drawn.
        near(reckoned(&[90.0], &[4.0, 4.0], &[1, 1, 1], 2.0), 37.0, Some(4.0));
        near(reckoned(&[25.0], &[4.0], &[1, 0, 0], 2.0), 8.5, Some(4.0));
        assert!(reckoned(&[], &[], &[0, 0, 0], 2.0).is_none());
    }

    #[test]
    fn frames_with_all_that_is_in_them_speak_for_their_like() {
        // As on a card: four times a scene that turns, three times a title alone, and the scene at rest.
        let plan: Vec<Due> = (0..80).map(|i| due(true, &[i / 10], (i < 40) as usize)).collect();
        let film: fn(&Kind) -> Work = |k| k.film;
        let kinds = kinds(&plan, film);
        assert_eq!(chosen(&kinds, film), [0, 4, 1, 2, 3, 5, 6, 7]);
        // The fourth scene has a video on it.
        let filmed: Vec<Kind> = super::kinds(&plan, film).into_iter().enumerate().map(|(i, k)| Kind { filmed: i == 3, ..k }).collect();
        assert_eq!(chosen(&filmed, film), [0, 3, 4, 1, 2, 5, 6, 7]);
        let whole = |kind, base| Tried { kind, base, look: None };
        // Those not tried are as those of their sort: not a title as slow as a scene.
        let tried = [whole(0, 0.06), whole(4, 0.02), whole(1, 0.04)];
        assert!((total(&kinds, &tried, film, 32.0, true) - (10.0 * 0.06 + 10.0 * 0.04 + 20.0 * 0.05 + 40.0 * 0.02)).abs() < 1e-9);
        assert!((total(&kinds, &tried, film, 32.0, false) - (10.0 * 0.06 + 30.0 * 0.04 + 40.0 * 0.02)).abs() < 1e-9);
        // The first ones were read ahead while it began, and come at once.
        let ready: Vec<f64> = [0.5, 0.501, 0.502, 0.503, 0.504].into_iter().chain((1..10).map(|i| 0.504 + 0.02 * i as f64)).collect();
        let (each, before) = paced(&ready).unwrap();
        assert!((each - 0.02).abs() < 1e-9 && (before - 0.48).abs() < 1e-9, "{each} {before}");
        // Slow ones: few have to do, and at last one.
        assert_eq!((paced(&[2.0, 3.0, 4.0]), paced(&[30.0]), paced(&[])), (Some((1.0, 1.0)), Some((15.0, 15.0)), None));
    }

    #[test]
    fn a_film_of_half_as_many_pictures_is_one_run() {
        let plan: Vec<Due> = (0..60).map(|i| due(i % 2 == 0, &[1], 0)).collect();
        let kinds = kinds(&plan, |k| k.film);
        assert_eq!((kinds.len(), kinds[0].film.frames, kinds[0].draft.frames, kinds[0].run), (1, 30, 60, (0, 60)));
    }

    #[test]
    fn only_what_is_clearly_too_long_is_refused() {
        let f = |minutes: f64, draft: f64, software: bool| Forecast { seconds: minutes * 60.0, least: minutes * 60.0, draft: Some(draft * 60.0), software };
        assert!(verdict(&f(10.0, 1.0, true), 10).is_none());
        let (refused, said) = verdict(&f(14.9, 1.0, true), 10).unwrap();
        assert!(!refused && said.contains("about 15 min"), "{said}");
        let (refused, said) = verdict(&f(160.0, 14.2, true), 10).unwrap();
        assert!(refused && said.contains("about 2 h 40 min on this computer, which draws without a graphics card") && said.contains("minutes: 200") && said.contains("scale: 0.33 it takes about 15 min") && said.contains("long as well: with minutes: 20"), "{said}");
        let (_, said) = verdict(&f(160.0, 5.0, false), 10).unwrap();
        assert!(!said.contains("graphics card") && said.contains("about 5 min") && !said.contains("long as well"), "{said}");
        // The least it may be decides, and the likely time is what is said.
        assert!(verdict(&Forecast { seconds: 1200.0, least: 500.0, draft: Some(60.0), software: true }, 10).is_none());
        let (refused, said) = verdict(&Forecast { seconds: 2280.0, least: 1680.0, draft: Some(180.0), software: true }, 10).unwrap();
        assert!(refused && said.contains("about 38 min") && said.contains("minutes: 50"), "{said}");
        // What a draft saves nothing on, and a draft itself, are offered none.
        assert!(!verdict(&f(60.0, 55.0, true), 10).unwrap().1.contains("scale"));
        assert!(!verdict(&Forecast { draft: None, ..f(60.0, 0.0, true) }, 10).unwrap().1.contains("scale"));
        assert!(overrun(700.0, 10, true).is_none());
        assert_eq!(overrun(1920.0, 15, true).unwrap(), "this export took 32 min, longer than the 15 minutes it was given: the estimate before it was too low");
        // Of one that was too short for an estimate none is spoken of.
        assert_eq!(overrun(90.0, 1, false).unwrap(), "this export took 2 min, longer than the 1 minute it was given");
        assert!(verdict(&f(20.0, 1.0, true), 1).unwrap().1.contains("it was given 1 minute. Nothing"));
        // Asked again with what it says, it is not refused, also when the next estimate is a third higher.
        for minutes in [16.0, 61.0, 160.0, 900.0] {
            assert!(verdict(&f(minutes * 1.33, 1.0, true), room(minutes * 60.0) as u32).is_none_or(|(refused, _)| !refused));
        }
    }
}
