//! Who gets how many threads, and who plays from a small copy. Every thread of
//! a decoder holds pictures of its own, so with many clips at once there is
//! memory for few. A clip gets them by what plays beside it, not by the film's
//! fullest moment. Where more play than there is memory or processor for, the
//! clips shown smallest are shown from copies made beforehand.

use super::budget;
use crate::contract::Time;

/// A decoder that a film needs: from when, two seconds before its clip shows, until when.
#[derive(Clone, Debug)]
pub struct Need {
    pub from: Time,
    pub shows: Time,
    pub until: Time,
    /// Its pixels as [`budget::weight`] has them.
    pub pixels: u64,
    /// How much there is to decode, in processor threads: see [`budget::load`].
    pub load: f64,
    /// The pixels of the canvas it takes at its largest.
    pub shown: f64,
    /// Whether that is no more than a small copy has. None: it cannot be shown from one.
    pub fits_copy: Option<bool>,
}

/// Threads with which many clips play well. With one each they fall behind.
const WELL: u32 = 2;

/// Which of `needs` play from a small copy: nobody, as long as at any time all of them fit in
/// `most` bytes with [`WELL`] threads, and `cores` keep up with those that show. Where they do not,
/// all that lose nothing by it, and then the smallest until the rest does. The largest never, unless it loses nothing either.
pub fn copied(needs: &[Need], most: u64, cores: f64) -> Vec<bool> {
    let mut out = vec![false; needs.len()];
    for memory in [true, false] {
        let begins = |n: &Need| if memory { n.from } else { n.shows };
        let mut order: Vec<usize> = (0..needs.len()).collect();
        order.sort_by_key(|i| begins(&needs[*i]));
        let mut now: Vec<usize> = Vec::new();
        for i in order {
            now.retain(|n| needs[*n].until > begins(&needs[i]));
            now.push(i);
            let rest = |out: &[bool]| now.iter().copied().filter(|n| !out[*n]).collect::<Vec<_>>();
            let too_many = |rest: &[usize]| {
                match memory {
                    true => rest.len() > budget::DECODERS || rest.iter().map(|n| budget::decoder(needs[*n].pixels, WELL)).sum::<u64>() > most,
                    false => rest.iter().map(|n| needs[*n].load).sum::<f64>() > cores,
                }
            };
            // Whoever came before is one of them, also when it plays from a copy already.
            if now.len() > 1 && too_many(&now) {
                now.iter().filter(|n| needs[**n].fits_copy == Some(true)).for_each(|n| out[*n] = true);
            }
            loop {
                let rest = rest(&out);
                if !too_many(&rest) {
                    break;
                }
                let least = rest.iter().copied().filter(|n| needs[*n].fits_copy.is_some()).min_by(|a, b| needs[*a].shown.total_cmp(&needs[*b].shown));
                let Some(least) = least.filter(|_| rest.len() > 1) else { break };
                out[least] = true;
            }
        }
    }
    out
}

