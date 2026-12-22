//! Exact rational time. Times are seconds and rates are per second, both as
//! a ratio of two integers in lowest terms. Nothing here rounds: callers
//! round once, with `floor` or `ceil`, at an output frame or sample boundary.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::contract::{Code, Error, Result};

/// A rational number `n/d` with `d > 0` and no common factor. In JSON it is a
/// string such as `"3/2"` or `"1001/30000"`; whole numbers may also be given
/// as an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Time {
    n: i64,
    d: i64,
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

fn range() -> Error {
    Error::new(Code::InvalidOp, "a time value is out of range")
}

impl Time {
    pub const ZERO: Time = Time { n: 0, d: 1 };

    fn reduce(n: i128, d: i128) -> Option<Time> {
        if d == 0 {
            return None;
        }
        let g = gcd(n, d).max(1) * d.signum();
        Some(Time { n: i64::try_from(n / g).ok()?, d: i64::try_from(d / g).ok()? })
    }

    /// `n/d`, or `None` when `d` is zero.
    pub fn new(n: i64, d: i64) -> Option<Time> {
        Time::reduce(n as i128, d as i128)
    }

    pub fn int(n: i64) -> Time {
        Time { n, d: 1 }
    }

    pub fn num(self) -> i64 {
        self.n
    }

    pub fn den(self) -> i64 {
        self.d
    }

    pub fn plus(self, o: Time) -> Result<Time> {
        Time::reduce(self.n as i128 * o.d as i128 + o.n as i128 * self.d as i128, self.d as i128 * o.d as i128).ok_or_else(range)
    }

    pub fn minus(self, o: Time) -> Result<Time> {
        Time::reduce(self.n as i128 * o.d as i128 - o.n as i128 * self.d as i128, self.d as i128 * o.d as i128).ok_or_else(range)
    }

    pub fn times(self, o: Time) -> Result<Time> {
        Time::reduce(self.n as i128 * o.n as i128, self.d as i128 * o.d as i128).ok_or_else(range)
    }

    pub fn over(self, o: Time) -> Result<Time> {
        Time::reduce(self.n as i128 * o.d as i128, self.d as i128 * o.n as i128).ok_or_else(range)
    }

    /// Largest integer not above the value.
    pub fn floor(self) -> i64 {
        self.n.div_euclid(self.d)
    }

    /// Smallest integer not below the value.
    pub fn ceil(self) -> i64 {
        self.n.div_euclid(self.d) + (self.n.rem_euclid(self.d) != 0) as i64
    }

    pub fn is_integer(self) -> bool {
        self.d == 1
    }

    pub fn is_zero(&self) -> bool {
        self.num() == 0
    }

    pub fn is_negative(self) -> bool {
        self.n < 0
    }

    pub fn is_positive(self) -> bool {
        self.n > 0
    }

    /// For reports and for formats that only carry floats. Never used for timing decisions.
    pub fn as_f64(self) -> f64 {
        self.n as f64 / self.d as f64
    }

    pub fn parse(s: &str) -> Option<Time> {
        let (n, d) = match s.split_once('/') {
            Some((n, d)) => (n.trim().parse().ok()?, d.trim().parse().ok()?),
            None => (s.trim().parse().ok()?, 1),
        };
        Time::new(n, d)
    }
}

impl PartialOrd for Time {
    fn partial_cmp(&self, other: &Time) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Time {
    fn cmp(&self, o: &Time) -> Ordering {
        (self.n as i128 * o.d as i128).cmp(&(o.n as i128 * self.d as i128))
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.d == 1 {
            write!(f, "{}", self.n)
        } else {
            write!(f, "{}/{}", self.n, self.d)
        }
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Time, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Int(i64),
            Text(String),
        }
        match Raw::deserialize(d).map_err(|_| serde::de::Error::custom("a time is an integer or a fraction string such as \"3/2\""))? {
            Raw::Int(n) => Ok(Time::int(n)),
            Raw::Text(s) => Time::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("{s:?} is not a time; use an integer or a fraction such as \"3/2\""))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(n: i64, d: i64) -> Time {
        Time::new(n, d).unwrap()
    }

    #[test]
    fn arithmetic_is_exact_and_normalised() {
        assert_eq!(t(45, 30), t(3, 2));
        assert_eq!(t(3, -6), t(-1, 2));
        assert_eq!(t(1001, 30000).times(Time::int(30000)).unwrap(), Time::int(1001));
        // A move and its inverse restore the exact position across 24000/1001, 30 and 48 kHz.
        let (film, video, audio) = (t(24000, 1001), Time::int(30), Time::int(48000));
        let start = Time::int(17).over(film).unwrap();
        let moved = start.minus(Time::int(6).over(video).unwrap()).unwrap().plus(Time::int(6).over(video).unwrap()).unwrap();
        assert_eq!(moved, start);
        assert_eq!(moved.times(audio).unwrap(), t(17 * 1001 * 2, 1));
        assert!(Time::new(1, 0).is_none());
        assert!(Time::int(i64::MAX).plus(Time::int(1)).is_err());
    }

    #[test]
    fn rounding_and_order() {
        assert_eq!((t(7, 2).floor(), t(7, 2).ceil()), (3, 4));
        assert_eq!((t(-7, 2).floor(), t(-7, 2).ceil()), (-4, -3));
        assert_eq!((Time::int(5).floor(), Time::int(5).ceil()), (5, 5));
        assert!(t(1001, 30000) < t(1, 29) && t(-1, 3) < Time::ZERO);
    }

    #[test]
    fn json_round_trip() {
        assert_eq!(serde_json::to_string(&t(3, 2)).unwrap(), "\"3/2\"");
        assert_eq!(serde_json::to_string(&Time::int(4)).unwrap(), "\"4\"");
        for (text, want) in [("\"39/30\"", t(13, 10)), ("2", Time::int(2)), ("\"2\"", Time::int(2)), ("\" 24000 / 1001 \"", t(24000, 1001))] {
            assert_eq!(serde_json::from_str::<Time>(text).unwrap(), want);
        }
        for bad in ["1.5", "\"1.5\"", "\"1/0\"", "\"a\"", "null"] {
            assert!(serde_json::from_str::<Time>(bad).is_err(), "{bad}");
        }
    }
}
