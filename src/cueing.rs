//! Cues made of spoken words: which words stand on screen together, how they
//! break into lines, and from when to when.
//!
//! Every way to divide a run of speech is weighed at once, not one cue after
//! the other: a cue best ends with a sentence, then at a comma or where the
//! speaker draws breath, never after a word that leans on the next one, and
//! stays for a second at least. Times are whole thousandths of a second.

/// Seconds a cue is on screen: at least, and at most of speech.
const LEAST: i64 = 1000;
const MOST: i64 = 6000;
/// A pause this long always ends a cue, and a shorter one when words come a few at a time.
const PAUSE: i64 = 1200;
const SHORT_PAUSE: i64 = 700;
/// How long a cue stays after its last word, and a gap to the next too short to see.
const LINGER: i64 = 250;
const FLICKER: i64 = 250;
/// No word takes longer: over music the end of one can be put seconds late.
const LONGEST_WORD: i64 = 1500;

pub struct Word {
    pub text: String,
    pub start: i64,
    pub end: i64,
    /// Words of another place never share a cue: the group of their clip.
    pub place: usize,
}

pub struct Rules {
    /// Characters in a line at most, and how wide it may be drawn.
    pub line: usize,
    pub width: f64,
    /// Words at a time at most, all in one line. None: two lines, as they fit.
    pub words: Option<usize>,
    /// Where each place begins and ends, for those whose cues stay inside.
    pub places: Vec<Option<(i64, i64)>>,
    /// The end of the film.
    pub end: i64,
}

/// A cue, of the words `first .. until` of those given.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub text: String,
    pub start: i64,
    pub end: i64,
    pub first: usize,
    pub until: usize,
}

/// Words that lean on the next one: no line ends with them if another break will do.
const LEANING: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "at", "and", "or", "but", "with", "for", "from", "by", "as", "if", "so", "my", "your", "his", "her", "its", "our", "their", "is", "are", "was", "were", "i", "we", "you", "he", "she", "they", "that", "this", "not", "very",
    "der", "die", "das", "ein", "eine", "und", "zu", "mit", "le", "la", "les", "de", "du", "des", "un", "une", "et", "el", "los", "las", "y", "il", "e", "o", "het", "een", "en", "van",
];
/// Words that begin a part of a sentence: a good place to break is before them.
const BEGINNING: &[&str] = &["and", "but", "or", "because", "so", "which", "who", "when", "where", "while", "if", "then", "und", "aber", "weil", "dass", "et", "mais", "que", "y", "pero", "porque", "maar", "omdat"];
/// Ends in a dot and ends no sentence.
const SHORTENED: &[&str] = &["mr.", "mrs.", "ms.", "dr.", "st.", "prof.", "e.g.", "i.e.", "vs.", "no."];

/// The end of a sentence.
pub fn ends(word: &str) -> bool {
    let bare = word.trim_end_matches(['"', '\'', '”', '’', '»', ')']);
    bare.ends_with(['.', '?', '!', '…']) && !SHORTENED.contains(&bare.to_lowercase().as_str())
}

/// What a break after word `i` costs: nothing where a sentence ends.
fn broken_after(words: &[Word], i: usize) -> f64 {
    let word = &words[i];
    if ends(&word.text) {
        return 0.0;
    }
    let pause = words.get(i + 1).map_or(i64::MAX, |n| n.start - spoken(word));
    let mut cost = match pause {
        _ if word.text.ends_with([',', ';', ':', '–', '—']) => 3.0,
        300.. => 5.0,
        150.. => 10.0,
        _ => 16.0,
    };
    let bare = |w: &Word| -> String { w.text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() };
    if cost > 4.0 && words.get(i + 1).is_some_and(|n| BEGINNING.contains(&bare(n).as_str())) {
        cost *= 0.5;
    }
    if LEANING.contains(&bare(word).as_str()) {
        cost += 8.0;
    }
    cost
}

/// When a word was said to its end.
fn spoken(w: &Word) -> i64 {
    w.end.min(w.start + LONGEST_WORD)
}

/// How wide each word is drawn, and a space.
struct Ruler {
    chars: Vec<usize>,
    wide: Vec<f64>,
    space: f64,
}

impl Ruler {
    fn fits(&self, a: usize, b: usize, rules: &Rules) -> bool {
        let gaps = b - a - 1;
        // A word too long for any line has one of its own.
        gaps == 0 || self.length(a, b) <= rules.line && self.wide[a..b].iter().sum::<f64>() + self.space * gaps as f64 <= rules.width
    }

