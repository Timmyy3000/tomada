//! A film to watch in the floating preview alone: `tomada-mcp watch` starts the app with `<film.toma> --watch <ask>`, and
//! `--at <seconds>` for a place in it. Neither window takes the keyboard. What became of it is in the session record under
//! the same `ask`, where that command reads it (session.rs).

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Watch {
    /// The question's own name, which the answer carries.
    pub ask: String,
    /// Seconds from the film's start.
    pub at: Option<f64>,
    /// There is no editor's window to say anything in.
    pub alone: bool,
}

impl Watch {
    pub fn of(args: &[String]) -> Option<Self> {
        let after = |flag: &str| args.iter().skip(1).skip_while(|a| *a != flag).nth(1);
        let ask = after("--watch").filter(|a| (1..=40).contains(&a.len()) && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))?;
        let at = after("--at").and_then(|s| s.parse().ok()).filter(|s: &f64| s.is_finite() && *s >= 0.0);
        Some(Watch { ask: ask.clone(), at, alone: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_only_watched_when_asked_so() {
        let of = |line: &str| Watch::of(&line.split(' ').map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(of("tomada a.toma"), None);
        assert_eq!(of("tomada a.toma --watch 12-a"), Some(Watch { ask: "12-a".into(), at: None, alone: false }));
        assert_eq!(of("tomada a.toma --watch 12-a --at 3.5").unwrap().at, Some(3.5));
        for odd in ["-1", "NaN", "inf", "soon"] {
            assert_eq!(of(&format!("tomada a.toma --watch 1 --at {odd}")).unwrap().at, None, "{odd}");
        }
        assert_eq!(of("tomada a.toma --watch"), None);
        assert_eq!(of("tomada a.toma --watch ../x"), None);
    }
}
