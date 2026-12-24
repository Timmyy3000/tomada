//! Who gets how many threads. Every thread of a decoder holds pictures of its
//! own, so with many clips at once there is memory for few. A clip gets them by
//! what plays beside it, not by the film's fullest moment.

use super::budget;
use crate::contract::Time;

/// A decoder that a film needs: from when, two seconds before its clip shows, until when.
#[derive(Clone, Debug)]
pub struct Need {
    pub from: Time,
    pub until: Time,
    /// Its pixels as [`budget::weight`] has them.
    pub pixels: u64,
    /// How much there is to decode: of two that could give up threads the lighter one does.
    pub load: f64,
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
        Need { from: Time::int(from), until: Time::int(until), pixels: HD, load }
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