    fn length(&self, a: usize, b: usize) -> usize {
        self.chars[a..b].iter().sum::<usize>() + b - a - 1
    }
}

/// The lines of the words `a .. b`: where the second begins, or `b` for one
/// line, and what they cost. None when they do not fit.
fn lines(words: &[Word], ruler: &Ruler, rules: &Rules, a: usize, b: usize) -> Option<(usize, f64)> {
    if ruler.fits(a, b, rules) {
        return Some((b, 0.0));
    }
    if rules.words.is_some() {
        return None;
    }
    let one = |m: usize| {
        let (first, second) = (ruler.length(a, m) as f64, ruler.length(m, b) as f64);
        // Even lines, and rather the longer one below.
        let uneven = (first - second).abs() + if first > second { 2.0 } else { 0.0 };
        (m, broken_after(words, m - 1) * 0.6 + 8.0 * uneven / rules.line as f64)
    };
    (a + 1..b).filter(|m| ruler.fits(a, *m, rules) && ruler.fits(*m, b, rules)).map(one).min_by(|x, y| x.1.total_cmp(&y.1))
}

/// Cues for `words`, which are in order of time. None lies over a stretch of
/// `taken`, in order too, and a word said there is left out. `measure` gives
/// the width of a text as it is drawn.
pub fn make(words: &[Word], taken: &[(i64, i64)], rules: &Rules, measure: &mut dyn FnMut(&str) -> f64) -> Vec<Made> {
    let free = |w: &Word| !taken.iter().any(|t| (t.0..t.1).contains(&((w.start + w.end) / 2)));
    let pause = if rules.words.is_some() { SHORT_PAUSE } else { PAUSE };
    let mut out: Vec<Made> = Vec::new();
    let mut first = 0;
    while first < words.len() {
        if !free(&words[first]) {
            first += 1;
            continue;
        }
        // A run: no long pause, no other place and nothing taken in it.
        let mut until = first + 1;
        while until < words.len() {
            let (a, b) = (&words[until - 1], &words[until]);
            if b.start - spoken(a) >= pause || a.place != b.place || !free(b) || taken.iter().any(|t| t.0 >= (a.start + a.end) / 2 && t.0 < b.end) {
                break;
            }
            until += 1;
        }
        divide(&words[first..until], rules, measure, &mut |a, b, text| out.push(Made { text, start: words[first + a].start, end: spoken(&words[first + b - 1]), first: first + a, until: first + b }));
        first = until;
    }
    times(&mut out, words, taken, rules);
    out
}

/// Divides one run where that costs least all in all.
fn divide(words: &[Word], rules: &Rules, measure: &mut dyn FnMut(&str) -> f64, each: &mut dyn FnMut(usize, usize, String)) {
    let ruler = Ruler { chars: words.iter().map(|w| w.text.chars().count()).collect(), wide: words.iter().map(|w| measure(&w.text)).collect(), space: measure("n n") - measure("nn") };
    let n = words.len();
    // For each end: the least cost up to there, where its last cue begins and that one's second line.
    let mut best: Vec<(f64, usize, usize)> = vec![(0.0, 0, 0)];
    for b in 1..=n {
        let mut least = (f64::INFINITY, b - 1, b);
        for a in (0..b).rev() {
            let speech = spoken(&words[b - 1]) - words[a].start;
            if b - a > 1 && (speech > MOST || rules.words.is_some_and(|w| b - a > w)) {
                break;
            }
            let Some((second, mut cost)) = lines(words, &ruler, rules, a, b) else { break };
            cost += 5.0 + if b < n { broken_after(words, b - 1) } else { 0.0 };
            // A sentence that begins in a cue should end there too.
            let whole = b == n || ends(&words[b - 1].text);
            cost += words[a..b - 1].iter().filter(|w| ends(&w.text)).count() as f64 * if whole { 4.0 } else { 20.0 };
            match rules.words {
                // As many as there may be, but for the last.
                Some(w) => cost += 2.0 * (w - (b - a)) as f64 + if w > 1 && b - a == 1 { 4.0 } else { 0.0 },
                None => {
                    let shown = words.get(b).map_or(i64::MAX, |next| next.start - words[a].start);
                    if shown < LEAST {
                        cost += 60.0 + (LEAST - shown) as f64 / 20.0;
                    }
                    if ruler.length(a, b) < 12 {
                        cost += 6.0;
                    }
                }
            }
            if best[a].0 + cost < least.0 {
                least = (best[a].0 + cost, a, second);
            }
        }
        best.push(least);
    }
    let (mut cues, mut b) = (Vec::new(), n);
    while b > 0 {
        let (_, a, second) = best[b];
        cues.push((a, second, b));
        b = a;
    }
    let text = |a: usize, b: usize| words[a..b].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    for (a, second, b) in cues.into_iter().rev() {
        each(a, b, if second < b { format!("{}\n{}", text(a, second), text(second, b)) } else { text(a, b) });
    }
}

