# Building and testing Tomada

Run these commands from the repository root.

## Build and test

Needs Rust 1.91.1 (picked up from `rust-toolchain.toml`), a C compiler for the bundled SQLite, and a Vulkan, DX12 or Metal adapter. A software adapter such as Mesa llvmpipe is enough. Video and audio need the `ffmpeg` and `ffprobe` programs on `PATH`, or named by `TOMADA_FFMPEG` and `TOMADA_FFPROBE`, built with libx264, FFV1 and AAC. Tested with FFmpeg 6.1.

```
cargo test
```

The tests start the real `tomada-mcp` binary and talk MCP to it. On llvmpipe, run them with `cargo test -- --test-threads=1`: tests that open a renderer at the same time in one process crash its Vulkan loader. [cargo-nextest](https://nexte.st) gives each test a process of its own, so `cargo nextest run` can run several at once; `.config/nextest.toml` names the tests that measure time and must run alone. It doesn't run doc tests: `cargo test --doc` does.

`tests/e2e.rs` covers stills: initialize, tool listing and calls; placing, editing and undoing a title; ink bounds checked against the PNG on disk; a failed batch leaving nothing behind; stale revisions; output path safety; a server restart; and replay through the SDK with identical state and pixels on the same adapter.

`tests/first_cut.rs` covers the first cut. It generates synthetic media, lays a founder's dialogue under a muted screen insert, branches, and moves the insert six frames earlier. The test works out the expected result on its own: it picks each source frame with its own arithmetic and decodes the sources and the rendered files with FFmpeg directly. It checks that

- both boundaries of the insert move by exactly six frames, with its source in-point and duration unchanged
- every frame of both versions is the right source frame, and the two versions differ only inside the union of the two insert ranges
- the dialogue is sample-identical between the versions and to the source, and the insert's own sound never leaks
- a retried request applies once, and a stale one is refused
- a range preview holds the same frames and samples as the full render
- both versions survive a server restart and replay through the SDK to the same states and the same bytes
- missing or changed media is named by hash and never replaced by another file
- the exported timeline has the same cut points, links that resolve, and a report that lists every loss

It also covers a 30000/1001 fps timeline with clips that fall between frames, a clip smaller than the canvas, a title over moving video, and opening an M0 project.

`tests/editable_type.rs` covers editable type. Over MCP alone, an agent lays out a logo, a headline and a right-to-left line, replaces one word of the headline and edits one path of the logo. The test checks that

- the named ranges before the edit keep their numbers, their text and their exact pixels; the one after it still selects the same word
- the other layers and the other paths report the same shaping, bounds and measured ink, and no pixel changes outside the edited word or path
- an edit that would cut through a named range is refused and says which
- undo restores each state and each frame byte for byte, and after a restart every revision replays through the SDK to the same pixels

The SDK tests check combining accents (composed and decomposed spellings give the same ink; stacked marks sit over their letter), ligatures (one cluster, one glyph, and off under tracking), kerning, Arabic joining forms and right-to-left order, a mixed-direction line with font fallback, that rendered ink matches the outlines edge for edge with nothing clipped, that a missing glyph is an error, how ranges follow insertions and deletions, exact placement of SVG paths, even-odd fill, every refusal of the SVG subset, and every stated limit.

`tests/motion.rs` covers motion on a quarter-size canvas. Over MCP alone, an agent builds a sequence with a headline that lands out of depth, squashes, opens its tracking and lets a camera through its first O, over a rule drawn by length; then changes MOTION to MOTIONLAB. The test checks that

- single frames asked for in a shuffled order, for both headlines, are the frames that played, and still are after a restart
- from some frame on the O's outline holds the whole canvas, the headline leaves no ink, and the frame equals the frame of a revision without the headline, pixel for pixel
- the two headlines differ only while the headline is on screen, and the sound not at all

The SDK tests work out every channel of every letter at every frame with their own arithmetic, and where depth, squash, tracking and the camera put each letter; check that a stroke grows from its start by the trimmed length; that removing, replacing and undoing a motion restore states and pixels; and every refusal, such as a camera target that no longer exists or depth behind the viewer.

`tests/incremental.rs` covers incremental rendering on a quarter-size canvas: two shots with a headline that lands out of a blur, a drawn rule, a second blurred line and a translucent layer overlapping both. Every incremental render in it is compared frame for frame with a clean one. The test checks that

- an edit to a layer of one shot draws exactly that layer's frames and takes the other shot from the cache, also over MCP and after a restart
- moving a clip, changing its source in-point and changing the sound never serve a frame or a sample from before the edit
- ranges, single frames, branches and undo share frames, and a clean render neither reads nor fills the cache
- the cache stays within its limit while a render runs, and truncated or altered entries are dropped and redrawn
- a blurred layer is the Gaussian of the sharp one, worked out separately, on black and over a picture, up to the canvas edge

`tests/effect_files.rs` covers effect files. An agent with nothing but the tools reads the example, is told the line of a mistake, stores its look, sees it on a sheet and puts it on a clip with keys. The tests work out what a file must draw on their own and check that

- values and keys, on numbers, colours and points, reach the picture at every frame, cached and clean alike, and undo, redo and replay reach the same states
- a clip keeps its version until it is given another, and cutting or moving a clip whose effect reads the time changes no frame
- an effect from another computer is not drawn until allowed there, also when its frame is in the cache
- an effect that never ends is refused; were one to get past the check, the call that draws it fails in time and the server goes on. That test runs on llvmpipe only and is skipped where there is none.

## What GitHub runs

The **CI** workflow (`.github/workflows/ci.yml`) tests every push to `main`, `release/**`, `feat/**`, `ci/**` and `ui2/**`, and pull requests. Its last job, **CI passed**, is the one answer: it says yes only if every other job passed or was left out on purpose, and if every engine test ran exactly once.

- **Engine:** four jobs share the files of `tests/`, by the times in `scripts/ci_test_times.json`; each builds the engine and its own files. The unit tests in `src/` that need neither ffmpeg nor a graphics driver run first, right after the build, and answer within two minutes; the others follow in a job of their own. A file that isn't in the times runs all the same; when the jobs drift far apart, download the `engine-results-*` artifacts of a run and write the file again with `python3 scripts/ci_shards.py times --junit $(find . -name junit.xml)`.
- **App:** the types, the tests without an engine and the build in one job; the tests against this tree's engine and the last release's in another. The native part (`desktop/src-tauri`) is compiled and tested on Windows in a third, when something in it changed.
- **A test that fails gets one second try,** alone (`scripts/ci_again.py`); in the app its whole file runs again. If it passes then, the job is green, and the run says "Passed on its second try". There is none when more than five fail at once, or when anything but a test failed as well. `python3 scripts/ci_chance.py` lists the tests of the last days that needed one, the most frequent first. Each is a fault, of the test or of what it tests, and stays on the list until it is mended. On `main` and `release/**` such a run is red, with the test named: somebody decides, and **Re-run failed jobs** is the yes to every test named so far. Another one that needs a second try then is asked about again.
- **What is left out:** `scripts/ci_plan.py` compares the commit with an earlier one where CI passed. If only words differ (`docs/`, and the `.md` files no program reads), nothing else runs. If only `desktop/` differs, `feat/**` and `ci/**` leave out the engine's own tests. If of the engine only files of `tests/` differ, those branches run just these files, in as few jobs as they fill. `main`, `feat/redesign` and `release/**` always run everything, and so does a run started by hand or started again. `next` starts from commits that the merge queue had tested in full, so a branch from there is compared with those.

**Re-run failed jobs** on the run's page runs only the jobs that were red.

The **Installer** workflow is described in [install.md](install.md#how-the-installer-is-built).


## The merge queue

`scripts/merge_queue.py` merges branches that were read, and has CI run once on several of them together. One process does it, on a computer of the maintainers.

```sh
python3 scripts/merge_queue.py ready feat/x 1a2b3c4d   # this commit of the branch was read, and may go in
python3 scripts/merge_queue.py withdraw feat/x
python3 scripts/merge_queue.py status
python3 scripts/merge_queue.py run                     # the queue itself
```

`--next`, or `TOMADA_NEXT`, names another branch to merge into than `next`: `next/0.9`, for example. A mark is for one of them. One queue runs at a time, so that only one full run does.

- **Ready** means one commit, not a branch: what is pushed later stays out until it is marked as well. Only who may push to this repository can mark, and only commits of its own branches count, never those of a pull request from elsewhere.
- **A round:** all that is ready goes on top of `next`, in the order it was marked, on the branch `queue/next/trial`. There **CI** and the **Windows check** run in full. When both are green, `next` moves to exactly that commit. When somebody moves `next` by hand meanwhile, the round is cancelled and begins again.
- **A release goes first.** While a run of a tag `v…` or of a `release/…` branch has a job that waits for a machine or is at work, the queue starts nothing. When such a job waits while a round is running, the queue ends its own unfinished runs, and starts them again afterwards. That is nobody's fault, and what was green stays green. Jobs for a Mac don't count, as the queue uses none. It never touches the runs of others.
- **When it is red,** the queue looks for the branch that did it: it leaves out the one that looks most like it, by what failed and what each branch changed, and halves when none does. What is green goes in at once. The one that is left is tried alone before it is blamed, and a second time when no test failed, as a machine can break too. Then it stays out, with the failed tests named. Mend it, and have it marked again. When `next` itself is red, nobody is blamed: the queue stops and says so.
- **The contract's number** is given at the merge. A branch that changes the contract writes `0.999.0` for it, in `src/contract.rs` and wherever else it stands: the docs, the tests, and the app where it asks how old an engine is (`olderThan("0.999.0")`). That is a version above every other, so all of it works on the branch. The queue puts the next number in every one of these places. **Keep `0.999.0` when you merge `next` into your branch,** also where that has a real number by now. A branch that picks a number itself stays out, and so does one that leaves `0.999.0` anywhere it can't be filled in. CI refuses it on `main` and on release branches.
- **A new operation of `edit_apply`** gets a line in `src/tools.json` with all its fields. If not every film needs it, `line` beside its `description` says in one line what it is for, in which units and from when its values count, and what it does by default: agents then see only that and what the operation must have, and `guide` with its name gives the rest. Nothing that another operation leans on may stand in the full text alone.
- **What it settles by itself:** `docs/agent-guide.md` is made anew. When two branches change the list of topics in `src/tools.json`, it comes from `src/guide.txt`. What a branch adds to `CHANGELOG.md` goes under one "Unreleased" at the top, also when a release came in between. The released versions stay as they are, and a branch that changes one is left out. An entry that is there already, word for word, is not added again. When two only read alike, both stay, and the round says so with `LOOK`. Any other clash leaves the later branch out, without a run: merge `next` into it and have it marked again.
- **Addresses:** a branch with a commit whose author or committer has another address than one of `…@users.noreply.github.com` stays out, as everyone can read them. The queue's own merges have such an address, whatever git is set to on its computer.
- **It runs no program of a branch** on the computer it is on, and takes none that adds a symbolic link. A branch that changes `scripts/agent_guide.py` brings its page along.
- It never forces a push, and moves no branch but `next` or `next/…`.

## The chat's agents

The chat runs the person's own Claude Code or Codex with all it can do in a terminal, and with their settings, MCP servers, skills and instructions. `desktop/agent-host/` starts them. It adds Tomada's tools and a short introduction, picks one of the program's own ways of asking, and shows its questions. There is no list of allowed versions, tools or commands.

- **Ask first** is Claude Code's `acceptEdits`, and Codex's `on-request` with its `workspace-write` sandbox. **Full access** is `bypassPermissions`, and `never` with `danger-full-access`.
- **Codex on Windows:** where its sandbox isn't set up, it asks before every command by itself. The sandbox called `unelevated` doesn't keep a command offline that ignores the proxy settings, so Tomada has Codex ask before every command there too (`untrusted`).
- **"Always allow"** is a rule of the program's own. Codex keeps its rules in the person's Codex settings. Claude Code would write them into the project's folder, so Tomada keeps them and hands them back.
- **What a project's folder brings** (`.claude`, `.codex`, `.agents`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`, also in the folders above) can start programs, and may come from somebody else. Neither program asks about it when another one runs it, and Codex even writes the folder down as trusted. So Tomada asks once, and again when something changes there that can start a program (`folder.ts`).
- **Stop** ends a running command with its children. Codex leaves it running by itself, so Tomada asks it to clean up.

The **New Claude Code and Codex** job tries the newest of both each day on Windows, macOS and Linux, with a made-up model and no account. A line with `FAIL` says what no longer holds. To try one here: `bun desktop/scripts/check-agents.mjs claude <claude program>`, or `codex` with the Codex program. A part's name behind it runs that part alone. `bun desktop/scripts/chat.mjs claude film.toma "Cut the first second"` is a whole chat without the app's window, with your own account.

## Fixtures and licences

- `fixtures/still.png` is synthetic, generated by `examples/make_fixture.rs`.
- No video or audio is checked in. `examples/make_media.rs` generates the test media from FFmpeg's built-in test patterns and tone generators, with the same bytes on every run of one FFmpeg build.
- `fixtures/mark.svg` and `fixtures/underline.svg` are synthetic and written by hand for the tests.
- `fixtures/fonts/Inter-Bold.otf` is Inter 4.1 by The Inter Project Authors, from <https://github.com/rsms/inter/releases/tag/v4.1>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-Inter.txt`.
- `fixtures/fonts/NotoSansArabic-Bold.ttf` is Noto Sans Arabic Bold (unhinted static TTF) by The Noto Project Authors, from <https://github.com/notofonts/notofonts.github.io/tree/main/fonts/NotoSansArabic>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-NotoSansArabic.txt`.
- `fixtures/fonts/NotoSerif-Bold.ttf` is Noto Serif Bold (unhinted static TTF) by The Noto Project Authors, from <https://github.com/notofonts/notofonts.github.io/tree/main/fonts/NotoSerif>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-NotoSerif.txt`.
- `fixtures/fonts/NotoEmoji-few-Bold.ttf` is Noto Emoji at weight 700, cut from the variable `NotoEmoji[wght].ttf` in <https://github.com/google/fonts/tree/main/ofl/notoemoji> with fontTools and subset to a few emoji with their joined forms, © 2013 Google LLC, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-NotoEmoji.txt`.
- `fixtures/faded-groups/` is synthetic: a project of coloured boxes and pictures of it, made by the engine of contract 0.52.0.
- `fixtures/old-svg/` is synthetic: a project with a small drawing written by hand and pictures of it, made by the engine of contract 0.52.0.
- `fixtures/captions/` is synthetic: a gradient, and pictures of captions on it drawn by the engine of contract 0.49.0, which `tests/caption_defaults.rs` holds later engines to.
- The other fonts are unmodified. Shaping uses [HarfRust](https://github.com/harfbuzz/harfrust) (MIT), with `unicode-bidi`, `unicode-script` and `unicode-segmentation` (MIT or Apache-2.0); SVG is read with `roxmltree` (MIT or Apache-2.0).

## Versions

Tomada follows [Semantic Versioning](https://semver.org). While it is in alpha, the first number stays 0:

- **0.1.1, a patch:** fixes only. Nothing new to learn, and projects open as before.
- **0.2.0, a minor version:** new features, or a change that an older version can't read.

The first release, 0.1.0-alpha.1, came before this rule. Releases stay marked as pre-releases on GitHub until 1.0.
