import { describe, expect, it } from "vitest";
import { cleanEngineMessage, kHz, plainEngineError, plainError } from "../errors";
import { EngineError, type EngineErrorCode } from "../mcp";

const FOOTER = `. Nothing was committed; branch "main" is still at revision 0`;
const RAW_96K = `ops[1]: "DocsydeRelaunch.mp4" has 96000 Hz audio and the timeline is 48000 Hz; resampling is not supported yet${FOOTER}`;

/** No op index, branch name or revision number may reach people. */
const noInternals = (text: string) => {
  expect(text).not.toMatch(/ops\[\d+\]/);
  expect(text).not.toMatch(/branch|revision|Nothing was committed/i);
  expect(text.trim()).not.toBe("");
};

describe("engine errors in plain words", () => {
  it("says the founder's 96 kHz refusal plainly and keeps the engine's words as detail", () => {
    const out = plainEngineError("invalid_op", RAW_96K);
    expect(out.text).toBe("DocsydeRelaunch.mp4 can't be added yet: its sound is 96 kHz and this project is 48 kHz.");
    expect(out.detail).toBe(RAW_96K);
    noInternals(out.text);
  });

  it("formats sample rates", () => {
    expect(kHz(48000)).toBe("48 kHz");
    expect(kHz(44100)).toBe("44.1 kHz");
    expect(kHz(22050)).toBe("22.1 kHz");
  });

  it("strips the op index and the not-committed footer", () => {
    expect(cleanEngineMessage(`ops[12]: something odd happened${FOOTER}`)).toBe("Something odd happened.");
    expect(cleanEngineMessage(`ops[0]: no footer here`)).toBe("No footer here.");
    expect(cleanEngineMessage("Already a sentence.")).toBe("Already a sentence.");
    expect(cleanEngineMessage(`ops[3]: ${FOOTER.slice(2)}`)).toBe("");
  });

  it("rephrases the timeline refusals the desktop can hit", () => {
    const cases: [string, string, string][] = [
      ["invalid_op", `ops[0]: "a.wav" has 6 audio channels; only mono and stereo are supported${FOOTER}`, "a.wav can't be added yet: its sound has 6 channels, and only mono and stereo sound is supported."],
      ["invalid_op", `ops[0]: "still.png" has no audio stream${FOOTER}`, "still.png has no sound."],
      ["invalid_op", `ops[1]: "song.mp3" has no video stream${FOOTER}`, "song.mp3 has no picture."],
      ["invalid_op", `ops[2]: clip "c-1" would overlap "c-2" (1 .. 3) on Audio track 2; use another track or move it${FOOTER}`, "That would overlap another clip on A3."],
      ["invalid_op", `ops[0]: clip "c-1" would overlap "c-2" (0 .. 1) on Video track 0; use another track or move it${FOOTER}`, "That would overlap another clip on V1."],
      ["invalid_op", `ops[0]: source_in + duration is 3 s but the video of "beach.mov" ends at 2 s (2.000000); shorten the clip to at most 1 s${FOOTER}`, "That runs past the end of beach.mov."],
      ["invalid_op", `ops[0]: clip "x" would start at -1/30 s, before the start of the timeline${FOOTER}`, "That would start before the beginning of the timeline."],
      ["invalid_op", `ops[0]: media "abc" is not imported; call media_import first${FOOTER}`, "That media isn't in this project any more. Import it again."],
      ["invalid_op", `ops[0]: no clip with id "c-9"${FOOTER}`, "That clip isn't in the project any more."],
      ["invalid_op", `ops[0]: track must be between 0 and 63${FOOTER}`, "There can be at most 64 tracks of each kind."],
      ["invalid_op", `ops[0]: move_clip changes nothing${FOOTER}`, "Nothing to change there."],
      ["not_found", `the file at "media/clip.mp4" has changed since it was imported (sha256 is now abc); x is needed and a different file is never used in its place`, "clip.mp4 has changed since it was imported. Import it again to use the new version."],
      ["unsafe_path", `"exports/First cut.mp4" already exists; pass overwrite: true to replace a video, or choose a new name`, "First cut.mp4 already exists, and Tomada never replaces a file. Move or rename it, then try again."],
      ["unsafe_path", `the directory of "exports/First cut.mp4" does not exist`, "The exports folder doesn't exist in the workspace."],
      ["invalid_request", "a render is limited to 216000 frames; choose a shorter range", "The timeline is too long to export in one go. The limit is 216,000 frames."],
      ["invalid_request", "an .mp4 needs even canvas dimensions; render to .mkv instead", "MP4 needs an even frame width and height, and this project's frame size is odd."],
    ];
    for (const [code, raw, text] of cases) {
      const out = plainEngineError(code, raw);
      expect(out.text, raw).toBe(text);
      expect(out.detail).toBe(raw);
      noInternals(out.text);
    }
  });

  it("covers every code the client knows with a non-empty sentence free of internals", () => {
    const codes: EngineErrorCode[] = [
      "stale_revision",
      "invalid_op",
      "batch_conflict",
      "nothing_to_undo",
      "not_found",
      "unsafe_path",
      "invalid_request",
      "corrupt",
      "io",
      "render",
      "media",
      "unsupported",
      "protocol",
      "timeout",
      "engine_exited",
    ];
    for (const code of codes) {
      const raw = `ops[4]: some engine text for ${code}${FOOTER}`;
      const out = plainEngineError(code, raw);
      noInternals(out.text);
      expect(out.detail).toBe(raw);
      // Codes with fixed sentences never show the engine's text; the rest show it cleaned.
      if (["invalid_op", "not_found", "invalid_request", "unsupported"].includes(code)) expect(out.text).toBe(`Some engine text for ${code}.`);
      else expect(out.text).not.toMatch(/some engine text/);
    }
  });

  it("gives fixed sentences where the engine's text isn't for people", () => {
    expect(plainEngineError("stale_revision", `expected_revision 3 is not the tip of branch "main", which is at revision 4. Read the current state, then retry with 4`).text).toMatch(/changed elsewhere/);
    expect(plainEngineError("engine_exited", "The engine stopped (exit code 101). Last output:\nthread 'main' panicked").text).toBe("The engine stopped. Restart Tomada to keep editing.");
    expect(plainEngineError("timeout", "The engine didn't answer edit_apply within 30 s.").text).toMatch(/may still go through/);
    expect(plainEngineError("media", "ffprobe failed: exit status 1").text).toBe("Tomada couldn't read or write a media file.");
  });

  it("falls back to the cleaned text for unknown codes", () => {
    const raw = `ops[7]: the frobnicator is out of range${FOOTER}`;
    expect(plainEngineError("frobnicate_failed", raw)).toEqual({ text: "The frobnicator is out of range.", detail: raw });
  });

  it("never returns an empty message", () => {
    expect(plainEngineError("invalid_op", "").text).toBe("That didn't work.");
    expect(plainEngineError("brand_new", `ops[0]: ${FOOTER.slice(2)}`).text).toBe("That didn't work.");
    // A name that breaks the pattern falls back to the cleaned text, not to nothing.
    expect(plainEngineError("invalid_op", `ops[1]: "" has 96000 Hz audio and the timeline is 48000 Hz${FOOTER}`).text).toBe(`"" has 96000 Hz audio and the timeline is 48000 Hz.`);
  });

  it("leaves the client's own plain messages alone, with no detail", () => {
    const msg = "The engine can only add a track above the top picture track or below the last sound track.";
    expect(plainEngineError("unsupported", msg)).toEqual({ text: msg });
    expect(plainError(new EngineError("invalid_op", "That media isn't in this project."))).toEqual({ text: "That media isn't in this project." });
  });

  it("keeps non-engine errors as they are", () => {
    expect(plainError(new Error("Disk full."))).toEqual({ text: "Disk full." });
    expect(plainError(undefined)).toEqual({ text: "That didn't work." });
  });
});
