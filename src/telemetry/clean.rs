//! Only words that are known go out: those of a list of English, of Tomada's
//! own and a few programs everyone has. Everything else in an agent's report is
//! taken for a name, an id or a key, as nobody can list all of those. What is
//! left is a name that is a word as well, written like one: docs/telemetry.md
//! says so.

use std::collections::HashSet;
use std::sync::LazyLock;

/// English, without names. See words-license.txt beside it.
const WORDS: &str = include_str!("words.txt");
/// Those of them that are a name too, when they have a capital.
const NAMES: &str = include_str!("names.txt");

static OWN: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    let told = [include_str!("../tools.json"), include_str!("../guide.txt"), KNOWN].into_iter().flat_map(|t| t.split(|c: char| !c.is_ascii_alphanumeric()));
    WORDS.lines().chain(told.filter(|w| w.len() > 1 && !w.bytes().any(|b| b.is_ascii_uppercase()))).collect()
});
static NAMED: LazyLock<HashSet<&str>> = LazyLock::new(|| NAMES.lines().filter(|n| !KNOWN.split(' ').any(|k| k == *n)).collect());

/// Programs, makers, formats and signs everyone knows.
const KNOWN: &str = "windows macos mac linux ubuntu debian fedora android ios iphone ipad claude codex cursor gemini windsurf openai anthropic google microsoft apple gpt opus sonnet haiku fable vscode ffmpeg ffprobe blender \
youtube tiktok instagram vimeo premiere resolve davinci capcut obs nvidia amd intel radeon geforce arm vulkan metal directx opengl wgpu python node js ts css html javascript typescript rust bash powershell cmd npm npx bun git github tomada \
gpu cpu ram ssd hdr sdr lufs rms fps rgb rgba yuv api json mcp sql sqlite wgsl png jpeg jpg webp gif svg mov mkv webm wav flac aac ogg srt vtt otio otf ttf aaf edl xml hevc prores rec utf ascii unicode id ids ui ux cli sdk pip vfx eta todo pdf csv zip url uri http https \
monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december english german french spanish i'm i've i'd i'll don't doesn't didn't isn't aren't wasn't weren't can't couldn't won't wouldn't shouldn't hasn't haven't hadn't it's that's there's let's ve re ll";

/// Endings of files. A word with another after its dot may be Tomada's own, as `clip.start`.
const ENDINGS: &[&str] = &["toma", "mp4", "mov", "mkv", "webm", "avi", "m4v", "wav", "mp3", "aac", "flac", "ogg", "m4a", "png", "jpg", "jpeg", "webp", "gif", "svg", "ttf", "otf", "srt", "vtt", "otio", "json", "txt", "md", "py", "js", "ts", "rs", "wgsl", "exe", "dmg", "zip", "blend", "com", "org", "net", "io", "dev", "video", "app"];
/// Pairs that are written with a stroke and are no path.
const PAIRS: &[&str] = &["and/or", "in/out", "on/off", "x/y", "n/a", "w/h"];
/// What a secret stands behind.
const SECRET: &[&str] = &["password", "passwd", "pwd", "passphrase", "passcode", "token", "secret", "apikey", "pin"];
/// The most words between the beginning of a path and the file it leads to, and in a file's name.
const GAP: usize = 6;

/// One run of letters, digits or both.
fn known(run: &str) -> bool {
    if !run.is_ascii() {
        return false;
    }
    let digits = |r: &str| r.bytes().all(|b| b.is_ascii_digit());
    if run.len() < 2 || digits(run) || OWN.contains(run.to_ascii_lowercase().as_str()) {
        return true;
    }
    // `take12` and `1080p`
    if let Some(at) = run.bytes().position(|b| b.is_ascii_digit()).filter(|at| *at > 0) {
        return digits(&run[at..]) && run.len() - at <= 4 && (at <= 3 && !run.starts_with(char::is_uppercase) || known(&run[..at]));
    }
    let number = run.bytes().take_while(u8::is_ascii_digit).count();
    if number > 0 {
        return run.len() - number <= 2 && run[number..].bytes().all(|b| b.is_ascii_alphabetic()) || known(&run[number..]);
    }
    // `ProRes`, `TransformKeyframe`
    let humps = humps(run);
    humps.len() > 1 && humps.iter().all(|h| h.len() < 2 || OWN.contains(h.to_ascii_lowercase().as_str()))
}