/// The threads for each of `needs`, so that at any time all of them fit in `most` bytes, where
/// they do with one each. Whoever has the most gives up some first.
pub fn threads(needs: &[Need], most: u64) -> Vec<u32> {
    let mut out = vec![budget::THREADS[0]; needs.len()];
    let mut order: Vec<usize> = (0..needs.len()).collect();
    order.sort_by_key(|i| needs[*i].from);
    let mut now: Vec<usize> = Vec::new();
    for i in order {
        // One that ends makes room for one that begins at the same time.
        now.retain(|n| needs[*n].until > needs[i].from);
        now.push(i);
        let takes = |out: &[u32]| now.iter().map(|n| budget::decoder(needs[*n].pixels, out[*n])).sum::<u64>();
        while takes(&out) > most {
            let first = now.iter().copied().max_by(|a, b| out[*a].cmp(&out[*b]).then(needs[*b].load.total_cmp(&needs[*a].load))).expect("one was added");
            let Some(fewer) = budget::THREADS.into_iter().find(|n| *n < out[first]) else { break };
            out[first] = fewer;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: u64 = 1920 * 1080;

    fn need(from: i64, until: i64, load: f64) -> Need {
        Need { from: Time::int(from), shows: Time::int(from), until: Time::int(until), pixels: HD, load, shown: 1e6, fits_copy: Some(false) }
    }

    /// Room for so many decoders of 1080p with so many threads.
    fn room(n: u64, threads: u32) -> u64 {
        n * budget::decoder(HD, threads)
    }

    #[test]
    fn a_shot_by_itself_keeps_its_threads_whatever_comes_later() {
        let mut needs = vec![need(0, 5, 2.0)];
        needs.extend((0..8).map(|_| need(5, 9, 0.3)));
        let got = threads(&needs, room(8, 1));
        assert_eq!((got[0], &got[1..]), (8, &[1; 8][..]));
        // One second of them together counts for both.
        needs[0].until = Time::int(6);
        assert_eq!(threads(&needs, room(9, 1)), [1; 9]);
    }

    #[test]
    fn the_lighter_one_gives_up_threads_first() {
        let needs = [need(0, 5, 0.3), need(0, 5, 2.0), need(1, 5, 0.4)];
        assert_eq!(threads(&needs, room(1, 8) + room(2, 4)), [4, 8, 4]);
        assert_eq!(threads(&needs, room(3, 8)), [8, 8, 8]);
        // Too little for all of them is no reason to give up.
        assert_eq!(threads(&needs, 1), [1, 1, 1]);
    }

    #[test]
    fn the_smallest_play_from_copies_where_not_all_fit() {
        let clip = |from: i64, until: i64, shown: f64| Need { shown, fits_copy: Some(shown < 0.3), ..need(from, until, 0.4) };
        let film = [clip(0, 4, 1.0), clip(5, 9, 0.1), clip(5, 9, 0.9), clip(5, 7, 0.2), clip(6, 9, 0.5), clip(10, 14, 0.1), clip(10, 14, 0.2)];
        let (three, enough) = (room(3, WELL), 99.0);
        // Four do not fit: both small ones at once, as nobody sees it. Two of the same size fit elsewhere.
        assert_eq!(copied(&film, three, enough), [false, true, false, true, false, false, false]);
        assert_eq!(copied(&film, room(4, WELL), enough), [false; 7]);
        // Room for one: the next smallest as well, but not the largest where that would be seen.
        assert_eq!(copied(&film, room(1, 1), enough), [false, true, false, true, true, true, true]);
        // The processor is asked too.
        assert_eq!(copied(&film, room(9, 8), 1.3), [false, true, false, true, false, false, false]);
        // One that cannot be copied keeps its original.
        let mut film = film;
        film[1].fits_copy = None;
        assert_eq!(copied(&film, three, enough), [false, false, false, true, false, false, false]);
        // A shot by itself is never too much.
        assert_eq!(copied(&[clip(0, 4, 0.1)], 1, 0.1), [false]);
        // More decoders than are kept.
        assert_eq!(copied(&vec![clip(0, 4, 0.1); 16], u64::MAX, enough), [false; 16]);
        assert_eq!(copied(&vec![clip(0, 4, 0.1); 17], u64::MAX, enough), [true; 17]);
    }

    /// The rule was: the most threads with which the fullest moment fits, for the whole film.
    #[test]
    fn nobody_gets_fewer_than_by_the_fullest_moment() {
        let mut seed = 7u64;
        let mut any = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for _ in 0..200 {
            let needs: Vec<Need> = (0..12)
                .map(|_| {
                    let from = any(20) as i64;
                    need(from, from + 1 + any(6) as i64, any(9) as f64)
                })
                .collect();
            let most = room(1, 1) * (1 + any(12));
            let full = (0..30).map(|t| needs.iter().filter(|n| n.from <= Time::int(t) && n.until > Time::int(t)).count() as u64).max().unwrap();
            let all = budget::THREADS.into_iter().find(|n| room(full, *n) <= most).unwrap_or(1);
            let got = threads(&needs, most);
            assert!(got.iter().all(|n| *n >= all), "{got:?} where all had {all}");
            for t in 0..30 {
                let now = needs.iter().zip(&got).filter(|(n, _)| n.from <= Time::int(t) && n.until > Time::int(t));
                let takes: u64 = now.map(|(n, threads)| budget::decoder(n.pixels, *threads)).sum();
                assert!(takes <= most || all == 1, "{takes} of {most}");
            }
        }
    }
}
