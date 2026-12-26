//! What may name a person, a film or a computer goes out of a text before it
//! is sent. Nobody can list all names, so it asks the other way round: what is
//! written like a name, an id, a path or a key stays only when it is made of
//! words Tomada itself uses. It takes out too much rather than too little,
//! and still cannot know every name: docs/telemetry.md says so.

use std::collections::HashSet;
use std::sync::LazyLock;

use serde_json::Value;

/// Words Tomada itself uses, in what it tells agents, and those below: they name nobody.
static OWN: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let told = [include_str!("../tools.json"), include_str!("../guide.txt"), COMMON];
    told.iter().flat_map(|t| t.split(|c: char| !c.is_alphanumeric())).filter(|w| w.len() > 1).map(str::to_lowercase).collect()
});

/// Programs, makers and signs everyone knows, and everyday words of a report.
const COMMON: &str = "windows macos mac linux ubuntu debian fedora android ios claude codex cursor gemini windsurf openai anthropic google microsoft apple gpt opus sonnet haiku fable vscode ffmpeg ffprobe blender \
youtube tiktok instagram vimeo premiere resolve davinci final cut effects capcut obs nvidia amd intel radeon geforce silicon arm vulkan metal directx opengl wgpu python node js ts css html javascript typescript rust bash powershell cmd npm npx bun git github tomada \
gpu cpu ram ssd hdr sdr lufs rms fps rgb rgba yuv api json mcp sql sqlite wgsl png jpeg jpg webp gif svg mp3 mp4 mov mkv webm wav flac aac ogg srt vtt otio otf ttf aaf edl xml h264 h265 hevc av1 vp9 prores aces rec utf ascii unicode id ids ui ux cli sdk ok pip vfx nle eta tldr todo wip pdf csv zip url uri http https \
i'm i've i'd i'll monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december english german french spanish \
about above across actually add added adding additionally after again against agent all almost alone already also although always am an and another any anything appear appeared appears are aren around as ask asked at attempt attempted automatically available avoid away back bad be became because been before began behaviour behavior behind being below better between big both break broke broken but by call called calling calls came can cannot case cause caused causes change changed changes check checked clear clearly close come comes common complete completely confused confusing confusion consistent contain contains correct correctly could couldn crash crashed crashes create created current currently default described description did didn different difficult do documentation documented does doesn doing don done down due during each earlier easier easy either else empty end ended enough entire error errors even eventually ever every everything exact exactly example except expected expecting experience explain explained explicit export exported exporting extra \
fail failed failing fails failure far fast faster few field file files find fine finished first fix fixed fixing follow followed following for found freeze freezes from froze full further gave general get gets getting give given gives giving go goes going gone good got great had happen happened happens hard has hasn have haven having he help helpful her here him his hit how however i if ignore ignored immediately impossible improve improvement in incorrect incorrectly inconsistent information input inside instead into invalid is isn issue issues it its itself just keep keeps kept kind know known large last later least leave left less let like likely limit limits listed little long longer look looked looking looks lot made main make makes making manual manually many maybe me mean means message messages might missing mistake more most much multiple must my name named need needed needs neither never new next nice no none nor not note nothing noticed now number obvious of off often old on once one only open opened or order other otherwise our out output over own part perhaps please point possible previous previously probably problem problems produced program progress provide provided quick quickly quite rather read reading ready really reason received refuse refused refuses regardless related remove removed render rendered rendering renders repeat repeated repeatedly reply report reported request require required requires response rest result results retried retry return returned returning returns right run running same save saved saw say saying says second see seem seemed seems seen send sent separate session set setting several she short should shouldn show showed shown shows silent silently similar simple simply since single slow slowly small so some someone something sometimes somewhere soon started still stop stopped stops stuck success such suddenly suggest suggested suggestion support supported supports sure surprising switch take taken takes taking tell than that the their them then there therefore these they thing things think this those though through time times to together told too took tool tools total tried tries try trying turn turned twice two type unable unclear under understand undocumented unexpected unexpectedly unfortunately unless until unusable up update updated updates us use used useful user users uses using usually value values version versions very via want wanted warning was wasn way we well went were weren what whatever when whenever where whether which while who whole why will wish with within without won work workaround workarounds worked working works worse would wouldn write writing written wrong yes yet you your";