fn own(word: &str) -> bool {
    word.split(|c: char| !c.is_alphanumeric()).all(known)
}

/// Names that are known, of the account, the computer and the projects.
#[derive(Default, Clone)]
pub(super) struct Names {
    /// In any writing.
    any: HashSet<String>,
    /// Words that are somebody's name too: only with a capital.
    capital: HashSet<String>,
}

/// Accounts and computers that are called so everywhere.
const NOBODY: &[&str] = &["root", "admin", "administrator", "user", "users", "ubuntu", "home", "runner", "guest", "default", "localhost", "local", "desktop", "laptop", "pc", "mac", "windows", "workgroup", "server"];
/// Names of projects kept in one session.
const MOST: usize = 5000;

impl Names {
    /// The name of an account or a computer, whatever words it is made of.
    pub fn called(&mut self, name: &str) {
        for w in name.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase) {
            if w.chars().count() < 2 || w.chars().all(|c| c.is_ascii_digit()) || NOBODY.contains(&w.as_str()) {
                continue;
            }
            if known(&w) { self.capital.insert(w) } else { self.any.insert(w) };
        }
    }

    /// The name of a project or a folder.
    pub fn heard(&mut self, name: &str) {
        if self.any.len() + self.capital.len() < MOST {
            self.called(name);
        }
    }

    fn has(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        self.any.contains(&lower) || self.capital.contains(&lower) && word.starts_with(char::is_uppercase)
    }
}

/// What is at the edges of a word and does not belong to it.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '~' | '_' | '@' | '%' | '$' | '#' | '+' | '-'))
}

fn number(word: &str) -> bool {
    word.bytes().any(|b| b.is_ascii_digit()) && word.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '/' | ':' | '-' | '+' | '%' | 'x' | '@'))
}

/// `name.ext`, and an address such as `example.com`.
fn file_name(word: &str) -> bool {
    let word = word.trim_end_matches('.');
    let Some((before, ext)) = word.rsplit_once('.') else { return false };
    let long = ext.chars().count();
    if before.is_empty() || !(2..=16).contains(&long) || !ext.chars().all(char::is_alphanumeric) || !ext.chars().any(char::is_alphabetic) || number(word) {
        return false;
    }
    // `it failed.Then I` and `clip.start`
    ENDINGS.contains(&ext.to_lowercase().as_str()) || !own(word)
}

fn path(word: &str) -> bool {
    if word.contains('\\') || word.starts_with('~') || word.contains("://") {
        return true;
    }
    if !word.contains('/') || number(word) || PAIRS.contains(&word.to_lowercase().as_str()) {
        return false;
    }
    word.starts_with(['/', '.']) || !own(word) || word.rsplit('/').next().is_some_and(file_name)
}

fn address(word: &str) -> bool {
    let lower = word.to_lowercase();
    let four = word.split(':').next().unwrap_or(word).split('.').collect::<Vec<_>>();
    let v4 = four.len() == 4 && four.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()));
    let v6 = word.matches(':').count() >= 2 && word.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '%')) && (word.contains("::") || word.matches(':').count() >= 4);
    word.contains('@') && !number(word) || lower.starts_with("www.") || lower.contains("://") || lower.starts_with("mailto:") || v4 || v6
}

