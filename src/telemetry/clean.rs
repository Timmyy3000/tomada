//! What may name a person, a film or a computer goes out of a text before it
//! is sent. It takes out too much rather than too little: what reads like a
//! name but is a word of Tomada's own stays.

use std::collections::HashSet;
use std::sync::LazyLock;

/// Words Tomada itself uses, in what it tells agents: they name nobody.
static OWN: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let told = [include_str!("../tools.json"), include_str!("../guide.txt")];
    told.iter().flat_map(|t| t.split(|c: char| !c.is_alphanumeric())).filter(|w| w.len() > 1).map(str::to_lowercase).collect()
});

fn own(word: &str) -> bool {
    word.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| w.len() == 1 || w.bytes().all(|b| b.is_ascii_digit()) || OWN.contains(&w.to_lowercase()))
}

/// Pairs that are written with a stroke and are no path.
const PAIRS: &[&str] = &["and/or", "start/end", "before/after", "in/out", "on/off", "x/y", "true/false", "yes/no", "input/output", "audio/video", "video/audio"];
/// The most words between the beginning of a path and the file it leads to.
const GAP: usize = 6;

/// What is at the edges of a word and does not belong to it.
fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '~' | '_' | '@' | '%' | '$' | '#' | '+' | '-'))
}

fn number(word: &str) -> bool {
    word.bytes().any(|b| b.is_ascii_digit()) && word.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '/' | ':' | '-' | '+' | '%' | 'x'))
}

/// `name.ext`, and an address such as `example.com`.
fn file_name(word: &str) -> bool {
    let word = word.trim_end_matches('.');
    let Some((before, ext)) = word.rsplit_once('.') else { return false };
    !before.is_empty() && (2..=8).contains(&ext.chars().count()) && ext.chars().all(char::is_alphanumeric) && ext.chars().any(char::is_alphabetic) && !number(word)
}

fn path(word: &str) -> bool {
    if word.contains('\\') || word.starts_with('~') || word.contains("://") {
        return true;
    }
    if !word.contains('/') || number(word) || PAIRS.contains(&word.to_lowercase().as_str()) {
        return false;
    }
    true
}

fn address(word: &str) -> bool {
    let lower = word.to_lowercase();
    let four = word.split(':').next().unwrap_or(word).split('.').collect::<Vec<_>>();
    let v4 = four.len() == 4 && four.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()));
    let v6 = word.matches(':').count() >= 2 && word.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.' | '%')) && (word.contains("::") || word.matches(':').count() >= 4);
    word.contains('@') || lower.starts_with("www.") || lower.contains("://") || lower.starts_with("mailto:") || v4 || v6
}

/// A long string that no one writes as a word: a key, a token, a hash.
fn key(word: &str) -> bool {
    let of = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let plain = of.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    if plain < 12 || number(of) || !of.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '/' | '=' | '.' | ':')) || own(of) {
        return false;
    }
    let (digits, letters) = (of.bytes().filter(u8::is_ascii_digit).count(), of.bytes().filter(u8::is_ascii_alphabetic).count());
    let turns = of.as_bytes().windows(2).filter(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase()).count();
    digits >= 2 && letters >= 2 || plain >= 20 && (turns >= 3 || !of.contains(['_', '-']))
}

/// A run of digits a telephone or an account can have.
fn long_number(word: &str) -> bool {
    word.bytes().filter(u8::is_ascii_digit).count() >= 9 && word.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '(' | ')' | '.'))
}

/// `text` without paths, file names, addresses, keys and `names`, in at most
/// `most` characters.
pub(super) fn cleaned(text: &str, names: &[String], most: usize) -> String {
    // Signs nobody sees can hide a name from what follows, or a text from who reads it.
    let seen = |c: char| match c {
        '\n' => Some('\n'),
        c if c.is_control() || c.is_whitespace() => Some(' '),
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}' => None,
        c => Some(c),
    };
    let text: String = text.chars().filter_map(seen).collect();
    let text = quotes(&text);
    let lines: Vec<String> = text.split('\n').map(|line| words(line, names)).collect();
    lines.join("\n").trim().chars().take(most).collect()
}

/// What stands in quotes is often a name: it stays only in Tomada's own words.
fn quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['"', '`', '“', '„', '«', '‘']) {
        let open = rest[at..].chars().next().expect("found there");
        let close: &[char] = match open {
            '“' => &['”', '“', '"'],
            '„' => &['“', '”', '"'],
            '«' => &['»'],
            '‘' => &['’'],
            '"' => &['"', '”'],
            _ => &['`'],
        };
        let (before, inside) = (&rest[..at], &rest[at + open.len_utf8()..]);
        out.push_str(before);
        let Some(end) = inside.find(close).filter(|end| !inside[..*end].contains('\n')) else {
            out.push(open);
            rest = inside;
            continue;
        };
        let last = inside[end..].chars().next().expect("found there");
        let said = &inside[..end];
        out.push(open);
        out.push_str(if own(said) { said } else { "[name]" });
        out.push(last);
        rest = &inside[end + last.len_utf8()..];
    }
    out.push_str(rest);
    out
}