/// Endings of files. A word with another after its dot may be Tomada's own, as `clip.start`.
const ENDINGS: &[&str] = &["toma", "mp4", "mov", "mkv", "webm", "avi", "m4v", "wav", "mp3", "aac", "flac", "ogg", "m4a", "png", "jpg", "jpeg", "webp", "gif", "svg", "ttf", "otf", "srt", "vtt", "otio", "json", "txt", "md", "py", "js", "ts", "rs", "wgsl", "exe", "dmg", "zip", "blend", "com", "org", "net", "io", "dev", "video", "app"];
/// Pairs that are written with a stroke and are no path.
const PAIRS: &[&str] = &["and/or", "in/out", "on/off", "x/y", "n/a", "w/h"];
/// What a secret stands behind.
const SECRET: &[&str] = &["password", "passwd", "pwd", "passphrase", "passcode", "token", "secret", "apikey", "pin"];
/// The most words between the beginning of a path and the file it leads to, and in a file's name.
const GAP: usize = 6;

fn own(word: &str) -> bool {
    word.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| w.is_ascii() && (w.len() == 1 || w.bytes().all(|b| b.is_ascii_digit()) || OWN.contains(&w.to_lowercase())))
}

/// Names that are known, from the computer and from what an agent asked for.
#[derive(Default, Clone)]
pub(super) struct Names {
    /// In any writing.
    any: HashSet<String>,
    /// Words of Tomada's own that are somebody's name too: only with a capital.
    capital: HashSet<String>,
}

/// Accounts and computers that are called so everywhere.
const NOBODY: &[&str] = &["root", "admin", "administrator", "user", "users", "ubuntu", "home", "runner", "guest", "default", "localhost", "local", "desktop", "laptop", "pc", "mac", "windows", "workgroup", "server"];
/// Names kept in one session.
const MOST: usize = 5000;

impl Names {
    /// The name of an account, a computer or a project, whatever words it is made of.
    pub fn called(&mut self, name: &str) {
        for w in name.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase) {
            let short = w.chars().count() < 2 || w.chars().all(|c| c.is_ascii_digit()) || NOBODY.contains(&w.as_str());
            if short || self.any.len() + self.capital.len() >= MOST {
                continue;
            }
            if OWN.contains(&w) || w.len() < 3 { self.capital.insert(w) } else { self.any.insert(w) };
        }
    }

    /// Every word that isn't Tomada's own in what an agent hands to a tool:
    /// ids, titles, captions and files of the film.
    pub fn heard(&mut self, args: &Value, room: &mut usize) {
        match args {
            Value::String(s) => {
                let part = &s[..s.floor_char_boundary((*room).min(s.len()))];
                *room -= part.len();
                for w in part.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && !w.bytes().any(|b| b.is_ascii_digit())) {
                    let w = w.to_lowercase();
                    if self.any.len() < MOST && !OWN.contains(&w) {
                        self.any.insert(w);
                    }
                }
            }
            Value::Array(all) => all.iter().for_each(|v| self.heard(v, room)),
            Value::Object(all) => all.values().for_each(|v| self.heard(v, room)),
            _ => {}
        }
    }

    fn has(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        if self.any.contains(&lower) || self.capital.contains(&lower) && word.starts_with(char::is_uppercase) {
            return true;
        }
        // In a longer word: `Mustermanns`, `MustermannFilm`.
        !OWN.contains(&lower) && self.any.iter().any(|n| n.len() >= 5 && lower.contains(n.as_str()) || n.len() >= 4 && lower.starts_with(n.as_str()))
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

/// Letters and digits in one that is no size, no format and no word of Tomada's:
/// a key, a hash, a password. Or a very long string.
fn key(word: &str) -> bool {
    let usual = |run: &str| {
        let digits = run.bytes().take_while(u8::is_ascii_digit).count();
        let letters = run.bytes().take_while(u8::is_ascii_alphabetic).count();
        let rest = |n: usize, of: fn(&u8) -> bool| run.len() > n && run.bytes().skip(n).all(|b| of(&b));
        digits > 0 && run.len() - digits <= 4 && rest(digits, u8::is_ascii_alphabetic) || (1..=3).contains(&letters) && run.len() - letters <= 4 && rest(letters, u8::is_ascii_digit)
    };
    let mixed = |run: &str| run.bytes().any(|b| b.is_ascii_digit()) && run.bytes().any(|b| b.is_ascii_alphabetic());
    let runs = || word.split(|c: char| !c.is_ascii_alphanumeric()).filter(|r| !r.is_empty());
    if own(word) || number(word) {
        return false;
    }
    let plain: usize = runs().map(str::len).sum();
    runs().any(|r| mixed(r) && !usual(r) && !own(r)) || plain >= 24 && !word.contains(['_', '-']) || plain >= 40
}

/// A telephone number or an account.
fn long_number(word: &str) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let groups: Vec<usize> = word.split('-').map(str::len).collect();
    word.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '(' | ')' | '.')) && (digits >= 9 || groups == [3, 4] && digits == 7)
}