/// Letters and digits in one that is no size, no format and no numbered word:
/// a key, a hash, a password. Or a very long string.
fn key(word: &str) -> bool {
    let mixed = |run: &str| run.bytes().any(|b| b.is_ascii_digit()) && run.bytes().any(|b| b.is_ascii_alphabetic());
    let runs = || word.split(|c: char| !c.is_ascii_alphanumeric()).filter(|r| !r.is_empty());
    let plain: usize = runs().map(str::len).sum();
    !number(word) && (runs().any(|r| mixed(r) && !known(r)) || !own(word) && plain >= 24)
}

/// A telephone number or an account.
fn long_number(word: &str) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let groups: Vec<usize> = word.split('-').map(str::len).collect();
    word.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '(' | ')' | '.')) && (digits >= 9 || groups == [3, 4] && digits == 7)
}

/// `text` without paths, file names, addresses, keys and names, in at most `most` characters.
pub(super) fn cleaned(text: &str, names: &Names, most: usize) -> String {
    let seen = |c: char| match c {
        '\n' => Some('\n'),
        c if c.is_control() || c.is_whitespace() => Some(' '),
        // Signs nobody sees can hide a name from what follows, or a text from who reads it.
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e0000}'..='\u{e01ef}' => None,
        // The wide writing of the plain signs.
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0),
        c => Some(c),
    };
    let text: String = text.chars().filter_map(seen).collect();
    let text = quotes(&text);
    let lines: Vec<String> = text.split('\n').map(|line| words(line, names)).collect();
    lines.join("\n").trim().chars().take(most).collect()
}

/// What closes a quotation that `open` begins.
fn closes(open: char) -> Option<&'static [char]> {
    Some(match open {
        '"' => &['"', '”'],
        '`' => &['`'],
        '\'' => &['\''],
        '“' => &['”', '“', '"'],
        '„' => &['“', '”', '"'],
        '«' => &['»'],
        '»' => &['«', '»'],
        '‘' => &['’', '\''],
        '‚' => &['‘', '’'],
        '‹' => &['›'],
        '›' => &['‹', '›'],
        '「' => &['」'],
        '『' => &['』'],
        '《' => &['》'],
        _ => return None,
    })
}

/// What stands in quotes is often a name: it stays only in Tomada's own words.
fn quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(|c: char| closes(c).is_some()) {
        let open = rest[at..].chars().next().expect("found there");
        let close = closes(open).expect("it opens one");
        let (before, inside) = (&rest[..at], &rest[at + open.len_utf8()..]);
        // The one in `don't` opens nothing, and closes nothing within a word.
        let within = |c: char| matches!(c, '\'' | '’');
        let opens = !within(open) || !before.ends_with(char::is_alphanumeric) && !(before.is_empty() && out.ends_with(char::is_alphanumeric));
        let end = inside.char_indices().take(300).find(|(i, c)| close.contains(c) && !(within(*c) && inside[i + c.len_utf8()..].starts_with(char::is_alphanumeric)));
        out.push_str(before);
        out.push(open);
        let Some((end, last)) = end.filter(|_| opens) else {
            rest = inside;
            continue;
        };
        let said = &inside[..end];
        out.push_str(if own(said) { said } else { "[name]" });
        out.push(last);
        rest = &inside[end + last.len_utf8()..];
    }
    out.push_str(rest);
    out
}

fn sign(word: &str) -> bool {
    ["[name]", "[path]", "[file]", "[key]", "[address]", "[number]"].iter().any(|s| word.contains(s))
}

fn capital(word: &str) -> bool {
    word.starts_with(char::is_uppercase)
}

/// `Anna's` is Anna.
fn owner(word: &str) -> &str {
    word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")).unwrap_or(word)
}

/// The words `ProRes` or `TransformKeyframe` are made of.
fn humps(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut low = true;
    for c in word.chars() {
        if out.is_empty() || c.is_uppercase() && low {
            out.push(String::new());
        }
        low = !c.is_uppercase();
        out.last_mut().expect("just made").push(c);
    }
    out
}

