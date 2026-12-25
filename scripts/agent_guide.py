"""docs/agent-guide.md from src/guide.txt, the guide that the engine's tool `guide` gives.

    python3 scripts/agent_guide.py          writes it
    python3 scripts/agent_guide.py --check  fails when it is not what it should be
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE, PAGE = ROOT / "src/guide.txt", ROOT / "docs/agent-guide.md"
HEAD = """# Tomada for agents

How to use [Tomada](https://github.com/Timmyy3000/tomada), a local video editor with an MCP server, and what to do when something is in the way. An agent that is connected gets the same text from the tool `guide`, a topic at a time. To connect one: the person runs `npx tomada setup` in a terminal, outside of folders from others, because npx takes settings and programs from the folder it is started in (Windows and Linux for now). Or they use **Settings > Agent** in the app.

In the examples, a line begins with the tool and its arguments follow as JSON. `<hash of talk.mp4>` stands for the hash that `media_import` gave.

<!-- Made from src/guide.txt by scripts/agent_guide.py. Change it there. -->
"""


def page(text):
    out, names = [], []
    for part in re.split(r"(?m)^=== ", text)[1:]:
        head, body = part.split("\n", 1)
        name, title, about = head.split(" | ")
        names.append(f"- [{title}](#{re.sub('[^a-z0-9 -]', '', title.lower()).replace(' ', '-')}): {about}")
        out.append(f"## {title}\n\n{body.strip()}\n")
    return HEAD + "\n" + "\n".join(names) + "\n\n" + "\n".join(out)


if __name__ == "__main__":
    made = page(SOURCE.read_text(encoding="utf-8"))
    if "--check" in sys.argv:
        if not PAGE.exists() or PAGE.read_text(encoding="utf-8") != made:
            sys.exit("docs/agent-guide.md is not made from src/guide.txt: run python3 scripts/agent_guide.py")
    else:
        PAGE.write_text(made, encoding="utf-8", newline="\n")