/// Letters that English has no use for: of a name, or of another writing, whose names nothing here would know.
fn foreign(word: &str) -> bool {
    word.chars().any(|c| !c.is_ascii() && !matches!(c, '’' | '‘' | '“' | '”' | '–' | '—' | '…' | '×' | '°' | '→' | '≥' | '≤' | '€' | '£' | '•' | '·' | '±' | '«' | '»' | '„'))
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

/// Written like a name and none of Tomada's words. `first`: a sentence begins here, where every word has a capital.
fn like_a_name(word: &str, first: bool, next: Option<&str>) -> bool {
    let of = owner(word);
    if own(of) || of.chars().all(|c| !c.is_alphabetic()) {
        return false;
    }
    let known = |w: &str| w.split(|c: char| !c.is_alphanumeric()).all(|p| p.len() < 2 || own(p) || humps(p).iter().all(|h| h.len() < 2 || own(h)));
    // Ids: `anna_final`. Tomada's own fields are known.
    if of.contains('_') {
        return !known(of);
    }
    let caps = of.chars().filter(|c| c.is_uppercase()).count();
    if caps == 0 || known(of) {
        return false;
    }
    let alone = first && caps == 1 && of == word && !next.is_some_and(|n| capital(n) && !own(owner(n)));
    !(capital(of) && alone)
}

fn words(line: &str, names: &Names) -> String {
    let all: Vec<&str> = line.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(all.len());
    let mut i = 0;
    let mut first = true;
    while i < all.len() {
        let word = bare(all[i]);
        let put = |sign: &str| all[i].replacen(word, sign, 1);
        let last = out.iter().rev().find(|w| !w.is_empty()).map(|w| bare(w).to_lowercase()).unwrap_or_default();
        let next = all[i + 1..].iter().find(|w| !w.is_empty()).map(|w| bare(w));
        if word.is_empty() || sign(all[i]) {
            out.push(all[i].into());
        } else if address(word) {
            out.push(put("[address]"));
        } else if word.eq_ignore_ascii_case("dot") && next.is_some_and(|n| ENDINGS.contains(&n.to_lowercase().as_str())) {
            // `jane at example dot com`
            out.pop();
            if out.last().is_some_and(|w| w.eq_ignore_ascii_case("at")) {
                out.truncate(out.len().saturating_sub(2));
            }
            out.push("[address]".into());
            i += 1;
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
        } else if SECRET.contains(&last.as_str()) && !own(word) || key(word) {
            out.push(put("[key]"));
        } else if long_number(word) {
            out.push(put("[number]"));
        } else if foreign(word) || like_a_name(word, first, next) || names.has(owner(word)) {
            let of = owner(word);
            out.push(all[i].replacen(of, "[name]", 1));
        } else {
            out.push(unnamed(all[i], names));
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
        if run >= 2 && digits >= 9 {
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

/// A word without the names in it, whatever is written round them.
fn unnamed(word: &str, names: &Names) -> String {
    let mut out = String::with_capacity(word.len());
    let mut part = String::new();
    let put = |part: &mut String, out: &mut String| {
        out.push_str(if !part.is_empty() && names.has(part) { "[name]" } else { part });
        part.clear();
    };
    for c in word.chars() {
        if c.is_alphanumeric() {
            part.push(c);
        } else {
            put(&mut part, &mut out);
            out.push(c);
        }
    }
    put(&mut part, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn names() -> Names {
        let mut names = Names::default();
        ["jane", "Mustermann", "Mark", "Bo Li"].iter().for_each(|n| names.called(n));
        names.heard(&json!({ "ops": [{ "op": "add_text", "id": "bride", "text": "lovely gelato evening", "font": "DM Sans" }] }), &mut 1000);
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
        is("at 192.168.0.14:8080 and fe80::1ff:fe23:4567:890a", "at [address] and [address]");
        is("Summer Party 2026.mov has no sound", "[file] has no sound");
        is("anna schmidt interview.mov has no sound", "[file] has no sound");
        is("the export of wedding of Anna and Tom.mov failed", "the export of [file] failed");
        is("фильм Анна Каренина.mov failed", "[file] failed");
        is("Smith.photoslibrary and acme.technology failed", "[file] and [file] failed");
        is("Jane's film, by MUSTERMANN (jane)", "[name]'s film, by [name] ([name])");
        is("key sk-ant-api03-Ab12Cd34Ef56Gh78 failed", "key [key] failed");
        is("hash 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", "hash [key]");
        is("the password hunter2 and Tr0ub4dor&3, token abcdefghijk", "the password [key] and [key], token [key]");
        is("call +44 20 7946 0958 now or 555-0199", "call [number] now or [number]");
        is("KundeMeier/Schnitt1 is there", "[path] is there");
    }

    #[test]
    fn names_go_in_every_kind_of_quotes_and_without() {
        is("clip \"Anna interview\" and `kitchen_2` failed", "clip \"[name]\" and `[name]` failed");
        is("The clip 'Anna Schmidt interview' for Acme Corp was refused, wasn't it", "The clip '[name]' for [name] was refused, wasn't it");
        is("»Hochzeit Schmidt«, ‚Anna‘, ‹Anna› and 「田中の結婚式」 failed", "»[name]«, ‚[name]‘, ‹[name]› and 「[name]」 failed");
        is("\"Happy birthday\nAnna Schmidt\" failed", "\"[name]\" failed");
        is("Clip Anna_Interview_Final could not be split, nor clip_3f2a9c or 7f3a9c21", "Clip [name] could not be split, nor [key] or [key]");
        is("It failed for Anna Schmidt. Anna Schmidt and Anna's clip too", "It failed for [name]. [name] and [name]'s clip too");
        is("Mustermanns, MustermannFilm, Jane2, Mark and a mark, Bo Li", "[name], [name], [key], [name] and a mark, [name]");
        is("田中の動画 by Mu\u{308}ller and Müller, jane＠example．com ／home／peter", "[name] by [name] and [name], [address] [path]");
        is("ja\u{200b}ne\u{202e} here", "[name] here");
        // What the agent put into the film.
        is("the lovely gelato was cut off, the bride too", "the [name] was cut off, the [name] too");
    }

    #[test]
    fn what_tomada_says_stays() {
        for text in [
            "edit_apply answered invalid_op: set_fade needs fade_in or fade_out",
            "the time \"1/5\" and 30000/1001 were taken; 1920x1080@30 at 23.976 fps",
            "ops[3] `set_keyframes` with \"opacity\" and/or \"position\" was refused twice",
            "The guide says 0.9.0 can do it, e.g. with render_range.\nIt can't.",
            "Undo took 12.5 s, then 3 s: a progress message would help",
            "fade_in/fade_out and opacity/position and ProRes/H.264 failed",
            "clip.start and layer.opacity are not in the reply",
            "It failed.Then I retried on Windows with Claude Code and FFmpeg 7",
            "Rendering froze. Unfortunately nothing was logged, and the GPU was at 100%",
            "- Exporting 1080p H.264 at 30fps with -14 LUFS was fine",
        ] {
            is(text, text);
        }
    }

    #[test]
    fn it_is_never_longer_and_any_text_goes_through() {
        assert_eq!(cleaned(&"e ".repeat(3000), &Names::default(), 2000).chars().count(), 2000);
        let signs = ["\"", "'", "`", "“", "»", "\\", "/", ".", "@", "\u{0}", "a", "É", "_", " ", "\n", "dot", "com", "[", "]", "9", "token"];
        // Every three of them after one another.
        for a in signs {
            for b in signs {
                for c in signs {
                    cleaned(&format!("{a}{b}{c} {c}{a} {b}"), &names(), 50);
                }
            }
        }
        let mut names = Names::default();
        names.heard(&json!("é".repeat(100)), &mut 5);
    }
}
