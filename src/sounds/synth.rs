//! A recipe with its values, and the samples it stands for.
//!
//! A sound is the sum of its layers, and a layer that repeats the sum of its
//! repeats. What one repeat holds is worked out from its first sample on and
//! hangs on nothing else, so any stretch of a sound is the same samples
//! whichever stretch is asked for.

use super::file::{wrong, Filter, Layer, Move, Pass, Recipe, Source, Value};
use super::{ENDLESS, MAX_LAYERS, MAX_OVERLAP, MAX_SECONDS, MAX_WORK, MIN_EVERY, RATE};
use crate::contract::Result;
use crate::effects::{EffectParams, ParamValue};
use crate::limiter::amplitude;

const RATE_F: f64 = RATE as f64;
/// The filter's numbers are worked out anew every so many samples.
const STEP: usize = 16;
/// The end of the sound comes over so many samples, so that nothing clicks.
const LAST: i64 = 240;

/// One value that goes from one to another: what it is at each sample of a repeat.
#[derive(Clone, Copy, Debug)]
struct Way {
    from: f64,
    to: f64,
    /// Samples it takes. 0: it is at `to` from the start.
    over: f64,
}

impl Way {
    /// By equal steps.
    fn even(&self, n: usize) -> f64 {
        if n as f64 >= self.over { self.to } else { self.from + (self.to - self.from) * (n as f64 / self.over) }
    }

    /// By equal ratios, as pitch is heard.
    fn ratios(&self, n: usize) -> f64 {
        if n as f64 >= self.over || self.from == self.to {
            return self.to;
        }
        self.from * power(self.to / self.from, n as f64 / self.over)
    }
}

/// `base` to the power of `x`, for a base above 0, with the same bits on every machine.
fn power(base: f64, x: f64) -> f64 {
    // A decibel is a power of ten: amplitude(20 log10(base) x).
    amplitude(log10(base) * 20.0 * x)
}

/// The logarithm, by its series after halving to near 1.
fn log10(v: f64) -> f64 {
    let (mut m, mut twos) = (v, 0.0);
    while m > 1.5 {
        m /= 2.0;
        twos += 1.0;
    }
    while m < 0.75 {
        m *= 2.0;
        twos -= 1.0;
    }
    let y = (m - 1.0) / (m + 1.0);
    let (mut term, mut sum) = (y, y);
    for k in 1..20 {
        term *= y * y;
        sum += term / (2 * k + 1) as f64;
    }
    (2.0 * sum + twos * std::f64::consts::LN_2) / std::f64::consts::LN_10
}

/// The sine of so many turns, with the same bits on every machine.
pub(super) fn sine(turns: f64) -> f64 {
    let mut x = turns - turns.floor();
    // Into the quarter turn either side of 0, where the series is short.
    if x > 0.75 {
        x -= 1.0;
    } else if x > 0.25 {
        x = 0.5 - x;
    }
    let y = x * std::f64::consts::TAU;
    let z = y * y;
    y * (1.0 + z * (-1.0 / 6.0 + z * (1.0 / 120.0 + z * (-1.0 / 5040.0 + z * (1.0 / 362_880.0 + z * (-1.0 / 39_916_800.0 + z * (1.0 / 6_227_020_800.0 - z / 1_307_674_368_000.0)))))))
}

struct Voice {
    source: Source,
    pitch: Way,
    /// Samples of the way up, of staying there and until 60 dB down.
    attack: usize,
    hold: usize,
    decay: usize,
    gain: f64,
    filter: Option<(Pass, Way, f64)>,
    drive: f64,
    pan: Way,
    start: i64,
    every: Option<f64>,
    seed: u64,
}

pub struct Plan {
    voices: Vec<Voice>,
    /// Samples, at [`RATE`].
    length: i64,
    endless: bool,
    /// Moments with a name, in seconds.
    pub points: Vec<(String, f64)>,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a sound of {} layers and {} samples", self.voices.len(), self.length)
    }
}

