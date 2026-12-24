//! The words of a file's sound, found on this machine: a voice detector
//! finds where somebody speaks, a speech model says what, and each word's
//! edges are moved to where its sound begins and ends.
//!
//! The models are downloaded, kept and run as those of the cutouts are, with
//! the one ONNX Runtime both share: see [`crate::cutout::models`].

pub mod parakeet;
pub mod vad;
pub mod words;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use ort::session::Session;

use crate::contract::{Code, Error, Mark, Result};
use crate::cutout::models::{self, Need, Source};
use crate::memory::{self, Free};
use crate::resample::Resampler;
use words::Word;

/// Speech is recognised at this rate, mono.
pub const RATE: u32 = 16_000;
/// Names everything that decides which words a file has. Another recipe
/// listens to a file anew.
pub const RECIPE: &str = "parakeet-tdt-0.6b-v3 int8 14bad591, silero-vad 4eb44574, tomada 3";
/// Shown with the words, as the model's licence asks.
pub const CREDIT: &str = "Speech recognition: NVIDIA Parakeet TDT 0.6B v3, CC BY 4.0";

macro_rules! parakeet {
    ($file:literal) => {
        concat!("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/14bad591109f9512ad41f964d38c55b3c5d4a67e/", $file)
    };
}

const ENCODER: &str = "parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx";
const DECODER: &str = "parakeet-tdt-0.6b-v3-int8/decoder_joint-model.int8.onnx";
const FEATURES: &str = "parakeet-tdt-0.6b-v3-int8/nemo128.onnx";
const VOCAB: &str = "parakeet-tdt-0.6b-v3-int8/vocab.txt";
const VOICE: &str = "silero-vad/silero_vad.onnx";

static SPEECH: Need = Need {
    tool: "transcribe",
    files: &[
        // The export before this one, at 2b137ccb, gives nonsense on a processor without VNNI:
        // its sums of 8-bit numbers run over.
        Source {
            path: ENCODER,
            url: parakeet!("encoder-model.int8.onnx"),
            sha256: "9aae7296cc0207f48dab8f983a8a359ec21cf7bdc224d0e70af1a817681cc441",
            bytes: 636_386_400,
        },
        Source {
            path: DECODER,
            url: parakeet!("decoder_joint-model.int8.onnx"),
            sha256: "4a4a463225c6fb65618ce2d26b4a38e825a372a170b7dcbc1cd23a3e6d6dc5b0",
            bytes: 23_543_873,
        },
        Source {
            path: FEATURES,
            url: parakeet!("nemo128.onnx"),
            sha256: "52a876971ab68a567d3654ae5790234601146ca2808381204e00fdc5b99a3c07",
            bytes: 138_778,
        },
        Source {
            path: VOCAB,
            url: parakeet!("vocab.txt"),
            sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
            bytes: 93_939,
        },
        Source {
            path: VOICE,
            url: "https://huggingface.co/istupakov/silero-vad-onnx/resolve/4eb445749f1adca3812a6a971e870c7d344d733d/silero_vad.onnx",
            sha256: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
            bytes: 2_204_103,
        },
    ],
    nowhere: "transcribe cannot run its models on this kind of machine",
    offer: "The speech model is not on this machine. To write down what is said Tomada needs a {size} download from huggingface.co and the makers of ONNX Runtime",
    said: AtomicBool::new(false),
};

