import engineMedia from "../../../../../src/media.rs?raw";
import { describe, expect, it } from "vitest";
import { cleanEngineMessage, plainEngineError, plainError } from "../errors";
import { lackingOriginals } from "../engineClient";
import { EngineError, type EngineErrorCode } from "../mcp";

const FOOTER = `. Nothing was committed; branch "main" is still at revision 0`;
const RAW_6CH = `ops[1]: "DocsydeRelaunch.mp4" has 6 audio channels and only mono and stereo can be placed; there is no downmix, so make a stereo copy of the file and import that${FOOTER}`;

/** No op index, branch name or revision number may reach people. */
const noInternals = (text: string) => {
  expect(text).not.toMatch(/ops\[\d+\]/);
  expect(text).not.toMatch(/branch|revision|Nothing was committed/i);
  // An op or field name (set_gain, source_in); a file name (DJI_0001.MP4) has an extension and may stay.
  expect(text).not.toMatch(/\b[a-z]+(?:_[a-z0-9]+)+\b(?!\.\w)/i);
  expect(text.trim()).not.toBe("");
};

describe("engine errors in plain words", () => {
  it("says a refusal plainly and keeps the engine's words as detail", () => {
    const out = plainEngineError("invalid_op", RAW_6CH);
    expect(out.text).toBe("DocsydeRelaunch.mp4 can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported.");
    expect(out.detail).toBe(RAW_6CH);
    noInternals(out.text);
  });

  it("says what stands in the way of another speed", () => {
    const says = (m: string) => plainEngineError("invalid_op", `ops[0]: ${m}${FOOTER}`).text;
    const out = [
      says('clip "talk" would last 8 s and needs 2 s more room before clip "next" at 6 s. Give push true to move the later clips along, or a duration that fits'),
      says('clip "next-sound", which is linked to "next", has to move along to 4 s, where clip "music" is in the way; move or trim that one first, or unlink it with link_clips'),
      says('clip "talk-sound" would be at 1 .. 9 s to stay in step, where clip "music" is until 3 s; move or trim that one first'),
      says('the hold cuts the sound of clip "talk" at 1/2 s, and "talk-sound" fades in until 1 s: hold another frame or for another duration, or shorten the fade with set_fade first'),
    ];
    expect(out.map((t) => t.split(/[.:]/)[0])).toEqual(["The next clip is in the way", "The later clips can’t all move along", "Its picture or sound would land on another clip", "The sound fades in or out at this frame"]);
    out.forEach(noInternals);
  });

  it("says why a group can't", () => {
    const says = (m: string) => plainEngineError("invalid_op", `ops[0]: ${m}${FOOTER}`).text;
    const out = [
      says('clip "c1" of group "Boss fight" would be at 1/3 .. 5/3 s on video track 0, where clip "c2" is at 0 .. 2/3 s; nothing was moved. Move or trim that one first, or give push true to move what comes later along'),
      says('clip "c1" is locked with its group "Boss fight"; unlock that first with set_group, or the group around it that is locked, in an op of its own'),
      says('transition "t1" is on clip "c1", which is locked with its group "Boss fight"; unlock that first with set_group, or the group around it that is locked, in an op of its own'),
      says('group "Boss fight" has captions in it or behind it, and the caption track is locked; unlock it with set_caption_track first'),
      says('group "Boss fight" is locked; unlock it first with set_group, locked false, in an op of its own'),
    ];
    expect(says('cues cannot overlap: cue "q3" runs from 11/6 s to 2 s and cue "q2" from 19/10 s to 13/6 s once every operation is done. Move or shorten one of them in the same edit')).toBe("A caption would land on another one. Move or shorten one of them first.");
    expect(out).toEqual([
      "“Boss fight” can’t go there: another clip or caption is in the way, or the film begins.",
      "The group “Boss fight” is locked. Unlock it first.",
      "The group “Boss fight” is locked. Unlock it first.",
      "“Boss fight” has captions in it, and the captions are locked. Unlock them first.",
      "The group “Boss fight” is locked. Unlock it first.",
    ]);
  });

  it("says how to ungroup what has motion blur of its own", () => {
    const refusal = 'group "Intro" is drawn with a shutter of its own, and without it its layers would look or act otherwise; clear that first with set_group, its effects with remove_effect, or its shutter with set_shutter 0';
    expect(plainEngineError("invalid_op", `ops[0]: ${refusal}${FOOTER}`).text).toBe("“Intro” has motion blur of its own. Ask the chat to remove it, then ungroup.");
  });

  it("says what a group shown as one picture doesn't take, and that the memory ran out (0.54.0, 0.56.0)", () => {
    const why = (w: string) => plainEngineError("invalid_op", `group "Intro" has opacity keys, so it is drawn as one picture, and nothing else can lie inside a picture: ${w}${FOOTER}`).text;
    const out = [
      why('clip "x" is drawn between its clip "a" and its clip "b", from 1 s on. Put it in the group too, or take it under or over all of the group: a clip to another track with move_clip, a layer with below_track in set_layer, or added again with another index'),
      why('transition "t" makes one picture of clip "a" and clip "x", and only one of them is in the group. Remove the transition, or put both clips in the group'),
      plainEngineError("invalid_op", `ops[0]: group "Intro" has clips in it, and a clip is scaled the same across and down: give its scale keys one number, not x and y${FOOTER}`).text,
      plainEngineError("invalid_op", `ops[0]: clips "a" and "b" cannot be joined: their motion blur differs; give both the same with set_shutter first${FOOTER}`).text,
      plainEngineError("out_of_memory", "The computer ran out of memory, so this was stopped before it was done. FFmpeg had too little for reading \"x.mp4\". Close other programs, or render a shorter part at a time, then try again.").text,
    ];
    expect(out).toEqual([
      "“Intro” is shown as one picture, so nothing else can lie between its parts. Put it in the group too, or above or below all of it.",
      "“Intro” is shown as one picture, and a transition joins a clip in it to one outside. Remove the transition, or put both clips in the group.",
      "“Intro” is stretched in one direction, and clips can’t be. Ask the chat to scale it the same both ways first.",
      "Couldn’t join: the clips have different motion blur.",
      "The computer ran out of memory, so this was stopped and nothing was kept. Close other programs, then try again.",
    ]);
    out.forEach(noInternals);
  });

  it("strips the op index and the not-committed footer", () => {
    expect(cleanEngineMessage(`ops[12]: something odd happened${FOOTER}`)).toBe("Something odd happened.");
    expect(cleanEngineMessage(`ops[0]: no footer here`)).toBe("No footer here.");
    expect(cleanEngineMessage("Already a sentence.")).toBe("Already a sentence.");
    expect(cleanEngineMessage(`ops[3]: ${FOOTER.slice(2)}`)).toBe("");
  });

  it("rephrases the timeline refusals the desktop can hit", () => {
    const cases: [string, string, string][] = [
      ["invalid_op", `ops[0]: "a.wav" has 6 audio channels; only mono and stereo are supported${FOOTER}`, "a.wav can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported."],
      ["invalid_op", `ops[0]: "still.png" has no audio stream${FOOTER}`, "still.png has no sound."],
      ["invalid_op", `ops[1]: "song.mp3" has no video stream${FOOTER}`, "song.mp3 has no picture."],
      ["invalid_op", `ops[2]: clip "c-1" would overlap "c-2" (1 .. 3) on Audio track 2; use another track or move it${FOOTER}`, "That would overlap another clip on A3."],
      ["invalid_op", `ops[0]: clip "c-1" would overlap "c-2" (0 .. 1) on Video track 0; use another track or move it${FOOTER}`, "That would overlap another clip on V1."],
      ["invalid_op", `ops[0]: source_in + duration is 3 s but the video of "beach.mov" ends at 2 s (2.000000); shorten the clip to at most 1 s${FOOTER}`, "That runs past the end of beach.mov."],
      ["invalid_op", `ops[0]: clip "x" would start at -1/30 s, before the start of the timeline${FOOTER}`, "That would start before the beginning of the timeline."],
      ["invalid_op", `ops[0]: media "abc" is not imported; call media_import first${FOOTER}`, "That media isn’t in this project any more. Import it again."],
      ["invalid_op", `ops[0]: no clip with id "c-9"${FOOTER}`, "That clip isn’t in the project any more."],
      ["invalid_op", `ops[0]: track must be between 0 and 63${FOOTER}`, "There can be at most 64 tracks of each kind."],
      ["invalid_op", `ops[0]: move_clip changes nothing${FOOTER}`, "Nothing to change there."],
      ["invalid_op", `ops[0]: trimming the end of clip "c-1" to 4 s would cut into level change "g-1", which covers 3 .. 5 s; trim no further than 5 s, or change it with set_gain or remove_gain first${FOOTER}`, "Couldn’t trim: this clip has a volume change there."],
      ["invalid_op", `ops[0]: clip "c-1" would be 1 s long, less than its fades need (1 s in, 1 s out); shorten them with set_fade first${FOOTER}`, "Couldn’t trim: the clip would be shorter than its fades."],
      ["invalid_op", `ops[0]: a cut at 2 s is inside the fade in of clip "c-1", which lasts until 3 s; cut after it, or shorten it with set_fade first${FOOTER}`, "Couldn’t split there: it’s inside a fade."],
      ["invalid_op", `ops[0]: a cut at 4 s crosses level change "g-1" of clip "c-1", which covers 3 .. 5 s with a ramp of 1 s; a ramp cannot be divided without changing samples. Cut at one of its ends, or change it with set_gain or remove_gain first${FOOTER}`, "Couldn’t split there: it’s inside a volume change."],
      ["invalid_op", `ops[0]: clips "a" and "b" cannot be joined: their levels differ (0 dB and -6 dB); give both the same with set_clip_gain first${FOOTER}`, "Couldn’t join: the clips have different volumes."],
      ["invalid_op", `ops[0]: clips "a" and "b" cannot be joined: both have a level change with id "g", and the two are not one level change divided at the cut; remove or rename one with set_gain and remove_gain first${FOOTER}`, "Couldn’t join: both clips have a volume change that can’t be merged."],
      ["invalid_op", `ops[0]: clips "a" and "b" cannot be joined: there is a fade at the cut; remove it with set_fade first${FOOTER}`, "Couldn’t join: there’s a fade where they meet."],
      ["invalid_op", `ops[0]: font "Inter" is not an imported font asset; call asset_import first${FOOTER}`, "That file isn’t in this project any more. Import it again."],
      ["invalid_op", `ops[0]: set_gain needs start and end (timeline seconds) or offset and duration (seconds of the clip), not a mix of them${FOOTER}`, "Tomada couldn’t make that change."],
      // Underscored file names stay in the specific sentence.
      ["invalid_op", `ops[0]: "DJI_0001.MP4" has no audio stream${FOOTER}`, "DJI_0001.MP4 has no sound."],
      ["invalid_op", `ops[0]: "IMG_0042.MOV" has no video stream${FOOTER}`, "IMG_0042.MOV has no picture."],
      ["invalid_op", `ops[0]: "Zoom_call.wav" has 6 audio channels${FOOTER}`, "Zoom_call.wav can’t be added yet: its sound has 6 channels, and only mono and stereo sound is supported."],
      ["invalid_op", `ops[0]: source_in + duration is 3 s but the video of "GX_010.mp4" ends at 2 s (2.0); shorten the clip to at most 1 s${FOOTER}`, "That runs past the end of GX_010.mp4."],
      ["invalid_op", `ops[0]: source_in is 7 s and the audio of "GX_010.mp4" ends at 2 s (2.0): it must begin before that${FOOTER}`, "That starts past the end of GX_010.mp4."],
      ["invalid_op", `ops[0]: a text with number holds {number} once, where it is to stand, such as "{number} %"; this one is "100 %"${FOOTER}`, "Keep {number} in the text, once: that’s where the number that counts stands."],
      ["invalid_op", `ops[0]: the text holds {number} and the layer has no number: give number, such as { "decimals": 0 }, and count with keys of property number${FOOTER}`, "{number} is where a counting number stands, and this text has none. Ask the chat for one, or write it without the brackets."],
      ["unsafe_path", `"exports/First_cut.mp4" already exists; pass overwrite: true to replace a video, or choose a new name`, "First_cut.mp4 already exists, and Tomada never replaces a file. Move or rename it, then try again."],
      ["not_found", `the file at "media/DJI_0001.MP4" has changed since it was imported (sha256 is now abc)`, "DJI_0001.MP4 has changed since it was imported. Import it again to use the new version."],
      ["not_found", `abc is not at "media/IMG_0042.MOV"; restore the file, or import it from where it is now with media_import`, "IMG_0042.MOV isn’t where it was imported from. Put it back, or import it again from its new place."],
      ["not_found", `the file at "media/clip.mp4" has changed since it was imported (sha256 is now abc); x is needed and a different file is never used in its place`, "clip.mp4 has changed since it was imported. Import it again to use the new version."],
      ["unsafe_path", `"exports/First cut.mp4" already exists; pass overwrite: true to replace a video, or choose a new name`, "First cut.mp4 already exists, and Tomada never replaces a file. Move or rename it, then try again."],
      ["not_found", `the folder "exports" does not exist, so "exports/First cut.mp4" cannot be in it. Make the folder first, or give a path in one that exists`, "The exports folder doesn’t exist in the workspace."],
      ["unsafe_path", `the directory of "exports/First cut.mp4" does not exist`, "The exports folder doesn’t exist in the workspace."],
      ["invalid_request", "a render is limited to 216000 frames; choose a shorter range", "The timeline is too long to export in one go. The limit is 216,000 frames."],
      ["invalid_request", "an .mp4 needs even canvas dimensions; render to .mkv instead", "MP4 needs an even frame width and height, and this project’s frame size is odd."],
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
      "out_of_memory",
    ];
    for (const code of codes) {
      const words = code.replace(/_/g, " ");
      const raw = `ops[4]: some engine text for ${words}${FOOTER}`;
      const out = plainEngineError(code, raw);
      noInternals(out.text);
      expect(out.detail).toBe(raw);
      // Codes with fixed sentences never show the engine's text; the rest show it cleaned.
      if (["invalid_op", "not_found", "invalid_request", "unsupported"].includes(code)) expect(out.text).toBe(`Some engine text for ${words}.`);
      else expect(out.text).not.toMatch(/some engine text/);
    }
  });

  it("gives fixed sentences where the engine's text isn't for people", () => {
    expect(plainEngineError("stale_revision", `expected_revision 3 is not the tip of branch "main", which is at revision 4. Read the current state, then retry with 4`).text).toMatch(/changed elsewhere/);
    expect(plainEngineError("engine_exited", "The engine stopped (exit code 101). Last output:\nthread 'main' panicked").text).toBe("The engine stopped. Choose Restart engine to keep editing.");
    expect(plainEngineError("timeout", "The engine didn’t answer edit_apply within 30 s.").text).toMatch(/may still go through/);
    expect(plainEngineError("media", "ffprobe failed: exit status 1").text).toBe("Tomada couldn’t read or write a media file.");
  });

  it("falls back to the cleaned text for unknown codes", () => {
    const raw = `ops[7]: the frobnicator is out of range${FOOTER}`;
    expect(plainEngineError("frobnicate_failed", raw)).toEqual({ text: "The frobnicator is out of range.", detail: raw });
  });

  it("never returns an empty message", () => {
    expect(plainEngineError("invalid_op", "").text).toBe("That didn’t work.");
    expect(plainEngineError("brand_new", `ops[0]: ${FOOTER.slice(2)}`).text).toBe("That didn’t work.");
    // A name that breaks the pattern falls back to the cleaned text, not to nothing.
    expect(plainEngineError("invalid_op", `ops[1]: "" has 6 audio channels${FOOTER}`).text).toBe(`"" has 6 audio channels.`);
  });

  it("leaves the client's own plain messages alone, with no detail", () => {
    const msg = "The engine can only add a track above the top picture track or below the last sound track.";
    expect(plainEngineError("unsupported", msg)).toEqual({ text: msg });
    expect(plainError(new EngineError("invalid_op", "That media isn’t in this project."))).toEqual({ text: "That media isn’t in this project." });
  });

  it("keeps non-engine errors as they are", () => {
    expect(plainError(new Error("Disk full."))).toEqual({ text: "Disk full." });
    expect(plainError(undefined)).toEqual({ text: "That didn’t work." });
  });
});