/// A random number from -1 to 1 for each sample of each repeat, by its place alone.
fn noise(seed: u64, n: u64) -> f64 {
    let mut z = seed.wrapping_add(n.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

impl Plan {
    /// Every value of the recipe worked out and checked: how long, how high, how
    /// many at a time. What passes can neither fill the memory nor take for ever.
    pub fn new(r: &Recipe, params: &EffectParams) -> Result<Plan> {
        let of = |what: &str, v: &Value, low: f64, high: f64| -> Result<f64> {
            let at = match v {
                Value::Fixed(v) => *v,
                Value::By(by) => {
                    let p = r.params.iter().find(|p| p.name == by.param).ok_or_else(|| wrong(format!("{what} goes by {:?}, which is no param", by.param)))?;
                    let Some(ParamValue::Number(now)) = params.get(&by.param) else { return Err(wrong(format!("the param {:?} has no value", by.param))) };
                    by.low + (by.high - by.low) * ((now - p.min) / (p.max - p.min))
                }
            };
            if at.is_finite() && (low..=high).contains(&at) { Ok(at) } else { Err(wrong(format!("{what} is from {low} to {high}, not {at}"))) }
        };
        let samples = |s: f64| (s * RATE_F + 0.5).floor();
        let way = |what: &str, m: &Move, low: f64, high: f64| -> Result<Way> {
            Ok(match m {
                Move::Stays(v) => {
                    let v = of(what, v, low, high)?;
                    Way { from: v, to: v, over: 0.0 }
                }
                Move::Goes(g) => Way { from: of(&format!("{what}.from"), &g.from, low, high)?, to: of(&format!("{what}.to"), &g.to, low, high)?, over: samples(of(&format!("{what}.over"), &g.over, 0.0, MAX_SECONDS)?) },
            })
        };
        if r.layers.is_empty() || r.layers.len() > MAX_LAYERS {
            return Err(wrong(format!("a sound has 1 to {MAX_LAYERS} layers")));
        }
        let length = of("length", &r.length, 0.01, MAX_SECONDS)?;
        let voice = |(i, l): (usize, &Layer)| -> Result<Voice> {
            let name = |what: &str| format!("layers[{i}].{what}");
            let pitch = match (&l.pitch, l.source) {
                (Some(m), Source::Sine | Source::Triangle | Source::Saw) => way(&name("pitch"), m, 1.0, 20_000.0)?,
                (None, Source::Noise) => Way { from: 1.0, to: 1.0, over: 0.0 },
                (Some(_), Source::Noise) => return Err(wrong(format!("{} is noise, which has no pitch; give it a filter", name("source")))),
                (None, _) => return Err(wrong(format!("{} needs a pitch in Hz", name("source")))),
            };
            let seconds = |what: &str, v: &Value| of(&name(what), v, 0.0, MAX_SECONDS);
            let (attack, decay) = (seconds("level.attack", &l.level.attack)?, seconds("level.decay", &l.level.decay)?);
            let hold = l.level.hold.as_ref().map_or(Ok(0.0), |v| seconds("level.hold", v))?;
            let start = l.start.as_ref().map_or(Ok(0.0), |v| seconds("start", v))?;
            let every = l.every.as_ref().map(|v| of(&name("every"), v, MIN_EVERY, MAX_SECONDS)).transpose()?;
            let lasts = attack + hold + decay;
            if lasts > MAX_SECONDS {
                return Err(wrong(format!("attack, hold and decay of layers[{i}] come to {lasts} s; at most {MAX_SECONDS}")));
            }
            if every.is_some_and(|e| lasts > e * MAX_OVERLAP as f64) {
                return Err(wrong(format!("layers[{i}] begins again so soon that more than {MAX_OVERLAP} of it sound at a time; make every longer or decay shorter")));
            }
            let filter = |f: &Filter| Ok::<_, crate::contract::Error>((f.pass, way(&name("filter.at"), &f.at, 10.0, 20_000.0)?, f.q.as_ref().map_or(Ok(std::f64::consts::FRAC_1_SQRT_2), |q| of(&name("filter.q"), q, 0.5, 20.0))?));
            Ok(Voice {
                source: l.source,
                pitch,
                attack: samples(attack) as usize,
                hold: samples(hold) as usize,
                decay: samples(decay) as usize,
                gain: amplitude(l.gain_db.as_ref().map_or(Ok(0.0), |v| of(&name("gain_db"), v, -120.0, 12.0))?),
                filter: l.filter.as_ref().map(filter).transpose()?,
                drive: l.drive.as_ref().map_or(Ok(0.0), |v| of(&name("drive"), v, 0.0, 1.0))?,
                pan: l.pan.as_ref().map_or(Ok(Way { from: 0.0, to: 0.0, over: 0.0 }), |m| way(&name("pan"), m, -1.0, 1.0))?,
                start: samples(start) as i64,
                every: every.map(|e| e * RATE_F),
                seed: (i as u64 + 1).wrapping_mul(0xd1b5_4a32_d192_ed03),
            })
        };
        let voices = r.layers.iter().enumerate().map(voice).collect::<Result<Vec<_>>>()?;
        let work: f64 = voices.iter().map(|v| count_of(v) as f64 * v.every.map_or(1.0, |e| (count_of(v) as f64 / e).ceil().max(1.0))).sum::<f64>() / RATE_F;
        if work > MAX_WORK {
            return Err(wrong(format!("all layers and repeats that sound together come to {work:.0} s; at most {MAX_WORK}: take fewer layers, or let them be shorter or begin again less often")));
        }
        let endless = voices.iter().any(|v| v.every.is_some());
        let points = r.points.iter().map(|(n, v)| Ok((n.clone(), of(&format!("points.{n}"), v, 0.0, MAX_SECONDS)?))).collect::<Result<Vec<_>>>()?;
        Ok(Plan { voices, length: samples(length) as i64, endless, points })
    }

    /// How long it can be played, in samples.
    pub fn samples(&self) -> i64 {
        if self.endless { ENDLESS * RATE as i64 } else { self.length }
    }

    /// How long its clip is when nothing is said, in samples.
    pub fn length(&self) -> i64 {
        self.length
    }

    /// Samples `a .. b`, interleaved stereo. Outside of it is silence.
    pub fn run(&self, a: i64, b: i64) -> Vec<f32> {
        let mut sum = vec![0f64; (b - a).max(0) as usize * 2];
        for v in &self.voices {
            let lasts = (v.attack + v.hold + v.decay) as i64;
            // The repeats that sound between them, the first of all being 0.
            let (first, last) = match v.every {
                Some(every) => (((a - lasts - v.start) as f64 / every).floor().max(0.0) as i64, ((b - v.start) as f64 / every).ceil() as i64),
                None => (0, 0),
            };
            for repeat in first..=last {
                let start = v.start + v.every.map_or(0, |every| (repeat as f64 * every + 0.5).floor() as i64);
                let until = (b - start).min(lasts);
                if start < b && start + lasts > a && until > 0 {
                    v.play(repeat as u64, until as usize, |n, left, right| {
                        let at = start + n as i64 - a;
                        if at >= 0 {
                            sum[at as usize * 2] += left;
                            sum[at as usize * 2 + 1] += right;
                        }
                    });
                }
            }
        }
        let end = self.samples();
        for (i, both) in sum.chunks_exact_mut(2).enumerate() {
            let left = end - (a + i as i64);
            if left <= LAST || a + (i as i64) < 0 {
                let by = if a + (i as i64) < 0 { 0.0 } else { left.max(0) as f64 / (LAST + 1) as f64 };
                both.iter_mut().for_each(|v| *v *= by);
            }
        }
        sum.into_iter().map(|v| v as f32).collect()
    }
}

/// A filter of two poles that can be moved while it runs, in the form of Zavalishin.
#[derive(Default)]
struct Svf {
    g: f64,
    k: f64,
    d: f64,
    s: [f64; 2],
}

impl Svf {
    fn tune(&mut self, hz: f64, q: f64) {
        // The tangent of half a turn's worth.
        let x = (hz / RATE_F).min(0.49) / 2.0;
        self.g = sine(x) / sine(0.25 - x);
        self.k = 1.0 / q;
        self.d = 1.0 / (1.0 + self.g * (self.g + self.k));
    }

    fn run(&mut self, x: f64, pass: Pass) -> f64 {
        let high = (x - (self.k + self.g) * self.s[0] - self.s[1]) * self.d;
        let band = self.g * high + self.s[0];
        self.s[0] = self.g * high + band;
        let low = self.g * band + self.s[1];
        self.s[1] = self.g * band + low;
        match pass {
            Pass::Low => low,
            Pass::High => high,
            // As loud at its middle for every q.
            Pass::Band => band * self.k,
        }
    }
}

impl Voice {
    /// The first `count` samples of one repeat.
    fn play(&self, repeat: u64, count: usize, mut each: impl FnMut(usize, f64, f64)) {
        let seed = self.seed ^ repeat.wrapping_mul(0x2545_f491_4f6c_dd1d);
        // From silence: a triangle is at nothing a quarter of the way up.
        let (mut phase, mut pitch) = (if self.source == Source::Triangle { 0.25 } else { 0.0f64 }, 0.0);
        let mut filter = Svf::default();
        // 60 dB down after `decay` samples, by the same ratio each time.
        let (mut down, ratio) = (1.0, if self.decay > 0 { power(0.001, 1.0 / self.decay as f64) } else { 0.0 });
        let push = self.drive * 9.0;
        let (mut left, mut right) = (1.0, 1.0);
        for n in 0..count {
            if n % STEP == 0 {
                pitch = self.pitch.ratios(n);
                if let Some((_, at, q)) = &self.filter {
                    filter.tune(at.ratios(n), *q);
                }
                let pan = self.pan.even(n);
                // Equal power, and 1 on both sides in the middle.
                (left, right) = ((1.0 - pan).sqrt(), (1.0 + pan).sqrt());
            }
            let raw = match self.source {
                Source::Noise => noise(seed, n as u64),
                Source::Sine => sine(phase),
                Source::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
                Source::Saw => 2.0 * phase - 1.0 - corner(phase, pitch / RATE_F),
            };
            phase += pitch / RATE_F;
            phase -= phase.floor();
            let toned = match &self.filter {
                Some((pass, ..)) => filter.run(raw, *pass),
                None => raw,
            };
            let level = if n < self.attack {
                // Slowly at first, as a swell is heard.
                let up = (n + 1) as f64 / (self.attack + 1) as f64;
                up * up
            } else if n < self.attack + self.hold {
                1.0
            } else {
                down *= ratio;
                // The last of it goes to nothing.
                let left = (count_of(self) - n) as f64 / LAST.min(self.decay as i64) as f64;
                down * left.min(1.0)
            };
            let shaped = toned * level;
            // Full stays full, and what is quieter comes up to it.
            let driven = shaped * (1.0 + push) / (1.0 + push * shaped.abs());
            let out = driven * self.gain;
            each(n, out * left, out * right);
        }
    }
}

fn count_of(v: &Voice) -> usize {
    v.attack + v.hold + v.decay
}

/// What takes the step of a saw's corner between two samples away, or it rings.
fn corner(phase: f64, step: f64) -> f64 {
    if phase < step {
        let t = phase / step;
        t + t - t * t - 1.0
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::super::file::{builtin, Sound};
    use super::*;

    fn plan(s: &Sound, set: &[(&str, f64)]) -> Plan {
        let given = set.iter().map(|(n, v)| (n.to_string(), ParamValue::Number(*v))).collect();
        Plan::new(&s.recipe, &s.filled(&EffectParams::new(), &given).unwrap()).unwrap()
    }

    #[test]
    fn logarithms_and_powers_are_right() {
        for i in 0..1000 {
            let turns = i as f64 / 317.0;
            assert!((sine(turns) - (turns * std::f64::consts::TAU).sin()).abs() < 1e-11, "{turns}");
        }
        for v in [0.001, 0.4, 0.75, 1.0, 1.5, 3.7, 20_000.0] {
            assert!((log10(v) - v.log10()).abs() < 1e-14, "{v}");
            for x in [0.0, 0.3, 1.0] {
                assert!((power(v, x) / v.powf(x) - 1.0).abs() < 1e-12, "{v}^{x}");
            }
        }
    }

    #[test]
    fn any_part_of_a_sound_is_the_same_samples() {
        for s in builtin() {
            let p = plan(s, &[]);
            let end = p.length() + 5000;
            let whole = p.run(-300, end);
            assert!(whole.iter().any(|v| v.abs() > 0.001) && whole.iter().all(|v| v.is_finite()), "{}", s.recipe.name);
            assert!(whole[..600].iter().all(|v| *v == 0.0), "{}: silence before it", s.recipe.name);
            for (a, b) in [(0, 100), (17, 4801), (p.length() / 2, p.length() / 2 + 3000), (p.length() - 50, end), (end - 1, end)] {
                assert!(p.run(a, b) == whole[(a + 300) as usize * 2..(b + 300) as usize * 2], "{} from {a} to {b}", s.recipe.name);
            }
            // Far into one that goes on, too.
            if p.samples() > p.length() {
                let far = 1800 * RATE as i64;
                assert!(p.run(far + 700, far + 900) == p.run(far, far + 2000)[1400..1800], "{}", s.recipe.name);
            }
        }
    }

    #[test]
    fn a_heavier_impact_is_lower_and_longer() {
        let s = builtin().iter().find(|s| s.recipe.name == "impact").unwrap();
        let of = |weight: f64| {
            let p = plan(s, &[("weight", weight)]);
            let pcm = p.run(0, p.length());
            // How often it crosses zero in its second tenth of a second tells how high it is.
            let mid: Vec<f32> = pcm[9600 * 2..14_400 * 2].iter().step_by(2).copied().collect();
            (p.length(), mid.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count(), pcm.iter().map(|v| (*v as f64).powi(2)).sum::<f64>())
        };
        let (light, heavy) = (of(0.1), of(1.0));
        assert!(heavy.0 > light.0 * 2 && heavy.1 < light.1 && heavy.2 > light.2 * 2.0, "{light:?} {heavy:?}");
    }

    #[test]
    fn beats_come_when_they_should() {
        let s = builtin().iter().find(|s| s.recipe.name == "heartbeat").unwrap();
        let p = plan(s, &[("every", 0.95)]);
        let pcm = p.run(0, 48_000 * 4);
        let loud = |from: f64| pcm[(from * 48_000.0) as usize * 2..((from + 0.05) * 48_000.0) as usize * 2].iter().fold(0f32, |m, v| m.max(v.abs()));
        for beat in 0..4 {
            let at = beat as f64 * 0.95;
            assert!(loud(at) > 0.3 && loud(at + 0.75) < 0.01, "beat {beat}: {} {}", loud(at), loud(at + 0.75));
        }
    }

    #[test]
    fn what_would_never_end_is_refused() {
        let file = |layer: &str, length: &str| format!("/* tomada sound {{ \"name\": \"x\", \"version\": \"1\", \"description\": \"d\", \"length\": {length}, \"params\": [{{ \"name\": \"p\", \"min\": 0, \"max\": 1, \"default\": 1 }}], \"layers\": [{layer}] }} */");
        let good = r#"{ "source": "sine", "pitch": 100, "level": { "attack": 0, "decay": 1 } }"#;
        assert!(Sound::parse(&file(good, "1")).is_ok());
        for (layer, length, says) in [
            (good, "31", "length is from"),
            (r#"{ "source": "sine", "level": { "attack": 0, "decay": 1 } }"#, "1", "needs a pitch"),
            (r#"{ "source": "noise", "level": { "attack": 20, "decay": 20 } }"#, "1", "at most 30"),
            (r#"{ "source": "noise", "every": 0.001, "level": { "attack": 0, "decay": 0.01 } }"#, "1", "every is from"),
            (r#"{ "source": "noise", "every": 0.1, "level": { "attack": 0, "decay": 1 } }"#, "1", "sound at a time"),
            // Fine as it is, and not with its param at its least.
            (r#"{ "source": "noise", "every": { "param": "p", "low": 0.1, "high": 2 }, "level": { "attack": 0, "decay": 1 } }"#, "1", "with p at 0"),
            (r#"{ "source": "noise", "level": { "attack": 0, "decay": { "param": "q", "low": 0, "high": 1 } } }"#, "1", "no param"),
            (r#"{ "source": "noise", "loud": 1, "level": { "attack": 0, "decay": 1 } }"#, "1", "unknown field"),
        ] {
            let e = Sound::parse(&file(layer, length)).unwrap_err().message;
            assert!(e.contains(says), "{says:?} not in {e:?}");
        }
        assert!(Sound::parse(&file(&[good; 17].join(","), "1")).unwrap_err().message.contains("layers"));
    }
}
