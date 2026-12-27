//! About how long an export takes, said before anybody waits for it: from a few of its own frames.
//! A guess, so it is lenient, and where there is none the export just begins.

use std::time::{Duration, Instant};

use super::*;
use crate::solid::draw::{tasted, LOOKS};

/// What an export asked for by a tool may take when nothing else was agreed.
pub(super) const MINUTES: u32 = 10;
/// So many times as long as agreed it has to be before it is refused.
const LENIENT: f64 = 1.5;
/// With so few frames to draw nobody waits long: without a graphics card, and with one.
const FEW: (usize, usize) = (30, 900);
/// Kinds of frames that are tried, and how long trying goes on.
const KINDS: usize = 3;
const PATIENCE: Duration = Duration::from_secs(10);
/// The draft that is named as the other way.
const DRAFT: f64 = 0.33;

/// One frame of a range, before anything is drawn.
pub(super) struct Due {
    /// Not in the cache, not a source frame as it is, not the one before it again.
    pub drawn: bool,
    /// The clips and the layers it shows.
    pub like: (Vec<usize>, Vec<usize>),
    /// The 3D scenes that are drawn anew for it.
    pub scenes: usize,
}

/// A run of frames that show the same clips and layers.
struct Kind {
    count: usize,
    scenes: usize,
    /// Its longest run: the first frame, and how many.
    run: (usize, usize),
}

/// Seconds that one frame of a kind takes.
struct Tried {
    scenes: usize,
    base: f64,
    looks: f64,
}

impl Tried {
    fn takes(&self, scenes: usize, scale: Option<f64>) -> f64 {
        let look = if self.scenes == 0 { 0.0 } else { self.looks / self.scenes as f64 };
        self.base + look * scenes as f64 * scale.map_or(LOOKS as f64, |s| Coarse::Draft(s).cost())
    }
}

struct Forecast {
    /// Of the film as asked for, and of a draft.
    seconds: f64,
    draft: f64,
    software: bool,
}

/// The kinds of frames there are to draw, the costliest in all first.
fn kinds(plan: &[Due]) -> Vec<Kind> {
    let mut found: Vec<(&(Vec<usize>, Vec<usize>), Kind)> = Vec::new();
    let mut from = 0;
    while from < plan.len() {
        let long = plan[from..].iter().take_while(|d| d.drawn == plan[from].drawn && d.like == plan[from].like).count();
        if plan[from].drawn {
            match found.iter_mut().find(|(like, _)| *like == &plan[from].like) {
                Some((_, k)) => {
                    k.count += long;
                    k.run = if long > k.run.1 { (from, long) } else { k.run };
                }
                None => found.push((&plan[from].like, Kind { count: long, scenes: plan[from].scenes, run: (from, long) })),
            }
        }
        from += long;
    }
    let mut kinds: Vec<Kind> = found.into_iter().map(|(_, k)| k).collect();
    // A look counts for about as much as all the rest of a frame.
    kinds.sort_by_key(|k| std::cmp::Reverse(k.count * (1 + LOOKS * k.scenes)));
    kinds
}

/// All of them, by those that were tried: one that was not takes what the most alike of them does.
fn total(kinds: &[Kind], tried: &[Tried], scale: Option<f64>) -> f64 {
    let alike = |i: usize, k: &Kind| tried.get(i).or_else(|| tried.iter().min_by_key(|t| t.scenes.abs_diff(k.scenes)));
    kinds.iter().enumerate().filter_map(|(i, k)| Some(alike(i, k)?.takes(k.scenes, scale) * k.count as f64)).sum()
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
        let planned = self.frames_held(conn, state, library, first, end, clean || scale.is_some(), false, None, &mut told, |_, _| Ok(()));
        if let Some(cache) = self.cache.as_mut() {
            cache.release();
        }
        planned.ok()?;
        let plan = told.plan?;
        let due = plan.iter().filter(|d| d.drawn).count();
        if due <= FEW.0 {
            return None;
        }
        let software = self.renderer().ok()?.adapter().software;
        if !software && due <= FEW.1 {
            return None;
        }
        let kinds = kinds(&plan);
        let begun = Instant::now();
        let mut tried = Vec::new();
        for kind in kinds.iter().take(KINDS) {
            if !tried.is_empty() && begun.elapsed() > PATIENCE {
                break;
            }
            tried.push(self.tried(conn, state, library, first, kind)?);
        }
        Some(Forecast { seconds: total(&kinds, &tried, scale), draft: total(&kinds, &tried, Some(DRAFT)), software })
    }

    /// Two neighbours from the middle of its longest run. The time from one to the next leaves out what
    /// only a first frame takes: starting decoders, and layers that stand still.
    fn tried(&mut self, conn: &Connection, state: &State, library: &Library, first: i64, kind: &Kind) -> Option<Tried> {
        let count = kind.run.1.min(2);
        let from = first + (kind.run.0 + (kind.run.1 - count) / 2) as i64;
        tasted();
        self.coarse = Some(Coarse::Taste);
        let mut times = vec![Instant::now()];
        let drawn = self.frames(conn, state, library, from, from + count as i64, true, |_, _| {
            times.push(Instant::now());
            Ok(())
        });
        self.coarse = None;
        drawn.ok()?;
        let looks = tasted();
        let looks: f64 = looks[looks.len().saturating_sub(kind.scenes)..].iter().sum();
        let took = times[times.len() - 1].duration_since(times[times.len() - 2]).as_secs_f64();
        Some(Tried { scenes: kind.scenes, base: (took - looks * Coarse::Taste.cost()).max(0.0), looks })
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
        // 100 plain frames, 40 with a scene, 30 of them in one run, 60 that are in the cache, 5 with two scenes.
        let plan: Vec<Due> = (0..205).map(|i| match i {
            0..100 => due(true, &[], 0),
            100..110 => due(true, &[1], 1),
            110..170 => due(false, &[1], 1),
            170..200 => due(true, &[1], 1),
            _ => due(true, &[1, 2], 2),
        }).collect();
        let kinds = kinds(&plan);
        assert_eq!(kinds.iter().map(|k| (k.count, k.scenes, k.run)).collect::<Vec<_>>(), [(40, 1, (170, 30)), (5, 2, (200, 5)), (100, 0, (0, 100))]);
        // Two were tried: a scene takes 32 looks of half a second.
        let tried = [Tried { scenes: 1, base: 1.0, looks: 0.5 }, Tried { scenes: 2, base: 1.0, looks: 1.0 }];
        assert_eq!(total(&kinds, &tried, None), 40.0 * 17.0 + 5.0 * 33.0 + 100.0 * 1.0);
        let draft = total(&kinds, &tried, Some(0.5));
        assert!(draft < 400.0 && draft > 145.0, "{draft}");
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