/// Whether a word may stay. `first`: a sentence begins here, where every word has a capital.
fn stays(word: &str, first: bool, names: &Names) -> bool {
    word.split(|c: char| !c.is_alphanumeric()).filter(|r| !r.is_empty()).all(|run| {
        let named = !first && capital(run) && NAMED.contains(run.to_ascii_lowercase().as_str());
        known(run) && !named && !names.has(run)
    })
}

/// `password:`, `the token is`
fn after_secret(out: &[String]) -> bool {
    let mut last = out.iter().rev().map(|w| bare(w).to_lowercase()).filter(|w| !w.is_empty());
    let first = last.next().unwrap_or_default();
    SECRET.contains(&first.as_str()) || matches!(first.as_str(), "is" | "was") && last.next().is_some_and(|w| SECRET.contains(&w.as_str()))
}

fn words(line: &str, names: &Names) -> String {
    let all: Vec<&str> = line.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(all.len());
    let mut i = 0;
    let mut first = true;
    while i < all.len() {
        let word = bare(all[i]);
        let put = |sign: &str| all[i].replacen(word, sign, 1);
        let next = all[i + 1..].iter().find(|w| !w.is_empty()).map(|w| bare(w));
        if word.is_empty() || sign(all[i]) {
            out.push(all[i].into());
        } else if address(word) {
            out.push(put("[address]"));
        } else if word.eq_ignore_ascii_case("dot") && next.is_some_and(|n| ENDINGS.contains(&n.to_lowercase().as_str())) {
            // `jane at example dot com`
            let mut back = || {
                while out.last().is_some_and(String::is_empty) {
                    out.pop();
                }
                out.pop()
            };
            back();
            let at = back();
            if at.as_ref().is_some_and(|w| w.eq_ignore_ascii_case("at")) {
                back();
            } else {
                out.extend(at);
            }
            out.push("[address]".into());
            i += 1;
            while all[i].is_empty() {
                i += 1;
            }
        } else if path(word) {
            out.push(put("[path]"));
            // Folders and files have spaces in their names: what leads on to one belongs to it, and what goes on with a capital.
            let on = |w: &&&str| path(bare(w)) || file_name(bare(w));
            let ended = |w: &str| w.ends_with(['.', ',', ';', ':', '!', '?', ')']);
            let more = all[i + 1..].iter().take(GAP).rposition(|w| on(&w)).map_or(0, |n| n + 1);
            let mut end = i + more;
            while !ended(all[end]) && all.get(end + 1).is_some_and(|w| capital(bare(w))) {
                end += 1;
            }
            if end > i {
                i = end;
                let last = all[i];
                let tail = last.rfind(bare(last)).map_or("", |at| &last[at + bare(last).len()..]);
                out.last_mut().expect("just put there").push_str(tail);
            }
        } else if file_name(word) {
            // The words before it are a part of it as far back as there is one that isn't an everyday word.
            let mut from = out.len();
            for (n, w) in out.iter().enumerate().rev().take(GAP) {
                let name = w.starts_with("[name]");
                if sign(w) && !name || w.ends_with(['.', ',', ':', ';', '!', '?', ')']) || from - n > 3 {
                    break;
                }
                if name || !own(owner(bare(w))) || n > 0 && capital(bare(w)) {
                    from = n;
                }
            }
            out.truncate(from);
            out.push(put("[file]"));
        } else if after_secret(&out) && (!own(word) || word.bytes().any(|b| b.is_ascii_digit())) || key(word) {
            out.push(put("[key]"));
        } else if long_number(word) {
            out.push(put("[number]"));
        } else if !stays(word, first, names) {
            let of = owner(word);
            out.push(all[i].replacen(of, "[name]", 1));
        } else {
            out.push(all[i].into());
        }
        if !all[i].is_empty() {
            first = all[i].ends_with(['.', '!', '?', ':']) || matches!(all[i], "-" | "*" | "•" | "–");
        }
        i += 1;
    }
    let mut out = numbers(out);
    // `[name] [name]` says how long a name is.
    out.dedup_by(|b, a| {
        let one = a.starts_with('[') && a.ends_with(']') && sign(a) && b.starts_with(a.as_str());
        if one {
            std::mem::swap(a, b);
        }
        one
    });
    out.join(" ")
}

