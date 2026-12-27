//! About how long an export takes, said before anybody waits for it: from a few of its own frames.
//! A guess, so it is lenient, and where there is none the export just begins.

use std::time::{Duration, Instant};

use super::*;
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
/// Sound, the encoder and a computer that has other things to do are not in what is tried. For a time that is
/// told, rather too much than too little.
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
    /// Its longest run: the first frame, and how many.
    run: (usize, usize),
}

/// Seconds that a frame of a kind takes without its 3D scenes, and one look at one of those: in a draft, all looks.
struct Tried {
    kind: usize,
    base: f64,
    look: Option<f64>,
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
        let k = found.entry(&plan[from].like).or_insert(Kind { film: Work::default(), draft: Work::default(), run: (from, 0) });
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

/// Seconds for all of them. `likely`: one that was not tried counts as the mean of those that were, or else as
/// the quickest, which is the least it may be. `looks`: how many of what was tried a scene takes.
/// `beside`: a card draws the looks while the next frame is prepared, so the longer of the two counts.
fn total(kinds: &[Kind], tried: &[Tried], cost: fn(&Kind) -> Work, looks: f64, beside: bool, likely: bool) -> f64 {
    let of = |all: Vec<f64>| match all.len() {
        0 => 0.0,
        n if likely => all.iter().sum::<f64>() / n as f64,
        _ => all.into_iter().fold(f64::MAX, f64::min),
    };
    // Where only the costliest was tried, nothing is known of the others.
    let base = if tried.len() > 1 || likely { of(tried.iter().map(|t| t.base).collect()) } else { 0.0 };
    let look = of(tried.iter().filter_map(|t| t.look).collect());
    let one = |(i, k): (usize, &Kind)| {
        let own = tried.iter().find(|t| t.kind == i);
        let work = cost(k);
        let rest = work.frames as f64 * own.map_or(base, |t| t.base);
        let scenes = work.scenes as f64 * looks * own.and_then(|t| t.look).unwrap_or(look);
        if beside { rest.max(scenes) } else { rest + scenes }
    };
    kinds.iter().enumerate().map(one).sum()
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
    pub(super) fn agreed(&mut self, minutes: u32, conn: &Connection, state: &State, library: &Library, range: (i64, i64), clean: bool, scale: Option<f64>) -> Result<(bool, Option<String>)> {
        // What is drawn to find out is not progress of the export.
        self.job.stage(0.0, 0.0);
        let found = self.forecast(conn, state, library, range, clean, scale, minutes as f64 * 60.0 * LENIENT);
        self.job.check()?;
        let estimated = found.is_some();
        match found.and_then(|f| verdict(&f, minutes)) {
            Some((true, said)) => Err(Error::new(Code::InvalidRequest, said)),
            said => Ok((estimated, said.map(|(_, said)| said))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn forecast(&mut self, conn: &Connection, state: &State, library: &Library, (first, end): (i64, i64), clean: bool, scale: Option<f64>, most: f64) -> Option<Forecast> {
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
        // Enough of them to know, or `None`.
        let try_all = |ws: &mut Self, way: Coarse, cost: fn(&Kind) -> Work| -> Option<Vec<Tried>> {
            let (begun, mut tried) = (Instant::now(), Vec::new());
            // A run that is too short says nothing of how long a frame takes.
            for (i, kind) in kinds.iter().enumerate().filter(|(_, k)| k.run.1 >= TRIED && cost(k).frames > 0).take(if due <= SHORT { 1 } else { KINDS }) {
                if !tried.is_empty() && begun.elapsed() > PATIENCE {
                    break;
                }
                tried.push(ws.tried(conn, state, library, first, &plan, (i, kind), 2, way, if matches!(way, Coarse::Sample(_)) { &small } else { &film })?);
            }
            if timing::on() {
                for t in &tried {
                    eprintln!("[tomada] estimate, {way:?}: of {:?} {:.3} s a frame without scenes, and {:.3} s", cost(&kinds[t.kind]), t.base, t.look.unwrap_or(0.0));
                }
                eprintln!("[tomada] estimate, {way:?}: {} kinds, {} tried, {:.1} s", kinds.len(), tried.len(), begun.elapsed().as_secs_f64());
            }
            (!tried.is_empty()).then_some(tried)
        };
        let (way, looks) = scale.map_or((Coarse::Taste, LOOKS as f64), |s| (Coarse::Sample(s), 1.0));
        let mut tried = try_all(self, way, cost)?;
        let seconds = total(&kinds, &tried, cost, looks, !software, true) * BESIDE;
        if seconds <= most {
            return Some(Forecast { seconds, least: total(&kinds, &tried, cost, looks, !software, false), draft: None, software });
        }
        // How long a draft takes only its own frames tell: shadows and shapes cost the same at any size.
        let draft = if scale.is_none() { try_all(self, Coarse::Sample(DRAFT), |k| k.draft) } else { None };
        let draft = draft.map(|t| total(&kinds, &t, |k| k.draft, 1.0, !software, true) * BESIDE);
        // One place may have an effect at its height. Before it is refused for that, another is looked at.
        let costliest = tried[0].kind;
        if kinds[costliest].run.1 >= 4 * TRIED {
            let other = self.tried(conn, state, library, first, &plan, (costliest, &kinds[costliest]), 4, way, if scale.is_some() { &small } else { &film })?;
            tried[0].base = tried[0].base.min(other.base);
            tried[0].look = [tried[0].look, other.look].into_iter().flatten().reduce(f64::min);
        }
        Some(Forecast { seconds, least: total(&kinds, &tried, cost, looks, !software, false), draft, software })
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
        Due { drawn, like: (vec![0], layers.to_vec()), scenes }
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
        assert_eq!(total(&kinds, &tried, film, 32.0, false, false), 40.0 * 2.0 + 40.0 * 16.0 + 5.0 * 1.0 + 10.0 * 16.0 + 100.0 * 1.0);
        // With one tried the others are not taken for as costly.
        assert_eq!(total(&kinds, &tried[..1], film, 32.0, false, false), 40.0 * 2.0 + 40.0 * 16.0 + 10.0 * 16.0);
        // The time that is told takes them for the mean of the others, here a second and a half.
        assert_eq!(total(&kinds, &tried, film, 32.0, false, true), 40.0 * 2.0 + 40.0 * 16.0 + 5.0 * 1.5 + 10.0 * 16.0 + 100.0 * 1.0);
        // A draft draws those in the cache as well, with cheaper looks.
        assert_eq!(total(&kinds, &tried, |k| k.draft, 2.0, false, false), 100.0 * 2.0 + 40.0 * 1.0 + 5.0 * 1.0 + 10.0 * 1.0 + 100.0 * 1.0);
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
        // With a card a frame is prepared while the looks of the one before are drawn.
        let plan: Vec<Due> = (0..100).map(|_| due(true, &[1], 1)).collect();
        let (kinds, tried) = (kinds(&plan, |k| k.film), [Tried { kind: 0, base: 0.02, look: Some(0.001) }]);
        assert!((total(&kinds, &tried, |k| k.film, 32.0, true, false) - 3.2).abs() < 1e-9 && (total(&kinds, &tried, |k| k.film, 32.0, false, false) - 5.2).abs() < 1e-9);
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
