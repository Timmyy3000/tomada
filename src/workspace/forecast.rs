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
/// Kinds of frames that are tried, and how long trying goes on.
const KINDS: usize = 3;
const PATIENCE: Duration = Duration::from_secs(10);
/// Neighbouring frames that are drawn of each.
const TRIED: usize = 3;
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

/// Seconds that a frame of a kind takes without its 3D scenes, and one look at one of those.
struct Tried {
    kind: usize,
    base: f64,
    look: Option<f64>,
}

struct Forecast {
    /// Of the film as asked for, and of a draft.
    seconds: f64,
    draft: f64,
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

/// Seconds for all of them. One that was not tried counts as the quickest that was: rather too little than too much.
fn total(kinds: &[Kind], tried: &[Tried], cost: fn(&Kind) -> Work, looks: f64) -> f64 {
    let least = tried.iter().map(|t| t.base).fold(f64::MAX, f64::min);
    let seen: Vec<f64> = tried.iter().filter_map(|t| t.look).collect();
    let mean = seen.iter().sum::<f64>() / seen.len().max(1) as f64;
    let one = |(i, k): (usize, &Kind)| {
        let own = tried.iter().find(|t| t.kind == i);
        let work = cost(k);
        work.frames as f64 * own.map_or(least, |t| t.base) + work.scenes as f64 * looks * own.and_then(|t| t.look).unwrap_or(mean)
    };
    kinds.iter().enumerate().map(one).sum()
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

/// Minutes to ask for: with room, so that the next estimate, a little different, is not refused.
fn room(seconds: f64) -> u64 {
    ((seconds / 60.0 * 1.25 / 10.0).ceil() as u64).max(1) * 10
}

/// `None`: it is begun. Otherwise why not, or with `false` what is said of it when it is done.
fn verdict(f: &Forecast, minutes: u32, scale: Option<f64>) -> Option<(bool, String)> {
    let given = minutes as f64 * 60.0;
    if f.seconds <= given {
        return None;
    }
    let about = spoken(f.seconds);
    if f.seconds <= given * LENIENT {
        return Some((false, format!("this export was expected to take about {about}, more than the {minutes} minutes it was given")));
    }
    let here = if f.software { ", which draws without a graphics card" } else { "" };
    let mut said = format!("this export would take about {about} on this computer{here}, going by a few of its frames, and it was given {minutes} minutes. Nothing was drawn. Tell the person how long it takes, and when they want that call again with minutes: {}", room(f.seconds));
    if scale.is_none() && f.draft < f.seconds * 0.7 {
        said += &format!(". Or offer a smaller draft: with scale: {DRAFT} it takes about {}", spoken(f.draft));
        if f.draft > given {
            said += &format!(", which is long as well: with minutes: {}", room(f.draft));
        }
    }
    Some((true, said))
}

impl Workspace {
    /// Refuses an export that clearly takes longer than `minutes`. What it gives is said with the finished one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn agreed(&mut self, minutes: u32, conn: &Connection, state: &State, library: &Library, range: (i64, i64), clean: bool, scale: Option<f64>) -> Result<Option<String>> {
        // What is drawn to find out is not progress of the export.
        self.job.stage(0.0, 0.0);
        let found = self.forecast(conn, state, library, range, clean, scale);
        self.coarse = None;
        self.job.check()?;
        match found.and_then(|f| verdict(&f, minutes, scale)) {
            Some((true, said)) => Err(Error::new(Code::InvalidRequest, said)),
            said => Ok(said.map(|(_, said)| said)),
        }
    }

    fn forecast(&mut self, conn: &Connection, state: &State, library: &Library, (first, end): (i64, i64), clean: bool, scale: Option<f64>) -> Option<Forecast> {
        let mut told = Told { plan: Some(Vec::new()), ..Default::default() };
        let planned = self.frames_held(conn, state, library, first, end, clean, false, None, &mut told, |_, _| Ok(()));
        if let Some(cache) = self.cache.as_mut() {
            cache.release();
        }
        planned.ok()?;
        let plan = told.plan?;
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
        let begun = Instant::now();
        let mut tried = Vec::new();
        // A run that is too short says nothing of how long a frame takes.
        for (i, kind) in kinds.iter().enumerate().filter(|(_, k)| k.run.1 >= TRIED && cost(k).frames > 0).take(KINDS) {
            if !tried.is_empty() && begun.elapsed() > PATIENCE {
                break;
            }
            tried.push(self.tried(conn, state, library, first, &plan, i, kind)?);
        }
        if tried.is_empty() {
            return None;
        }
        let looks = |scale: Option<f64>| scale.map_or(LOOKS as f64, |s| Coarse::Draft(s).cost());
        Some(Forecast { seconds: total(&kinds, &tried, cost, looks(scale)), draft: total(&kinds, &tried, |k| k.draft, looks(Some(DRAFT))), software })
    }

    /// Three neighbours from the middle of its longest run. While one is on the card the next is prepared, so
    /// a frame takes what lies between the first two being ready: all that the third needs, and the second's
    /// rest. What only a first frame takes is left out: starting decoders, and layers that rest.
    #[allow(clippy::too_many_arguments)]
    fn tried(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, plan: &[Due], kind: usize, of: &Kind) -> Option<Tried> {
        let from = of.run.0 + (of.run.1 - TRIED) / 2;
        let begun = Instant::now();
        let mut ready = Vec::new();
        let mut long = false;
        self.renderer().ok()?.tasted();
        self.coarse = Some(Coarse::Taste);
        let at = first + from as i64;
        let drawn = self.frames(conn, state, library, at, at + TRIED as i64, true, |_, _| {
            ready.push(begun.elapsed().as_secs_f64());
            long = begun.elapsed() > PATIENCE && ready.len() < TRIED;
            if long { Err(Error::new(Code::Cancelled, "one frame is enough to know")) } else { Ok(()) }
        });
        self.coarse = None;
        if !long {
            drawn.ok()?;
        }
        let looks = self.renderer().ok()?.tasted();
        let look = (!looks.is_empty()).then(|| looks.iter().sum::<f64>() / looks.len() as f64);
        // In the time that is taken lie the two looks at each scene that the last frame drew anew.
        let anew = plan[from + TRIED - 1].scenes as f64 * Coarse::Taste.cost();
        let took = match ready[..] {
            [a, b, ..] => b - a,
            // The next was drawn before the first was handed over.
            [a] => a / 2.0,
            [] => return None,
        };
        Some(Tried { kind, base: (took - anew * look.unwrap_or(0.0)).max(0.0), look })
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
        assert_eq!(total(&kinds, &tried, film, 32.0), 40.0 * 2.0 + 40.0 * 16.0 + 5.0 * 1.0 + 10.0 * 16.0 + 100.0 * 1.0);
        // A draft draws those in the cache as well, with cheaper looks.
        assert_eq!(total(&kinds, &tried, |k| k.draft, 2.0), 100.0 * 2.0 + 40.0 * 1.0 + 5.0 * 1.0 + 10.0 * 1.0 + 100.0 * 1.0);
    }

    #[test]
    fn a_film_of_half_as_many_pictures_is_one_run() {
        let plan: Vec<Due> = (0..60).map(|i| due(i % 2 == 0, &[1], 0)).collect();
        let kinds = kinds(&plan, |k| k.film);
        assert_eq!((kinds.len(), kinds[0].film.frames, kinds[0].draft.frames, kinds[0].run), (1, 30, 60, (0, 60)));
    }

    #[test]
    fn only_what_is_clearly_too_long_is_refused() {
        let f = |minutes: f64, draft: f64, software: bool| Forecast { seconds: minutes * 60.0, draft: draft * 60.0, software };
        assert!(verdict(&f(10.0, 1.0, true), 10, None).is_none());
        let (refused, said) = verdict(&f(14.9, 1.0, true), 10, None).unwrap();
        assert!(!refused && said.contains("about 15 min"), "{said}");
        let (refused, said) = verdict(&f(160.0, 14.2, true), 10, None).unwrap();
        assert!(refused && said.contains("about 2 h 40 min on this computer, which draws without a graphics card") && said.contains("minutes: 200") && said.contains("scale: 0.33 it takes about 15 min") && said.contains("long as well: with minutes: 20"), "{said}");
        let (_, said) = verdict(&f(160.0, 5.0, false), 10, None).unwrap();
        assert!(!said.contains("graphics card") && said.contains("about 5 min") && !said.contains("long as well"), "{said}");
        // What a draft saves nothing on, and a draft itself, are offered none.
        assert!(!verdict(&f(60.0, 55.0, true), 10, None).unwrap().1.contains("scale"));
        assert!(!verdict(&f(60.0, 20.0, true), 10, Some(0.5)).unwrap().1.contains("scale"));
        // Asked again with what it says, it is not refused, also when the next estimate is a third higher.
        for minutes in [16.0, 61.0, 160.0, 900.0] {
            assert!(verdict(&f(minutes * 1.33, 1.0, true), room(minutes * 60.0) as u32, None).is_none_or(|(refused, _)| !refused));
        }
    }
}
