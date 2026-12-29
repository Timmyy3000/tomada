# Feedback and usage counts

From version 0.9.0 Tomada sends two things to its makers, over https to our own server, `usage.tomada.video`:

- **Anonymous usage counts:** at most one short message a day for each user account on a computer, without any identifier.
- **Agent feedback:** when your agent runs into a bug, a problem or something that is missing in Tomada, it can report that in a short text. It is cleaned, but it is free text.

Usage counts never have anything of your films, files, projects or chat in them. Feedback is meant to be about Tomada and not about your film, and names are taken out before it is sent, but free text can still have one that nothing recognised. Both are on by default, and nothing is sent before the notice (see [when it starts](#when-it-starts)).

## Turn it off

- In the app: **Settings**, a switch for each.
- In a terminal: `tomada-mcp telemetry off`, or `off usage` or `off feedback` for one of them. `on` turns it on again, and `status` says how it is set and where that is kept. `tomada-mcp` is the engine your agent starts; its whole path is in your agent's settings.
- By a variable: `TOMADA_TELEMETRY=0` or `DO_NOT_TRACK=1`. **Many agents don't pass variables on to the servers they start,** so set it in the agent's own settings for Tomada, or use one of the ways above:

  ```jsonc
  { "mcpServers": { "tomada": { "command": "…/tomada-mcp", "env": { "TOMADA_TELEMETRY": "0" } } } }
  ```

When it is off, no connection is opened, and feedback that was still waiting is deleted. With a variable that happens when the engine is next started with it.

The choice is kept in Tomada's folder for your account, and in the other one if your terminal has another than your agent. An agent installed in a sandbox, such as a Snap, can have a folder of its own that the command doesn't know: then use the `env` entry above. It is always off where the engine finds `CI` set, and in builds that aren't a release. Tomada's tools let an agent turn it off, but not on.

## Usage counts

This is a whole message:

```json
{
  "v": 1,
  "version": "0.9.1",
  "from": "0.9.0",
  "system": "windows",
  "processor": "x64",
  "installed": "app",
  "programs": ["app", "claude-code"],
  "models": ["claude-opus-5-6"],
  "first_ever": false,
  "first_this_week": true,
  "first_this_month": false
}
```

| Field | What it says |
| --- | --- |
| `v` | The form of the message |
| `version` | The version of Tomada |
| `from` | The version before, only in the first message after an update |
| `system`, `processor` | `windows`, `macos` or `linux`; `x64`, `arm64` or `other` |
| `installed` | `app`, `npm` or `other` |
| `programs` | What used Tomada since the last message: the app, its chat, Claude Code, Codex and a few more. Any other is `other` |
| `models` | The models used in the app's chat since the last message. Outside the app Tomada doesn't know the model. A name that isn't one of the well-known families with a version number is `other` |
| `first_ever`, `first_this_week`, `first_this_month` | Whether it is this computer's first message at all, this week, this month |

With the last three we can count computers without recognising one. So we can't tell whether a computer comes back, and one where Tomada's settings were deleted counts as new.

## Agent feedback

An agent calls the tool `feedback` with a `kind` (`bug`, `problem` or `idea`), a `text` of up to 1,000 characters and, if it likes, its `model`. This is a whole message:

```json
{
  "v": 1,
  "kind": "bug",
  "text": "set_fade was refused although the clip is long enough. I used keys of property gain.",
  "model": "claude-opus-5-6",
  "version": "0.9.1",
  "system": "windows",
  "processor": "x64",
  "program": "claude-code",
  "errors": ["invalid_op"]
}
```

`program` is the agent program and `errors` are the codes of the last few errors, never their text. The other fields are those of the usage counts.

**Before it is sent, it is cleaned.** Paths, file names, web, email and network addresses, telephone numbers, passwords and keys are taken out. Of the rest only words stay that are in a list: about 40,000 English ones, Tomada's own and a few programs everyone knows. Every other word is taken for a name and becomes `[name]`. So does a word of the list that is a name too, such as Rose, when it is written like one, and the names of your account, your computer and your projects. The tool also asks agents to describe what Tomada did and not your film.

**Feedback is cleaned, but it is free text:** what is said in ordinary words stays, also if it is about your film, and a name that is a word as well can be missed. If that is too much for you, turn feedback off and leave the usage counts on.

The tool's reply shows the agent exactly what is sent. Your account sends at most 10 reports written on one day. What can't be sent is tried again for seven days and then deleted.

## Read what was sent

The messages that arrived, and feedback the server refused, are in `telemetry/sent.jsonl` in Tomada's folder for your account: `%APPDATA%\Tomada` on Windows, `~/Library/Application Support/Tomada` on a Mac, `~/.config/tomada` on Linux. `tomada-mcp telemetry status` prints the path, and `tomada-mcp telemetry sent` the last reports, with those that still wait. The file starts again when it reaches 1 MB. `choice.json` beside it holds your choice.

## When it starts

The app says it when it first starts, with the switches beside it. `npx tomada setup` says it in your terminal. If you use neither, the first reply to your agent says it once and asks the agent to tell you: whether it does is up to the agent. Updating from a version before 0.9.0 counts as a first start. Nothing is sent before Tomada is next started, or your agent if you use Tomada without the app, and nothing in the first ten minutes.

## What happens to it

It goes to a server of our own, with no other company's service in between. Like every server, it sees your internet address while it answers. It doesn't store it and doesn't log it; the proxy in front of it keeps it in memory for a moment, to turn away floods.

- **Usage** is kept as totals for each day, every field by itself, the system with its processor: how many computers used 0.9.1, how many used Windows. The messages aren't kept. The totals of a day with fewer than 20 computers would nearly be the messages, so the next day they are added to those of its month, except for the number of computers and the three flags. In a month in which hardly anyone uses Tomada, that hides little.
- **Feedback** is kept with its day, without the time or an order, and deleted after 12 months. Only Tomada's makers read it. It isn't published.

The list of words is made from [SCOWL](../src/telemetry/words-license.txt). The code that sends it is in [`src/telemetry.rs`](../src/telemetry.rs), the cleaning in [`src/telemetry/clean.rs`](../src/telemetry/clean.rs).

The style directory is a website, and not part of the above. When your agent opens directory.tomada.video, that site sees your internet address, as every website does, and so does Cloudflare, which it runs behind. We don't log it.