/// What hears: the two models, or a stand-in for them in tests.
pub trait Ear {
    /// How likely each 32 ms of 16 kHz mono sound are speech, 0 to 1.
    fn voice(&mut self, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<f32>>;
    /// The words of at most half a minute of it, on its own frames.
    fn words(&mut self, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<parakeet::Said>>;
}

/// The models themselves. The large one is loaded when the first speech is found.
pub struct Real {
    dir: std::path::PathBuf,
    voice: Session,
    parakeet: Option<parakeet::Parakeet>,
}

impl Real {
    /// Have the models in place, downloaded if `download` says the user agreed, and open them.
    pub fn open(download: &crate::contract::Agreed, progress: &dyn Fn(f64), cancelled: &dyn Fn() -> bool) -> Result<Real> {
        let dir = models::have(&SPEECH, download, progress, cancelled)?;
        room(memory::free())?;
        models::load(&dir)?;
        Ok(Real { voice: session(&dir, VOICE)?, parakeet: None, dir })
    }
}

/// Memory it takes to listen, in bytes, and how much of that has to be free
/// at once: the rest a computer makes room for by putting out what it does
/// not use, without coming to a stand.
const TAKES: u64 = 1_700_000_000;
const AT_ONCE: u64 = 1_100_000_000;

/// Refuse before the model is loaded into a memory it does not fit in. Past
/// what there is a program gets no error it could tell of: it is ended.
fn room(free: Option<Free>) -> Result<()> {
    let Some(free) = free.filter(|f| f.quick < AT_ONCE || f.at_all < TAKES) else { return Ok(()) };
    let gb = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
    let have = if free.quick < AT_ONCE { free.quick } else { free.at_all };
    Err(Error::new(
        Code::Unsupported,
        format!("there is too little memory free to listen to speech: it takes about {}, and of the {} in this computer {} are free. Nothing was loaded and nothing is lost. Close other programs, a browser first, and call transcribe again", gb(TAKES), gb(free.total), gb(have)),
    ))
}

impl Ear for Real {
    fn voice(&mut self, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<f32>> {
        vad::probabilities(&mut self.voice, audio, cancelled)
    }

    fn words(&mut self, audio: &[f32], cancelled: &dyn Fn() -> bool) -> Result<Vec<parakeet::Said>> {
        if self.parakeet.is_none() {
            self.parakeet = Some(parakeet::Parakeet::load(&self.dir)?);
        }
        let model = self.parakeet.as_mut().expect("just loaded");
        Ok(parakeet::words(&model.tokens(audio, cancelled)?))
    }
}

/// A model of the models folder, on the processor.
fn session(dir: &Path, file: &str) -> Result<Session> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    Session::builder()
        .and_then(|b| b.with_intra_threads(threads))
        // 8-bit sums that cannot run over, on processors without VNNI.
        .and_then(|b| b.with_config_entry("session.x64quantprecision", "1"))
        .and_then(|b| b.commit_from_file(dir.join(file)))
        .map_err(|e| damaged(dir, file).unwrap_or_else(|| failed(&format!("loading {file}"), e)))
}

/// What to say of a file that is no longer what was downloaded. It is deleted.
fn damaged(dir: &Path, file: &str) -> Option<Error> {
    models::damaged(dir, SPEECH.files, SPEECH.tool, file)
}

fn failed(what: &str, e: impl std::fmt::Display) -> Error {
    let said = e.to_string();
    // As ONNX Runtime and the C++ library say it.
    if ["Failed to allocate memory", "bad allocation", "bad_alloc"].iter().any(|s| said.contains(s)) {
        return Error::new(Code::Unsupported, "the memory ran out while listening to speech. What was heard so far is kept: close other programs, a browser first, and call transcribe again, and it goes on from there");
    }
    Error::new(Code::Render, format!("{what}: {said}"))
}

/// Sound listened to at once, in samples: what a cancel can lose.
const PIECE: usize = 120 * RATE as usize;

/// Listens to a file's sound as it is decoded, a piece at a time.
pub struct Listener<'a> {
    ear: &'a mut dyn Ear,
    rate: u32,
    resampler: Option<Resampler>,
    channels: usize,
    /// Decoded stereo not yet passed on, from sample `raw_at` of the file.
    raw: Vec<f32>,
    raw_at: i64,
    /// 16 kHz mono not yet listened to, from sample `at`.
    audio: Vec<f32>,
    at: i64,
    /// Everything before this was listened to in an earlier call.
    skip: i64,
}

impl<'a> Listener<'a> {
    /// `skip`: 16 kHz samples that are done.
    pub fn new(ear: &'a mut dyn Ear, rate: u32, channels: u32, skip: i64) -> Listener<'a> {
        let resampler = (rate != RATE).then(|| Resampler::new(rate, RATE));
        Listener { ear, rate, resampler, channels: channels.max(1) as usize, raw: Vec::new(), raw_at: 0, audio: Vec::new(), at: 0, skip }
    }

    /// The next of the file's samples, all channels interleaved. `piece` is
    /// given each stretch that is done, `first .. end` in 16 kHz samples,
    /// with its words.
    pub fn feed(&mut self, pcm: &[f32], cancelled: &dyn Fn() -> bool, piece: &mut dyn FnMut(i64, i64, Vec<Word>) -> Result<()>) -> Result<()> {
        self.raw.extend(pcm.chunks_exact(self.channels).flat_map(|f| [f.iter().sum::<f32>() / f.len() as f32; 2]));
        self.convert(false);
        while self.audio.len() >= PIECE {
            self.listen(false, cancelled, piece)?;
        }
        Ok(())
    }

    /// The file has ended.
    pub fn end(&mut self, cancelled: &dyn Fn() -> bool, piece: &mut dyn FnMut(i64, i64, Vec<Word>) -> Result<()>) -> Result<()> {
        self.convert(true);
        while !self.audio.is_empty() {
            self.listen(true, cancelled, piece)?;
        }
        Ok(())
    }

    /// Passes on what the decoded sound is enough for.
    fn convert(&mut self, last: bool) {
        let have = self.raw_at + self.raw.len() as i64 / 2;
        let from = self.at + self.audio.len() as i64;
        let Some(r) = &mut self.resampler else {
            self.audio.extend(self.raw.chunks_exact(2).map(|f| f[0]));
            (self.raw_at, self.raw) = (have, Vec::new());
            self.pass();
            return;
        };
        // A second at a time, so that little is worked out twice.
        let mut to = from;
        while r.needs(to, to + RATE as i64).1 <= have {
            to += RATE as i64;
        }
        if last {
            let rate = self.rate as i64;
            to = to.max((have * RATE as i64 + rate - 1) / rate);
        }
        if to > from {
            let out = r.run(&self.raw, self.raw_at, from, to);
            self.audio.extend(out.chunks_exact(2).map(|f| f[0]));
            let keep = r.needs(to, to + 1).0.max(self.raw_at);
            self.raw.drain(..((keep - self.raw_at) as usize * 2).min(self.raw.len()));
            self.raw_at = keep;
        }
        self.pass();
    }

    /// Lets go of what an earlier call listened to.
    fn pass(&mut self) {
        let done = (self.skip - self.at).clamp(0, self.audio.len() as i64);
        self.audio.drain(..done as usize);
        self.at += done;
    }

    /// Listens to one piece, up to a pause where there is one.
    fn listen(&mut self, last: bool, cancelled: &dyn Fn() -> bool, piece: &mut dyn FnMut(i64, i64, Vec<Word>) -> Result<()>) -> Result<()> {
        let rules = vad::Rules::default();
        let most = rules.max_speech_ms * RATE as usize / 1000;
        let len = self.audio.len().min(PIECE);
        let audio = &self.audio[..len];
        let more = !(last && len == self.audio.len());
        let voice = self.ear.voice(audio, cancelled)?;
        let mut spoken = vad::stretches(&voice, len, &rules, more);
        let mut until = len;
        if more {
            // Speech that goes on past the piece is heard with the next one, and so is the last half
            // second: a word may begin there too softly to be noticed yet.
            let hold = RATE as usize / 2;
            let mut upto = len - hold.min(len / 2);
            if spoken.last().is_some_and(|s| s.1 > upto && s.0 > 0) {
                // With a little of the quiet before it.
                upto = (spoken.pop().expect("there is one").0).saturating_sub(RATE as usize / 5).max(1);
            }
            until = upto.max(spoken.last().map_or(0, |s| s.1));
        }
        let mut out: Vec<Word> = Vec::new();
        for (a, b) in vad::windows(&spoken, most) {
            out.extend(hear(self.ear, audio, &voice, &spoken, (a, b), AGAIN, cancelled)?);
        }
        words::snap(&mut out, audio, RATE as usize);
        let first = self.at;
        for w in &mut out {
            (w.start, w.end) = (w.start + first as usize, w.end + first as usize);
        }
        self.audio.drain(..until);
        self.at += until as i64;
        piece(first, self.at, out)
    }
}

/// How often a stretch without words is listened to again, and how much
/// speech it has to hold, in samples.
const AGAIN: usize = 3;
const UNHEARD: usize = RATE as usize;

/// The words the model gives for `a .. b` when it is asked once.
fn once(ear: &mut dyn Ear, audio: &[f32], (a, b): (usize, usize), cancelled: &dyn Fn() -> bool) -> Result<Vec<Word>> {
    // An error, never fewer words: what is kept of a piece is all of it.
    if cancelled() {
        return Err(Error::new(Code::Cancelled, "cancelled: what was heard so far is kept, and the next call goes on from there"));
    }
    let per = parakeet::FRAME_SECONDS * RATE as f64;
    let word = |w: parakeet::Said| {
        let start = (a + (w.first as f64 * per) as usize).min(b);
        Word { text: w.text, start, end: (a + (w.end as f64 * per) as usize).min(b).max(start + 1), sure: w.sure }
    };
    Ok(ear.words(&audio[a..b], cancelled)?.into_iter().map(word).collect())
}

/// How sure the model was of all these words together: the mean of the
/// logarithms, 0 for certain.
fn surety(words: &[Word]) -> f32 {
    if words.is_empty() { f32::NEG_INFINITY } else { words.iter().map(|w| w.sure.max(0.01).ln()).sum::<f32>() / words.len() as f32 }
}

/// Words that are guesses, most of them. Speech that is hard to hear, with
/// music or two voices, stays above this; what falls below is speech the
/// model took for another language and spelled as that.
fn unsure(words: &[Word]) -> bool {
    words.len() >= 5 && surety(words) < -0.3
}

/// The words of `a .. b` the model is surest of: those it gave, or when it
/// also hears what was said in the ten seconds before, which often keeps it
/// in the language, or phrase by phrase.
fn surest(ear: &mut dyn Ear, audio: &[f32], spoken: &[(usize, usize)], (a, b): (usize, usize), first: Vec<Word>, cancelled: &dyn Fn() -> bool) -> Result<Vec<Word>> {
    let mut tries = Vec::new();
    if let Some(earlier) = spoken.iter().map(|s| s.0).find(|s| *s < a && a - s <= 10 * RATE as usize) {
        let mut words = once(ear, audio, (earlier, b), cancelled)?;
        words.retain(|w| w.start + RATE as usize / 10 >= a);
        tries.push(words);
    }
    let phrases: Vec<(usize, usize)> = spoken.iter().filter(|s| s.0 >= a && s.1 <= b).copied().collect();
    if phrases.len() > 1 {
        let mut words = Vec::new();
        for phrase in phrases {
            words.extend(once(ear, audio, phrase, cancelled)?);
        }
        tries.push(words);
    }
    // One that is sure because it says little is no better.
    tries.retain(|t| t.len() * 10 >= first.len() * 7);
    tries.push(first);
    Ok(tries.into_iter().max_by(|x, y| surety(x).total_cmp(&surety(y))).expect("the first is there"))
}

/// The words of `a .. b`. The model can fall silent in the middle of speech,
/// most often when it is let in on half a word, and say nothing up to the
/// end. Asked again from another place it hears the same speech well. So
/// where a second or more of speech has no word it is asked again, about
/// that alone.
fn hear(ear: &mut dyn Ear, audio: &[f32], voice: &[f32], spoken: &[(usize, usize)], (a, b): (usize, usize), again: usize, cancelled: &dyn Fn() -> bool) -> Result<Vec<Word>> {
    let mut out = once(ear, audio, (a, b), cancelled)?;
    if again == 0 {
        return Ok(out);
    }
    if again == AGAIN && unsure(&out) {
        out = surest(ear, audio, spoken, (a, b), out, cancelled)?;
    }
    let edges = std::iter::once(a).chain(out.iter().map(|w| w.end)).zip(out.iter().map(|w| w.start).chain([b]));
    let holes: Vec<(usize, usize)> = edges.collect();
    for (from, to) in holes {
        // The speech in the hole.
        let mut parts: Vec<(usize, usize)> = spoken.iter().map(|s| (s.0.max(from), s.1.min(to))).filter(|p| p.0 + RATE as usize / 2 < p.1).collect();
        if parts.iter().map(|p| p.1 - p.0).sum::<usize>() < UNHEARD {
            continue;
        }
        if let [(x, y)] = parts[..] {
            // The same again would be as silent: in two, where it is least like speech.
            if x < a + RATE as usize / 4 && y + RATE as usize / 4 > b {
                let (first, last) = ((x + (y - x) / 4).div_ceil(vad::HOP), (y - (y - x) / 4) / vad::HOP);
                let Some(cut) = (first..last.min(voice.len())).min_by(|i, j| voice[*i].total_cmp(&voice[*j])) else { continue };
                parts = vec![(x, cut * vad::HOP), (cut * vad::HOP, y)];
            }
        }
        for part in parts {
            let mut more = hear(ear, audio, voice, spoken, part, again - 1, cancelled)?;
            // Of a moment on its own, such as a second voice under the first, the model makes things up.
            if part.1 - part.0 < 2 * RATE as usize {
                more.retain(|w| w.sure >= 0.5);
            }
            out.extend(more);
        }
    }
    out.sort_by_key(|w| w.start);
    Ok(out)
}

/// Sounds people make while they think, as models write them, that are a word in no language it knows.
const FILLERS: &[&str] = &["uh", "uhh", "uhm", "umm", "erm", "hmm", "mmm", "äh", "ähm", "öh", "öhm", "euh", "ehm"];
/// Those that are words elsewhere, such as um in German and Portuguese and
/// er in German, Dutch and Danish: fillers only where the speech is English.
const ENGLISH_FILLERS: &[&str] = &["um", "er", "ah", "eh", "hm", "mm", "mhm"];
/// Common words of English that are none of the other languages, and common words of those.
const ENGLISH: &[&str] = &["the", "and", "that", "you", "this", "with", "have", "it's", "i'm", "they", "what", "because", "from", "there"];
const OTHERS: &[&str] = &["und", "ist", "nicht", "ich", "das", "der", "ein", "zu", "que", "não", "uma", "para", "é", "da", "os", "het", "een", "niet", "ik", "og", "det", "ikke", "jeg", "en", "de", "van", "sie", "wir", "es"];

/// What to say of each word beside what it is: a filler, a word broken off,
/// or one said again at once.
pub fn marks(words: &[Word]) -> Vec<Option<Mark>> {
    let bare: Vec<String> = words.iter().map(|w| w.text.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string()).collect();
    // Known to be English by the words around it, and not only likely.
    let english = |i: usize| {
        let around = &bare[i.saturating_sub(20)..(i + 21).min(bare.len())];
        let of = |list: &[&str]| around.iter().filter(|w| list.contains(&w.as_str())).count();
        of(ENGLISH) >= 3 && of(ENGLISH) > 3 * of(OTHERS)
    };
    (0..words.len())
        .map(|i| {
            let word = bare[i].as_str();
            let next = words.get(i + 1);
            if FILLERS.contains(&word) || ENGLISH_FILLERS.contains(&word) && english(i) {
                Some(Mark::Filler)
            } else if words[i].text.ends_with(['-', '–', '—']) {
                Some(Mark::BrokenOff)
            } else if next.is_some_and(|n| bare[i + 1] == word && n.start.saturating_sub(words[i].end) < RATE as usize) {
                Some(Mark::Repeat)
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: usize, end: usize) -> Word {
        Word { text: text.into(), start, end, sure: 1.0 }
    }

    #[test]
    fn fillers_repeats_and_broken_words_are_marked() {
        let s = RATE as usize;
        let said = [word("Uhm,", 0, 100), word("I", 200, 300), word("I", 400, 500), word("wan-", 600, 700), word("want", 800, 900), word("it.", s, s + 10), word("It", 3 * s, 3 * s + 10)];
        let m = marks(&said);
        assert_eq!(m, [Some(Mark::Filler), Some(Mark::Repeat), None, Some(Mark::BrokenOff), None, None, None], "a repeat after a pause is another sentence");
    }

    #[test]
    fn a_word_of_another_language_is_no_filler() {
        let marked = |text: &str| marks(&text.split(' ').enumerate().map(|(i, w)| word(w, i * 9000, i * 9000 + 8000)).collect::<Vec<_>>()).iter().filter(|m| **m == Some(Mark::Filler)).count();
        assert_eq!(marked("Er sagt, es ist nicht um neun, und ich bin um zehn da."), 0);
        assert_eq!(marked("Isso é um dia que não tem um fim."), 0);
        assert_eq!(marked("Er is een man die niet komt."), 0);
        // Too little to know the language by.
        assert_eq!(marked("Um dois três."), 0);
        assert_eq!(marked("Um, I think that er this is what you have, uh, and they know."), 3);
        assert_eq!(marked("Ich, äh, bin um zehn da, und das ist, ähm, gut."), 2);
    }

    /// Hears speech where the sound is loud, and one word in each window.
    struct Loud(usize);
    impl Ear for Loud {
        fn voice(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> Result<Vec<f32>> {
            Ok(audio.chunks(512).map(|c| if c.iter().any(|v| v.abs() > 0.1) { 0.9 } else { 0.0 }).collect())
        }
        fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> Result<Vec<parakeet::Said>> {
            self.0 += 1;
            Ok(vec![parakeet::Said { text: format!("w{}", self.0), first: 0, end: audio.len() / 1280, sure: 0.5 }])
        }
    }

    fn listen(rate: u32, channels: u32, pcm: &[f32], chunk: usize, skip: i64) -> Vec<(i64, i64, Vec<Word>)> {
        let mut ear = Loud(0);
        let mut out = Vec::new();
        let mut l = Listener::new(&mut ear, rate, channels, skip);
        let mut keep = |a, b, w| Ok(out.push((a, b, w)));
        pcm.chunks(chunk).for_each(|c| l.feed(c, &|| false, &mut keep).unwrap());
        l.end(&|| false, &mut keep).unwrap();
        out
    }

    /// A long file is heard in pieces that meet, never inside a phrase; a
    /// call that goes on from the first piece gives the others the same.
    #[test]
    fn pieces_meet_between_phrases_and_can_be_gone_on_from() {
        let rate = 24000;
        // Twelve seconds of sound in every fifteen, the second phrase of each minute across a piece's end somewhere.
        let pcm: Vec<f32> = (0..rate as usize * 300).flat_map(|n| if (n / rate as usize) % 15 < 12 { [((n * 7919 % 101) as f32 / 101.0 - 0.5); 2] } else { [0.0; 2] }).collect();
        let all = listen(rate, 2, &pcm, 9000, 0);
        assert!(all.len() >= 3, "{}", all.len());
        assert_eq!((all[0].0, all.last().unwrap().1), (0, 300 * RATE as i64));
        assert!(all.windows(2).all(|p| p[0].1 == p[1].0));
        let words: Vec<&Word> = all.iter().flat_map(|p| &p.2).collect();
        assert_eq!(words.len(), 20);
        for (i, w) in words.iter().enumerate() {
            let at = i as f64 * 15.0;
            assert!((w.start as f64 / RATE as f64 - at).abs() < 0.05 && (w.end as f64 / RATE as f64 - at - 12.0).abs() < 0.1, "{i}: {w:?}");
        }
        let on = listen(rate, 2, &pcm, 5000, all[0].1);
        let times = |p: &[(i64, i64, Vec<Word>)]| p.iter().flat_map(|p| p.2.iter().map(|w| (w.start, w.end))).collect::<Vec<_>>();
        assert_eq!(on[0].0, all[0].1);
        assert_eq!(times(&on), times(&all[1..]));
        // At the model's own rate nothing is converted.
        assert!(listen(RATE, 1, &[0.0; 1000], 300, 0).iter().all(|p| p.2.is_empty()));
    }

    /// A word that begins just before a piece ends is heard whole, with the next.
    #[test]
    fn a_word_across_the_end_of_a_piece_is_whole() {
        for early in [20, 60, 100, 180, 240, 300, 450, 520, 700] {
            let start = PIECE - early * RATE as usize / 1000;
            let pcm: Vec<f32> = (0..PIECE + 3 * RATE as usize).map(|n| if (start..start + 9600).contains(&n) || (80_000..90_000).contains(&n) { 0.3 } else { 0.0 }).collect();
            let all = listen(RATE, 1, &pcm, 9000, 0);
            let words: Vec<&Word> = all.iter().flat_map(|p| &p.2).collect();
            assert_eq!(words.len(), 2, "{early} ms: {words:?}");
            assert!(words[1].start.abs_diff(start) <= 800 && words[1].end.abs_diff(start + 9600) <= 1600, "{early} ms: {words:?}, not {start}");
            assert!(all.windows(2).all(|p| p[0].1 == p[1].0));
        }
    }

    /// Says nothing at all when it is let in on speech that has begun, as the model can.
    struct Shy;
    impl Ear for Shy {
        fn voice(&mut self, audio: &[f32], c: &dyn Fn() -> bool) -> Result<Vec<f32>> {
            Loud(0).voice(audio, c)
        }
        fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> Result<Vec<parakeet::Said>> {
            if audio.len() > 6 * RATE as usize {
                return Ok(Vec::new());
            }
            Ok(vec![parakeet::Said { text: "heard".into(), first: 0, end: audio.len() / 1280, sure: 0.5 }])
        }
    }

    #[test]
    fn speech_without_words_is_listened_to_again() {
        let s = RATE as usize;
        // Three phrases of 4 s heard in one window, then one of 9 s.
        let loud = |n: usize| (n < 15 * s && n % (5 * s) < 4 * s) || (24 * s..33 * s).contains(&n);
        let audio: Vec<f32> = (0..35 * s).map(|n| if loud(n) { 0.3 } else { 0.0 }).collect();
        let voice = Shy.voice(&audio, &|| false).unwrap();
        let spoken = vad::stretches(&voice, audio.len(), &vad::Rules::default(), false);
        let near = |w: &Word, at: usize| w.start.abs_diff(at * s) < s / 10;
        let three = hear(&mut Shy, &audio, &voice, &spoken, (0, 15 * s), AGAIN, &|| false).unwrap();
        assert!(three.len() == 3 && near(&three[0], 0) && near(&three[1], 5) && near(&three[2], 10), "{three:?}");
        // Without a pause it is cut in two, and nothing is asked for ever.
        let long = hear(&mut Shy, &audio, &voice, &spoken, spoken[3], AGAIN, &|| false).unwrap();
        assert!(long.len() >= 2 && near(&long[0], 24) && long.windows(2).all(|w| w[0].end <= w[1].start), "{long:?}");
        assert_eq!(hear(&mut Shy, &audio, &voice, &spoken, spoken[3], AGAIN, &|| true).unwrap_err().code, Code::Cancelled);
        assert!(hear(&mut Shy, &audio, &voice, &spoken, spoken[3], 0, &|| false).unwrap().is_empty());
    }

    /// Guesses, in the wrong language, unless it heard what was said before.
    struct Slips(Vec<usize>);
    impl Ear for Slips {
        fn voice(&mut self, audio: &[f32], c: &dyn Fn() -> bool) -> Result<Vec<f32>> {
            Loud(0).voice(audio, c)
        }
        fn words(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> Result<Vec<parakeet::Said>> {
            self.0.push(audio.len() / RATE as usize);
            let good = audio.len() > 13 * RATE as usize;
            let one = |i: usize| parakeet::Said { text: if good { "auf" } else { "of" }.into(), first: i * 12, end: i * 12 + 5, sure: if good { 0.95 } else { 0.4 } };
            Ok((0..audio.len() / 1280 / 12).map(one).collect())
        }
    }

    #[test]
    fn guesses_are_listened_to_again_with_what_was_said_before() {
        let s = RATE as usize;
        let audio: Vec<f32> = (0..32 * s).map(|n| if n % (4 * s) < 3 * s { 0.3 } else { 0.0 }).collect();
        let voice = Loud(0).voice(&audio, &|| false).unwrap();
        let spoken = vad::stretches(&voice, audio.len(), &vad::Rules::default(), false);
        let (from, to) = (spoken[3].0, spoken[5].1);
        let mut ear = Slips(Vec::new());
        let words = hear(&mut ear, &audio, &voice, &spoken, (from, to), AGAIN, &|| false).unwrap();
        assert!(words.len() >= 8 && words.iter().all(|w| w.text == "auf" && w.start + s / 10 >= from && w.end <= to), "{words:?}");
        assert_eq!(ear.0[..2], [11, 19], "itself, and with the ten seconds before");
        // With nothing before it, the guesses stay, and nothing is asked for ever.
        let mut ear = Slips(Vec::new());
        assert!(hear(&mut ear, &audio, &voice, &spoken, (spoken[0].0, spoken[1].1), AGAIN, &|| false).unwrap().iter().all(|w| w.text == "of"));
        assert!(ear.0.len() <= 3, "{:?}", ear.0);
    }

    #[test]
    fn memory_that_runs_out_is_said_in_words() {
        assert!(failed("running", "BFCArena::AllocateRawInternal Failed to allocate memory for requested buffer of size 65536000").message.contains("What was heard so far is kept"));
        assert_eq!(failed("running", "no such node").message, "running: no such node");
    }

    #[test]
    fn too_little_memory_is_said_before_anything_is_loaded() {
        let gb = |n: f64| (n * 1e9) as u64;
        let of = |quick: f64, at_all: f64| room(Some(Free { quick: gb(quick), at_all: gb(at_all), total: gb(8.0) }));
        assert!(of(4.0, 9.0).is_ok() && of(1.2, 3.0).is_ok() && room(None).is_ok());
        for (quick, at_all, says) in [(0.6, 6.0, "0.6 GB are free"), (1.2, 1.4, "1.4 GB are free")] {
            let e = of(quick, at_all).unwrap_err();
            assert!(e.code == Code::Unsupported && e.message.contains(says) && e.message.contains("8.0 GB in this computer"), "{e}");
        }
    }
}
