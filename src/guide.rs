//! The guide for agents: how to do the common things, and what people run
//! into. An agent asks for a topic when it needs one, so no session pays for
//! what it doesn't read. The text is in `guide.txt`; `docs/agent-guide.md` is
//! made from it by `scripts/agent_guide.py`, for whoever has no Tomada yet.

use crate::contract::{Code, Error, Guide, Result};

const TEXT: &str = include_str!("guide.txt");

struct Topic {
    name: &'static str,
    about: &'static str,
    text: &'static str,
}

/// The topics in order: `=== name | title | about`, then the text of each.
fn topics() -> impl Iterator<Item = Topic> {
    TEXT.split("=== ").skip(1).filter_map(|part| {
        let (head, text) = part.split_once('\n')?;
        let mut head = head.split(" | ");
        let (name, _title, about) = (head.next()?, head.next()?, head.next()?);
        Some(Topic { name, about, text: text.trim() })
    })
}

/// One topic, or without one what there is.
pub fn read(asked: Option<&str>) -> Result<Guide> {
    let list = || topics().map(|t| format!("- {}: {}", t.name, t.about)).collect::<Vec<_>>().join("\n");
    let Some(asked) = asked.filter(|a| !a.trim().is_empty()) else {
        return Ok(Guide { topic: None, text: format!("Call guide with one of these as topic:\n{}", list()) });
    };
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    match topics().find(|t| plain(t.name) == plain(asked)) {
        // An agent can type it as it stands: the engine isn't on its PATH.
        Some(t) => Ok(Guide { topic: Some(t.name.to_string()), text: t.text.replace("tomada-mcp watch", &crate::watching::command()) }),
        // Or an operation of `edit_apply`, which the tool list may have in one line only.
        None => match crate::mcp::operation(asked) {
            Some(op) => {
                let name = op["properties"]["op"]["const"].as_str().unwrap_or_default().to_string();
                let text = format!("The operation `{name}` of `edit_apply`, as a schema; times are seconds, 2 or \"1/5\", no decimals:\n{op}");
                Ok(Guide { topic: Some(name), text })
            }
            None => Err(Error::new(Code::InvalidRequest, format!("the guide has no topic {asked:?}; it has any operation of edit_apply by its name, and\n{}", list()))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_is_short_and_found_by_its_name() {
        let names: Vec<&str> = topics().map(|t| t.name).collect();
        // One to a line, for the same reason as the words below.
        assert_eq!(names, [
            "first film",
            "style",
            "cutting",
            "music",
            "zoom",
            "speed",
            "moments",
            "parts",
            "film scenes",
            "titles",
            "text",
            "effects",
            "3d",
            "3d copies",
            "characters",
            "maths",
            "captions",
            "cutouts",
            "shots",
            "sound",
            "sounds",
            "checking",
            "watching",
            "going back",
            "trouble",
        ]);
        let index = read(None).unwrap();
        for t in topics() {
            assert!(t.text.chars().count() <= 3_000, "{}: {} characters", t.name, t.text.chars().count());
            assert!(index.text.contains(&format!("- {}: {}", t.name, t.about)));
            for asked in [t.name.to_string(), t.name.to_uppercase(), t.name.replace(' ', "_"), t.name.replace(' ', "-")] {
                assert_eq!(read(Some(&asked)).unwrap().text.replace(&crate::watching::command(), "tomada-mcp watch"), t.text);
            }
        }
        assert_eq!(read(Some(" ")).unwrap(), index);
        let none = read(Some("weddings")).unwrap_err();
        assert!(none.code == Code::InvalidRequest && none.message.contains("- trouble: "), "{none}");
    }

    /// The tool's description names the topics, which is all an agent sees before it asks.
    #[test]
    fn the_tool_list_names_every_topic() {
        let listed = serde_json::to_value(crate::mcp::tools()).unwrap();
        let tools = listed.as_array().or_else(|| listed["tools"].as_array()).unwrap();
        let guide = tools.iter().find(|t| t["name"] == "guide").unwrap()["description"].as_str().unwrap();
        let named = guide.split_once("Topics: ").unwrap().1;
        assert_eq!(named, topics().map(|t| t.name).collect::<Vec<_>>().join(", "));
    }

    /// Every tool, operation and field in code marks exists, so that the guide
    /// doesn't outlive what it speaks of.
    #[test]
    fn it_speaks_only_of_what_there_is() {
        let listed = serde_json::to_string(&*crate::mcp::WRITTEN).unwrap();
        // What replies and refusals say, and values of fields.
        // Sorted, one to a line: two branches that each add one then seldom clash.
        let known = "
            all
            along
            arc
            audio
            author
            axis
            back
            ball
            blur
            bounds
            box
            bunx
            camera
            cell
            cell_width
            clear
            coat
            color
            colors
            columns
            copies
            corner
            count
            cuts
            cylinder
            depth
            dialogue
            did
            effect_not_allowed
            eye
            eyes
            face
            false
            ffmpeg
            fill
            fit
            fov
            fps
            frames
            glow
            gpu_lost
            gpu_memory
            grade
            green_screen
            grid
            ground
            hash
            height
            image
            inputs
            key
            keys
            kind
            layers
            leaves
            left
            length
            light
            loop
            mask
            materials
            matte
            metal
            model
            mouth
            multiply
            music
            newer_format
            next
            normalization
            not_found
            note
            notes
            nothing_to_redo
            npm
            npx
            open
            out
            out_of_memory
            outline
            outline_bounds
            params
            picture
            places
            position
            profile
            radius
            require
            rest
            revision
            right
            ring
            rough
            round
            rows
            same
            scene_use
            screen
            seconds
            sequences
            shade
            shadow
            shape
            shapes
            sheet
            shots
            shows
            size
            softness
            source_start
            sparks
            spring
            stale_revision
            start
            stayed
            step
            strength
            svg
            table
            talk
            template
            title
            tolerance
            true
            turn
            unsafe_path
            up
            view
            voiceover
            width
            word
            wrap
        ";
        for t in topics() {
            for (i, code) in t.text.replace("```", "").split('`').enumerate().filter(|(i, _)| i % 2 == 1) {
                let word = code.split([' ', ':']).next().unwrap_or(code).trim_matches('"');
                if word.len() < 3 || !word.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                    continue;
                }
                assert!(listed.contains(word) || known.split_whitespace().any(|k| k == word), "{}, {i}: {code:?} is not in the tool list", t.name);
            }
        }
    }
}