/// A telephone number written in groups.
fn numbers(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let group = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '(' | ')' | '-')) && w.bytes().any(|b| b.is_ascii_digit());
    let mut i = 0;
    while i < words.len() {
        let run = words[i..].iter().take_while(|w| group(w)).count();
        let digits: usize = words[i..i + run].iter().map(|w| w.bytes().filter(u8::is_ascii_digit).count()).sum();
        let lengths: Vec<usize> = words[i..i + run].iter().map(String::len).collect();
        if run >= 2 && digits >= 9 || lengths == [3, 4] {
            out.push("[number]".into());
            i += run;
        } else {
            let n = run.max(1);
            out.extend(words[i..i + n].iter().cloned());
            i += n;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let mut names = Names::default();
        ["jane", "Mustermann", "Mark", "Bo Li", "Green Valley"].iter().for_each(|n| names.called(n));
        names
    }

    #[track_caller]
    fn is(text: &str, clean: &str) {
        assert_eq!(cleaned(text, &names(), 2000), clean, "{text}");
    }

    #[test]
    fn what_names_someone_or_something_goes() {
        is(r"C:\Users\Jane Doe\My Films\wedding day.mp4 was refused", "[path] was refused");
        is(r"C:\Users\Peter Schmidt was refused", "[path] was refused");
        is("/Volumes/Acme Client Drive is full", "[path] is full");
        is("open /home/jane/projects/film.toma, then", "open [path], then");
        is("in ~/Movies and \\\\server\\share\\a.mov", "in [path]");
        is("see https://example.com/x?token=1 or www.example.org or example.com", "see [address] or [address] or [file]");
        is("write to jane@example.com, please", "write to [address], please");
        is("mail jane at example dot com now", "mail [address] now");
        is("mail jane  at example  dot  com now", "mail [address] now");
        is("at 192.168.0.14:8080 and fe80::1ff:fe23:4567:890a", "at [address] and [address]");
        is("anna schmidt interview.mov has no sound", "[file] has no sound");
        is("фильм Анна Каренина.mov failed", "[file] failed");
        is("Smith.photoslibrary and acme.technology failed", "[file] and [file] failed");
        is("Jane's film, by MUSTERMANN (jane)", "[name]'s film, by [name] ([name])");
        is("key sk-ant-api03-Ab12Cd34Ef56Gh78 failed", "key [key] failed");
        is("hash 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", "hash [key]");
        is("the password hunter2 and Tr0ub4dor&3, the token is abcdefghijk", "the password [key] and [key], the token is [key]");
        is("call +44 20 7946 0958 now or 555-0199 or 555 0199", "call [number] now or [number] or [number]");
        is("KundeMeier/Schnitt1 is there", "[path] is there");
        assert!(!cleaned("the export of wedding of Anna and Tom.mov failed", &names(), 200).contains("Anna"));
        assert!(!cleaned("Summer Party 2026.mov has no sound", &names(), 200).contains("Party"));
    }

    #[test]
    fn names_go_in_every_kind_of_quotes_and_without() {
        is("clip \"Anna interview\" and `kitchen_2` failed", "clip \"[name]\" and `kitchen_2` failed");
        is("The clip 'Anna Schmidt interview' for Acme Corp was refused, wasn't it", "The clip '[name]' for [name] was refused, wasn't it");
        is("»Hochzeit Schmidt«, ‚Anna‘, ‹Anna› and 「田中の結婚式」 failed", "»[name]«, ‚[name]‘, ‹[name]› and 「[name]」 failed");
        is("\"Happy birthday\nAnna Schmidt\" failed", "\"[name]\" failed");
        is("Clip Anna_Interview_Final could not be split, nor clip_3f2a9c or 7f3a9c21 or final-cta-nike", "Clip [name] could not be split, nor [key] or [key] or [name]");
        is("Mustermanns, MustermannFilm, Jane2 and Bo Li", "[name], [name], [key] and [name]");
        is("田中の動画 by Mu\u{308}ller and Müller, jane＠example．com ／home／peter", "[name] by [name] and [name], [address] [path]");
        is("ja\u{200b}ne\u{202e} here", "[name] here");
        // Written small, at the beginning, and words that are names too.
        is("Anna was cut off. Berlin was misspelled, and so was anna schmidt, john doe, priya and volkswagen", "[name] was cut off. [name] was misspelled, and so was [name], [name], [name] and [name]");
        is("It says Rose Green and Grace, in the Green Valley project", "It says [name] and [name], in the [name] project");
        is("Das Video von Anna wurde nicht exportiert", "[name] Video [name]");
    }

    /// Reports as agents write them. Nothing in them names anyone, and all of it stays.
    #[test]
    fn a_report_about_tomada_stays_as_it_is() {
        for text in [
            "edit_apply answered invalid_op: set_fade needs fade_in or fade_out",
            "the time \"1/5\" and 30000/1001 were taken; 1920x1080@30 at 23.976 fps",
            "ops[3] `set_keyframes` with \"opacity\" and/or \"position\" was refused twice",
            "The guide says 0.9.0 can do it, e.g. with render_range.\nIt can't.",
            "Undo took 12.5 s, then 3 s: a progress message would help",
            "fade_in/fade_out and opacity/position and ProRes/H.264 failed",
            "clip.start and layer.opacity are not in the reply",
            "It failed.Then I retried on Windows with Claude Code and FFmpeg 7",
            "- Exporting 1080p H.264 at 30fps with -14 LUFS was fine",
            "Waveform peaks flicker while scrubbing the timeline.",
            "Docs mention spring easing but omit stiffness and damping.",
            "Export stalled at ninety percent and the progress bar jumped backwards.",
            "The clip vanished after an undo; captions overlapped although their times were distinct.",
            "I expected a crossfade parameter. The error message was cryptic and gave no hint about the cause.",
            "Rendering took fourteen minutes for a thirty second film, and memory usage grew steadily until the process was killed.",
            "Colours looked washed out compared to the preview on an iPhone.",
            "The tool rejected a perfectly valid fraction, which contradicts the documentation.",
            "A workaround: split the clip twice, then delete the middle. May I ask for a shorter way in the Media panel?",
            "take12 and clip_2 didn't line up; I'd have expected them to snap.",
        ] {
            is(text, text);
        }
    }

    #[test]
    fn any_text_goes_through() {
        assert_eq!(cleaned(&"we ".repeat(3000), &Names::default(), 2000).chars().count(), 2000);
        let signs = ["\"", "'", "`", "“", "»", "\\", "/", ".", "@", "\u{0}", "a", "É", "_", " ", "\n", "dot", "com", "[", "]", "9", "token", "is"];
        // Every three of them after one another.
        for a in signs {
            for b in signs {
                for c in signs {
                    cleaned(&format!("{a}{b}{c} {c}{a} {b}"), &names(), 50);
                    cleaned(&format!("{a} {b}  {c}"), &names(), 50);
                }
            }
        }
    }

    #[test]
    fn the_lists_are_whole_and_in_order() {
        for list in [WORDS, NAMES] {
            assert!(list.lines().is_sorted_by(|a, b| a < b) && list.lines().all(|w| w.len() > 1 && w.bytes().all(|b| b.is_ascii_lowercase())));
        }
        assert!(NAMES.lines().all(|n| OWN.contains(n)) && WORDS.lines().count() > 40_000 && NAMES.lines().count() > 100);
    }
}