describe("effect refusals (0.29, all invalid_op)", () => {
  it("says each in plain words", () => {
    const say = (m: string) => plainEngineError("invalid_op", `ops[0]: ${m}${FOOTER}`).text;
    expect(say(`the blurs of clip "product" add up to a radius of 197.1 (the square root of the sum of their squares, bypassed ones included); at most 192 is drawn`)).toBe("This clip’s blur is already at its limit.");
    expect(say(`clip "product" has no effect "fx1"`)).toBe("That effect isn’t on this clip any more.");
    expect(say(`clip "product" already has an effect with id "fx1"`)).toBe("That effect is already on this clip.");
    expect(say(`clip "music" is an audio clip; effects need a video clip`)).toBe("Effects go on picture clips, not sound.");
    expect(say("a clip holds at most 32 effects")).toBe("A clip holds at most 32 effects.");
    expect(say("a blur radius must be from 0 to 100 pixels, not 120")).toBe("A blur radius is 0 to 100 px.");
  });
});

describe("an Editable project copy's refusals (0.37.0)", () => {
  it("says each in plain words", () => {
    expect(plainEngineError("unsafe_path", `"exports/Hand off" already exists; choose a new name`).text).toBe("There’s already something called Hand off there. Choose another folder name.");
    expect(plainEngineError("invalid_request", `a folder named "aux.cut" cannot be opened on every system; "_aux.cut" can`).text).toBe("Windows can’t have a folder called aux.cut. Try _aux.cut.");
    expect(plainEngineError("no_space", "this needs 1268 MB free on the disk and it has 340 MB").text).toBe("There isn’t enough free space. It needs 1.3 GB and the disk has 340 MB.");
    expect(plainEngineError("no_space", "something new").text).toBe("There isn’t enough free space on the disk.");
  });

  it("reads which originals are missing or changed from not_found, quotes in a name included", () => {
    const [a, b, c] = ["a", "b", "c"].map((x) => x.repeat(64));
    const message =
      `the copy needs every original in use, and 3 cannot be copied: media "one.mp4" (sha256 ${a}) is not at "media/one.mp4"; restore the file, or import it from where it is now with media_import; ` +
      `the file at "media/two.mp4" has changed since it was imported (sha256 is now ${c}); media "two.mp4" (sha256 ${b}) is needed and a different file is never used in its place; ` +
      `media "say \\"hi\\".mp4" (sha256 ${c}) is not at "x.mp4"; restore the file`;
    expect(lackingOriginals(message)).toEqual([
      { assetId: a, changed: false },
      { assetId: b, changed: true },
      { assetId: c, changed: false },
    ]);
    expect(lackingOriginals("no project at this path")).toEqual([]);
  });

  it("says when an image is too large, and when it is another file now", () => {
    expect(plainEngineError("media", '"wall.png" is 12000 by 9000; a picture may have 64 million pixels. Import a smaller copy').text).toBe("wall.png is too large at 12000 × 9000. An image can have up to 64 million pixels. Import a smaller copy.");
    expect(plainEngineError("media", '"logo.png" is no longer a PNG, JPEG or WebP picture').text).toBe("logo.png has changed since it was imported. Import it again to use the new version.");
  });

  it("says of a scene that can't be made or taken apart what a person can do", () => {
    const said = (message: string) => plainEngineError("invalid_op", `ops[0]: ${message}. Nothing was committed; branch "main" is still at revision 4`).text;
    expect(said('clip "c7" is drawn over layer "title" at 187/2 s, and would be under the whole scene. Name it too, or take it below video track 0 with move_clip')).toBe("A clip that isn’t selected lies between them in the picture at 1:33. Select it too, or move it away.");
    expect(said('clip "c7" lies on video track 1 at 12 s, where the scene would. Name it too, or take it to another track with move_clip')).toBe("Another clip is on V2 at 0:12, where the scene would lie. Select it too, or move it to another track.");
    expect(said('layer "a" is drawn under clip "b" at 3 s, and would be over it with the scene between them. Give both the same below_track with set_layer first')).toBe("Two things that lie over each other at 0:03 would change places in the picture. Move one of them away first.");
    expect(said('caption "q1" would go into the scene, and the caption track is locked; unlock it with set_caption_track first')).toBe("The captions are locked. Unlock them first.");
    expect(said('the caption track of sequence "one" is locked, and its captions would come into the film; unlock it with set_caption_track first, in the scene')).toBe("The captions in this scene are locked. Open the scene and unlock them first.");
    expect(said('the captions of sequence "one" would come into the film, whose caption track is locked; unlock it with set_caption_track first')).toBe("The film’s captions are locked. Unlock them first.");
    expect(said('transition "t1" goes from clip "a" to clip "b", and only "a" would go into the scene. Name "b" too, or remove the transition first')).toMatch(/^A transition joins one of these clips/);
    expect(said('layer "x" follows clip "a", which does not. Name both, or neither')).toBe("Something here moves along with something that isn’t selected. Select both, or neither.");
  });

  it("says of something held in a 3D scene what is in the way", () => {
    const said = (message: string) => plainEngineError("invalid_op", message).text;
    expect(said('layer "price" holds on to a point of "ad", and there is no such layer. In the same edit let go of it with set_layer or set_group and follow null, give it a point of another scene, or remove it')).toBe("Something is held at a point in this 3D scene. Let go of it first, or delete both together.");
    expect(said('group "Sign" holds on to a point of a 3D scene as one, and without it its layers would lie elsewhere; let go first with set_group and follow null')).toBe("“Sign” is held at a point in a 3D scene. Let go of it first, then ungroup.");
    expect(said('group "Sign" holds on to a point of a 3D scene, and only texts and drawings can do that: clip "c" is in it. Take that out with group_range, or let go with set_group and follow null')).toBe("“Sign” is held at a point in a 3D scene, so only text and graphics can be in it.");
  });

  it("says which kinds of file it reads, in whatever words the engine lists them", () => {
    // The engine's own sentence, as this tree has it.
    const reads = /const READS: &str = "([^"]+)"/.exec(engineMedia)![1]!;
    const kinds = /^The engine reads (.+?), by what /.exec(reads)![1]!;
    expect(kinds).toContain("MP4");
    for (const said of ["this is not a video or sound file the engine reads", 'reading "x.mp4" failed: Invalid data found when processing input'])
      expect(plainEngineError("media", `${said}. ${reads}`).text).toBe(`Tomada can’t read this file as video, sound or an image: it’s damaged, or another kind of file. It reads ${kinds}, by what is in them and not by their name. Convert it to one of those and import that.`);
  });
});