/// From when to when each cue shows: from its first word to a little after
/// its last, for a second at least where there is room, and never over the
/// next one or what is taken.
fn times(cues: &mut Vec<Made>, words: &[Word], taken: &[(i64, i64)], rules: &Rules) {
    for i in 0..cues.len() {
        let place = rules.places.get(words[cues[i].first].place).copied().flatten().unwrap_or((0, rules.end));
        let (start, spoken) = (cues[i].start, cues[i].end);
        let next = cues.get(i + 1).map_or(i64::MAX, |n| n.start);
        let middle = (start + spoken) / 2;
        let ahead = taken.iter().map(|t| t.0).find(|t| *t > middle).unwrap_or(i64::MAX);
        let room = next.min(ahead).min(place.1.max(start + 1));
        let mut end = spoken + LINGER;
        if rules.words.is_none() {
            end = end.max(start + LEAST);
        }
        if room - end < FLICKER {
            end = room;
        }
        let behind = taken.iter().map(|t| t.1).rfind(|t| *t <= middle).unwrap_or(0);
        let floor = behind.max(place.0).max(if i > 0 { cues[i - 1].end } else { 0 });
        let mut from = start.max(floor);
        if rules.words.is_none() && end - from < LEAST {
            // A moment early is better than too short to read.
            from = from.min((end - LEAST).max(from - 300)).max(floor);
        }
        (cues[i].start, cues[i].end) = (from, end);
    }
    cues.retain(|c| c.end > c.start);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over music the end of a word can be put where the next one begins.
    #[test]
    fn a_word_that_ends_late_hides_no_pause() {
        let word = |text: &str, start, end| Word { text: text.into(), start, end, place: 0 };
        let words = [word("Hold", 1000, 1300), word("on", 1350, 5000), word("we", 5050, 5350), word("go", 5400, 5700)];
        let texts: Vec<String> = cut(&words, &[], &rules(40)).into_iter().map(|c| c.text).collect();
        assert_eq!(texts, ["Hold on", "we go"]);
    }

    /// A pause too short to end a cue still says where its lines break, also behind a word that ends late.
    #[test]
    fn a_line_breaks_at_a_pause_behind_a_word_that_ends_late() {
        let mut words = said("blue cars pass slow near home");
        assert_eq!(cut(&words, &[], &rules(20))[0].text, "blue cars pass\nslow near home");
        // Said from 1350 on: it ends by 2850 at the latest, so 450 ms are quiet and not 50.
        words[1].end = 3250;
        for w in &mut words[2..] {
            (w.start, w.end) = (w.start + 1600, w.end + 1600);
        }
        assert_eq!(words[2].start, 3300);
        assert_eq!(cut(&words, &[], &rules(20))[0].text, "blue cars\npass slow near home");
    }

    /// Words of a text, 300 ms each and 50 ms apart; `|` is a pause of half a second, `||` one of two.
    fn said(text: &str) -> Vec<Word> {
        let mut at = 1000;
        let mut out = Vec::new();
        for w in text.split(' ') {
            match w {
                "|" => at += 500,
                "||" => at += 2000,
                _ => {
                    out.push(Word { text: w.into(), start: at, end: at + 300, place: 0 });
                    at += 350;
                }
            }
        }
        out
    }

    fn rules(line: usize) -> Rules {
        Rules { line, width: f64::INFINITY, words: None, places: vec![None, None], end: 1_000_000 }
    }

    fn cut(words: &[Word], taken: &[(i64, i64)], rules: &Rules) -> Vec<Made> {
        let made = make(words, taken, rules, &mut |t| t.chars().count() as f64);
        for c in &made {
            assert!(c.start < c.end && c.end <= rules.end, "{c:?}");
            assert!(!taken.iter().any(|t| c.start < t.1 && c.end > t.0), "{c:?} is over {taken:?}");
            let lines: Vec<&str> = c.text.split('\n').collect();
            assert!(lines.len() <= if rules.words.is_some() { 1 } else { 2 });
            assert!(lines.iter().all(|l| l.chars().count() <= rules.line || !l.contains(' ')), "{c:?}");
        }
        assert!(made.windows(2).all(|w| w[0].end <= w[1].start), "{made:?}");
        made
    }

    fn texts(made: &[Made]) -> Vec<&str> {
        made.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn cues_end_where_a_person_would_end_them() {
        let talk = said("I only can get this function because all the people that preceded me did an excellent job, and we have built up a lot of expertise in the European Astronaut Corps. We have our own transportation vehicle.");
        let made = cut(&talk, &[], &rules(40));
        assert_eq!(
            texts(&made),
            [
                "I only can get this function",
                "because all the people that preceded\nme did an excellent job,",
                "and we have built up a lot of expertise\nin the European Astronaut Corps.",
                "We have our own transportation vehicle."
            ]
        );
        // Every word, once.
        assert_eq!(made.iter().map(|c| c.until - c.first).sum::<usize>(), talk.len());
    }

    #[test]
    fn a_cue_is_long_enough_to_read_and_goes_with_the_speech() {
        let made = cut(&said("Yes. || Go! | Go now, Mr. Smith. || No."), &[], &rules(38));
        assert_eq!(texts(&made), ["Yes.", "Go! Go now, Mr. Smith.", "No."]);
        assert!(made.iter().all(|c| c.end - c.start >= 1000), "{made:?}");
        assert_eq!(made[0].start, 1000);
        // Nothing is left on screen for long after it was said.
        assert_eq!(made[1].end, 1000 + 350 + 2000 + 5 * 350 + 500 - 50 + LINGER);
        let mut late = said("Bye.");
        late[0].end = 9000;
        assert_eq!(cut(&late, &[], &rules(38))[0].end, 1000 + LONGEST_WORD + LINGER);
        // Up to the end of the film and no further.
        let end = cut(&said("Bye."), &[], &Rules { end: 1500, ..rules(38) });
        assert_eq!((end[0].start, end[0].end), (700, 1500));
    }

    #[test]
    fn a_few_words_at_a_time() {
        let w = |n| Rules { words: Some(n), ..rules(20) };
        let talk = said("So this is it, and we go on from here.");
        assert_eq!(texts(&cut(&talk, &[], &w(3))), ["So this", "is it,", "and we go", "on from here."]);
        let one = cut(&talk, &[], &w(1));
        assert_eq!(one.len(), talk.len());
        // Each stays until the next.
        assert!(one.windows(2).all(|p| p[0].end == p[1].start));
    }

    #[test]
    fn what_is_there_stays_free_and_places_do_not_mix() {
        let talk = said("one two three four five six seven eight nine ten");
        // From inside the third word to inside the seventh.
        let made = cut(&talk, &[(1800, 3250)], &rules(38));
        assert_eq!(texts(&made), ["one two", "seven eight nine ten"]);
        assert!(cut(&talk, &[(0, 60_000)], &rules(38)).is_empty());
        let mut two = said("one two three four");
        two[2].place = 1;
        two[3].place = 1;
        let made = cut(&two, &[], &Rules { places: vec![Some((900, 1650)), Some((1650, 2400))], ..rules(38) });
        assert_eq!(texts(&made), ["one two", "three four"]);
        assert_eq!((made[0].end, made[1].start, made[1].end), (1650, 1650, 2400));
    }

    /// A line is held to what the canvas has room for, and long words are not lost.
    #[test]
    fn lines_fit_the_canvas() {
        let talk = said("wide wide wide wide wide wide Donaudampfschifffahrtsgesellschaft wide");
        let made = cut(&talk, &[], &Rules { width: 14.0, ..rules(20) });
        assert!(made.iter().flat_map(|c| c.text.split('\n')).all(|l| l.len() <= 14 || !l.contains(' ')), "{made:?}");
        assert_eq!(made.iter().map(|c| c.until - c.first).sum::<usize>(), 8);
        assert!(make(&[], &[], &rules(38), &mut |_| 0.0).is_empty());
    }
}
