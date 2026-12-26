# Feedback and usage counts

From version 0.9.0 Tomada sends two things to its makers, over https to `tomada.video`:

- **Usage counts:** at most one short message a day for each computer, without any identifier.
- **Agent feedback:** when your agent runs into a bug, a problem or something that is missing in Tomada, it can report that in a short text.

Your films, their files and names, your projects and your chat are never sent. Both are on by default, and nothing is sent before you were told.

## Turn it off

- In the app: **Settings**, a switch for each.
- In a terminal: `tomada-mcp telemetry off`, or `off usage` or `off feedback` for one of them. `on` turns it on again, and `status` says how it is set. `tomada-mcp` is the engine your agent starts; its whole path is in your agent's settings.
- For everything on a computer: set the variable `TOMADA_TELEMETRY=0` or `DO_NOT_TRACK=1`.

When it is off, no connection is opened, and nothing is kept to be sent later. It is always off where `CI` is set, and in builds that aren't a release.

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

An agent calls the tool `feedback` with a `kind` (`bug`, `problem` or `idea`), a `text` of up to 2,000 characters and, if it likes, its `model`. This is a whole message:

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

**Before it is sent, Tomada takes out** paths, file names, web and email addresses, network addresses, telephone numbers, long strings that look like keys, the names of the computer and of your user account, the names of the projects the agent worked on, and whatever stands in quotes and isn't one of Tomada's own words. The tool also asks agents to describe what Tomada did and not your film.

**That lowers the risk, but can't rule it out:** it is free text, and a program doesn't recognise every name. If that is too much for you, turn feedback off and leave the usage counts on.

The tool's reply shows the agent exactly what is sent. A computer sends at most 20 a day. What can't be sent is tried again for seven days and then deleted.

## Read what was sent

Every message that was sent is in `telemetry/sent.jsonl` in Tomada's folder for your account: `%APPDATA%\Tomada` on Windows, `~/Library/Application Support/Tomada` on a Mac, `~/.config/tomada` on Linux. `tomada-mcp telemetry status` prints the path. The file starts again when it reaches 1 MB. `choice.json` beside it holds your choice.

## When it starts

The app says it when it first starts, with the switches beside it. Without the app, the first reply to your agent says it once and asks it to tell you. Updating from a version before 0.9.0 counts as a first start. Nothing is sent in that session, nor in the first ten minutes after.

## What happens to it

It goes to a server of our own. Like every server, it sees your internet address while it answers. It doesn't store it and doesn't log it; the proxy in front of it keeps it in memory for a moment, to turn away floods.

- **Usage** is kept as totals for each day, every field by itself: how many computers used 0.9.1, how many used Windows. The messages aren't kept.
- **Feedback** is kept with its day, not the time, and deleted after 12 months. Only Tomada's makers read it. It isn't published.

The code that sends it is in [`src/telemetry.rs`](../src/telemetry.rs), the cleaning in [`src/telemetry/clean.rs`](../src/telemetry/clean.rs).