fn words(line: &str, names: &[String]) -> String {
    let all: Vec<&str> = line.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(all.len());
    let mut i = 0;
    while i < all.len() {
        let word = bare(all[i]);
        let put = |sign: &str| all[i].replacen(word, sign, 1);
        if word.is_empty() || word == "[name]" {
            out.push(all[i].into());
        } else if address(word) {
            out.push(put("[address]"));
        } else if path(word) {
            out.push(put("[path]"));
            // Folders and files have spaces in their names: what leads on to one belongs to it.
            let more = all[i + 1..].iter().take(GAP).rposition(|w| path(bare(w)) || file_name(bare(w)));
            if let Some(n) = more {
                i += n + 1;
                let last = all[i];
                let end = last.rfind(bare(last)).map_or("", |at| &last[at + bare(last).len()..]);
                out.last_mut().expect("just put there").push_str(end);
            }
        } else if file_name(word) {
            // The words before it that are written like names are most likely a part of it.
            while out.last().is_some_and(|w| w.chars().next().is_some_and(|c| c.is_uppercase() || c.is_ascii_digit()) && !own(w) && !w.ends_with(['.', ',', ':', ';'])) {
                out.pop();
            }
            out.push(put("[file]"));
        } else if key(word) {
            out.push(put("[key]"));
        } else if long_number(word) {
            out.push(put("[number]"));
        } else {
            out.push(unnamed(all[i], names));
        }
        i += 1;
    }
    numbers(out).join(" ")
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
fn unnamed(word: &str, names: &[String]) -> String {
    let mut out = String::with_capacity(word.len());
    let mut part = String::new();
    let put = |part: &mut String, out: &mut String| {
        let named = names.iter().any(|n| n.to_lowercase() == part.to_lowercase());
        out.push_str(if named { "[name]" } else { part });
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

/// The parts of a name that are one: three letters or more, and no word of Tomada's own.
pub(super) fn parts(name: &str) -> Vec<String> {
    let parts = name.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3);
    parts.filter(|w| !w.chars().all(|c| c.is_ascii_digit()) && !OWN.contains(&w.to_lowercase())).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn is(text: &str, clean: &str) {
        assert_eq!(cleaned(text, &["jane".into(), "Mustermann".into()], 2000), clean, "{text}");
    }

    #[test]
    fn what_names_someone_or_something_goes() {
        is(r"C:\Users\Jane Doe\My Films\wedding day.mp4 was refused", "[path] was refused");
        is("open /home/jane/projects/film.toma, then", "open [path], then");
        is("in ~/Movies and \\\\server\\share\\a.mov", "in [path]");
        is("see https://example.com/x?token=1 or www.example.org or example.com", "see [address] or [address] or [file]");
        is("write to jane@example.com, please", "write to [address], please");
        is("at 192.168.0.14:8080 and fe80::1ff:fe23:4567:890a", "at [address] and [address]");
        is("Summer Party 2026.mov has no sound", "[file] has no sound");
        is("Jane's film, by MUSTERMANN (jane)", "[name]'s film, by [name] ([name])");
        is("key sk-ant-api03-Ab12Cd34Ef56Gh78 failed", "key [key] failed");
        is("hash 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", "hash [key]");
        is("call +44 20 7946 0958 now", "call [number] now");
        is("clip \"Anna interview\" and `kitchen_2` failed", "clip \"[name]\" and `[name]` failed");
        is("ja\u{200b}ne\u{202e} here", "[name] here");
        is("KundeMeier/Schnitt1 is there", "[path] is there");
    }

    #[test]
    fn what_tomada_says_stays() {
        for text in [
            "edit_apply answered invalid_op: set_fade needs fade_in or fade_out",
            "the time \"1/5\" and 30000/1001 were taken; 1920x1080 at 23.976",
            "ops[3] `set_keyframes` with \"opacity\" and/or \"position\" was refused twice",
            "The guide says 0.9.0 can do it, e.g. with render_range.\nIt can't.",
            "Undo took 12.5 s, then 3 s: a progress message would help",
        ] {
            is(text, text);
        }
    }

    #[test]
    fn it_is_never_longer_and_any_text_goes_through() {
        assert_eq!(cleaned(&"é ".repeat(3000), &[], 2000).chars().count(), 2000);
        for text in ["", " ", "\"", "``", "“", "\\", "/", ".", "@", "\u{0}\u{7}", "a\"b\nc\"d", "„x“ «y» ‘z’"] {
            cleaned(text, &[], 10);
        }
    }
}
