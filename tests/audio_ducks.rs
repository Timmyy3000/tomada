//! Ducking: a track goes down under the clips of tracks with chosen roles,
//! at exactly the samples the timeline says, and nothing else changes.

use std::path::PathBuf;
use std::process::Command;

use tomada::{audio, Code, Duck, DuckTiming, MixOptions, Op, Role, Stream, Time, Workspace};

const P: &str = "ducks.toma";
const RATE: i64 = 48000;
const VOICE: u32 = 0;
const MUSIC: u32 = 1;
const EFFECTS: u32 = 2;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-ducks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, tone, seconds) in [("voice.wav", 220, 1), ("music.wav", 331, 6), ("effect.wav", 467, 1)] {
            let source = format!("aevalsrc=0.2*sin(2*PI*({tone}+20*sin(2*PI*0.3*t))*t):s=48000:d={seconds}");
            let status = Command::new("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"])
                .arg(dir.join(file))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn samples(file: &str) -> Vec<f32> {
    std::fs::read(file).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    (made, pcm)
}

fn track(ws: &mut Workspace, track: u32) -> Vec<f32> {
    mix(ws, MixOptions { tracks: Some(vec![track]), ..MixOptions::default() }).1
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn clip(id: &str, media: &str, track: u32, start: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Audio, track, start, source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None }
}

fn duck(by: &[Role], depth_db: f64, attack: Time, recovery: Time) -> Op {
    Op::SetDuck { track: MUSIC, by: by.to_vec(), depth_db, attack, recovery }
}

/// How far down a ducked track is at sample `n`, worked out here from the
/// rule alone: for each clip `[first, end)` the weight of the duck is 1
/// inside, climbs to it over the `attack` samples before in `attack + 1`
/// equal steps and leaves over the `recovery` samples after in
/// `recovery + 1`; the largest weight counts.
fn down(n: i64, clips: &[(i64, i64)], depth_db: f64, attack: i64, recovery: i64) -> f64 {
    let mut weight = 0f64;
    for &(first, end) in clips {
        let w = if n >= first && n < end {
            1.0
        } else if n < first && n >= first - attack {
            (n - (first - attack) + 1) as f64 / (attack + 1) as f64
        } else if n >= end && n < end + recovery {
            (end + recovery - n) as f64 / (recovery + 1) as f64
        } else {
            0.0
        };
        weight = weight.max(w);
    }
    if weight == 0.0 {
        1.0
    } else {
        1.0 + (10f64.powf(depth_db / 20.0) - 1.0) * weight
    }
}

/// `raw` with every sample multiplied once by its factor; a factor of 1 leaves the sample alone.
fn under(raw: &[f32], factor: impl Fn(i64) -> f64) -> Vec<f32> {
    raw.chunks_exact(2)
        .enumerate()
        .flat_map(|(n, frame)| {
            let f = factor(n as i64);
            [frame[0], frame[1]].map(|v| if f == 1.0 { v } else { (v as f64 * f) as f32 })
        })
        .collect()
}

#[test]
fn a_track_ducks_under_the_clips_of_the_roles_it_names() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let voice = ws.media_import(P, "voice.wav").unwrap().hash;
    let music = ws.media_import(P, "music.wav").unwrap().hash;
    let effect = ws.media_import(P, "effect.wav").unwrap().hash;
    // Voice clips: one near the start, two close together, one alone. An
    // effect sits where no voice is. One starts between samples.
    let voices = [("v0", t(1, 20), t(1, 5)), ("v1", t(1, 1), t(1, 2)), ("v2", t(19, 10), t(1, 2)), ("v3", t(400_001, 100_000), t(1, 2))];
    let mut ops: Vec<Op> = voices.iter().map(|(id, start, length)| clip(id, &voice, VOICE, *start, *length)).collect();
    ops.push(clip("music", &music, MUSIC, Time::ZERO, Time::int(6)));
    ops.push(clip("hit", &effect, EFFECTS, Time::int(3), t(3, 10)));
    ops.push(Op::SetTrack { track: VOICE, role: Some(Role::Voiceover), muted: None, solo: None });
    ops.push(Op::SetTrack { track: MUSIC, role: Some(Role::Music), muted: None, solo: None });
    ops.push(Op::SetTrack { track: EFFECTS, role: Some(Role::Effects), muted: None, solo: None });
    let made = ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let raw: Vec<Vec<f32>> = (0..3).map(|n| track(&mut ws, n)).collect();
    let (plain, plain_mix) = mix(&mut ws, MixOptions::default());
    assert!(plain.ducks.is_empty());
    let sum = |tracks: &[&[f32]]| -> Vec<f32> {
        let mut out = tracks[0].to_vec();
        for other in &tracks[1..] {
            out.iter_mut().zip(other.iter()).for_each(|(o, v)| *o += *v);
        }
        out
    };
    assert!(same(&plain_mix, &sum(&[&raw[0], &raw[1], &raw[2]])));

    // The first output sample at or after each instant.
    let at = |time: Time| -> i64 { (time.num() as i128 * RATE as i128).div_euclid(time.den() as i128) as i64 + i64::from((time.num() as i128 * RATE as i128).rem_euclid(time.den() as i128) != 0) };
    let spans: Vec<(i64, i64)> = voices.iter().map(|(_, start, length)| (at(*start), at(start.plus(*length).unwrap()))).collect();
    assert_eq!(spans, [(2400, 12000), (48000, 72000), (91200, 115200), (192001, 216001)]);

    // Music ducks 12 dB under the voice: a fifth of a second down, half a second back.
    let (attack, recovery) = (9600, 24000);
    let set = ws.edit_apply(P, made.revision, &[Op::SetDuck { track: MUSIC, by: vec![Role::Voiceover, Role::Dialogue, Role::Voiceover], depth_db: -12.0, attack: t(1, 5), recovery: t(1, 2) }], None, None).unwrap();
    assert_eq!(set.ops[0], duck(&[Role::Dialogue, Role::Voiceover], -12.0, t(1, 5), t(1, 2)), "the stored roles are sorted, each once");
    let expected = under(&raw[1], |n| down(n, &spans, -12.0, attack, recovery));
    let ducked = track(&mut ws, MUSIC);
    assert!(same(&ducked, &expected), "the music alone is the music under the duck, bit for bit");
    assert!(same(&track(&mut ws, VOICE), &raw[0]) && same(&track(&mut ws, EFFECTS), &raw[2]), "no other track changes");
    let (whole, whole_mix) = mix(&mut ws, MixOptions::default());
    assert!(same(&whole_mix, &sum(&[&raw[0], &expected, &raw[2]])), "the mix is the tracks summed");

    // The landmarks, one by one. `floor` is 12 dB down.
    let floor = 10f64.powf(-12.0 / 20.0);
    let level = |n: i64| down(n, &spans, -12.0, attack, recovery);
    assert_eq!(level(0), 1.0 + (floor - 1.0) * (9600.0 - 2400.0 + 1.0) / 9601.0, "a fall that would start before the timeline is cut, not moved");
    assert_eq!((level(48000 - 9601), level(48000 - 9600)), (1.0, 1.0 + (floor - 1.0) / 9601.0), "the fall starts one attack before the clip");
    assert_eq!((level(47999), level(48000), level(71999)), (1.0 + (floor - 1.0) * 9600.0 / 9601.0, floor, floor), "it is down from the clip's first sample to its last");
    assert_eq!((level(72000), level(216_001), level(216_000 + 24000), level(216_001 + 24000)), (1.0 + (floor - 1.0) * 24000.0 / 24001.0, 1.0 + (floor - 1.0) * 24000.0 / 24001.0, 1.0 + (floor - 1.0) / 24001.0, 1.0), "the return starts at the sample after the clip and takes one recovery");
    // Between the two close clips the return and the next fall cross part of the way up.
    let between: f64 = (72000..91200).map(level).fold(0.0, f64::max);
    assert!(between > floor + 0.1 && between < 0.9, "{between}");
    assert_eq!(level(192000), 1.0 + (floor - 1.0) * 9600.0 / 9601.0, "a clip that starts between samples ducks from its first whole sample");
    for (n, name) in [(37_000i64, "between the first return and the next fall"), (48000 - 9601, "before a fall"), (150_000, "under the effect"), (250_000, "after the last return")] {
        let i = n as usize * 2;
        assert_eq!(ducked[i].to_bits(), raw[1][i].to_bits(), "untouched {name}");
    }
    assert!((ducked[60_000 * 2] as f64 - raw[1][60_000 * 2] as f64 * floor).abs() < 1e-9);

    // What is reported is what was done.
    let timing = |n: usize, depth_db: f64, attack_samples: i64, recovery_samples: i64| DuckTiming {
        track: MUSIC,
        clip: voices[n].0.into(),
        clip_track: VOICE,
        first_sample: spans[n].0,
        end_sample: spans[n].1,
        attack_samples,
        recovery_samples,
        depth_db,
    };
    let all: Vec<DuckTiming> = (0..4).map(|n| timing(n, -12.0, attack, recovery)).collect();
    assert_eq!(whole.ducks, all);
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!(seen.ducks, all);
    assert_eq!(seen.tracks[1].duck, Some(Duck { by: vec![Role::Dialogue, Role::Voiceover], depth_db: -12.0, attack: t(1, 5), recovery: t(1, 2) }));
    assert!(mix(&mut ws, MixOptions { tracks: Some(vec![VOICE, EFFECTS]), ..MixOptions::default() }).0.ducks.is_empty(), "a mix without the music reports no duck");

    // Any range is the same samples of the whole; its report names only the ducks that reach it.
    let (part, pcm) = mix(&mut ws, MixOptions { start: Some(t(7, 5)), end: Some(t(21, 10)), ..MixOptions::default() });
    assert!(same(&pcm, &whole_mix[67200 * 2..100_800 * 2]));
    assert_eq!(part.ducks, all[1..3]);
    let (edge, _) = mix(&mut ws, MixOptions { start: Some(t(3, 1)), end: Some(t(7, 2)), ..MixOptions::default() });
    assert!(edge.ducks.is_empty(), "the last return ended at {} and the next fall starts at {}", 115_200 + 24000, 192_001 - 9600);

    // A fade and a level change on the music meet the duck: each sample is multiplied once, by their product.
    let shaped = ws
        .edit_apply(
            P,
            set.revision,
            &[
                Op::SetFade { clip: "music".into(), fade_in: Some(t(1, 10)), fade_out: None },
                Op::SetGain { clip: "music".into(), id: Some("lift".into()), start: Some(t(6, 5)), end: Some(t(2, 1)), offset: None, duration: None, gain_db: 3.0, ramp: t(1, 100) },
            ],
            None,
            None,
        )
        .unwrap();
    let fade = audio::Fades { first: 0, end: 288_000, fade_in: 4800, fade_out: 0 };
    let lift = audio::Shape { first: 57600, end: 96000, factor: audio::amplitude(3.0), ramp: 480 };
    let together = under(&raw[1], |n| fade.at(n) * lift.at(n) * down(n, &spans, -12.0, attack, recovery));
    assert!(same(&track(&mut ws, MUSIC), &together));
    let before_shape = ws.edit_undo(P, shaped.revision).unwrap();
    assert_eq!(before_shape.state_hash, set.state_hash);
    let mut head = before_shape.revision;

    // The duck follows the voice: move a clip and the dip moves with it.
    let moved = ws.edit_apply(P, head, &[Op::MoveClip { id: "v3".into(), start: Some(t(5, 1)), delta_frames: None, track: None }], None, None).unwrap();
    let mut elsewhere = spans.clone();
    elsewhere[3] = (240_000, 264_000);
    assert!(same(&track(&mut ws, MUSIC), &under(&raw[1], |n| down(n, &elsewhere, -12.0, attack, recovery))));
    head = ws.edit_undo(P, moved.revision).unwrap().revision;

    // Changing it replaces it: deeper, as a step down and a slow return.
    let deeper = ws.edit_apply(P, head, &[duck(&[Role::Voiceover], -20.0, Time::ZERO, t(3, 4))], None, None).unwrap();
    assert!(same(&track(&mut ws, MUSIC), &under(&raw[1], |n| down(n, &spans, -20.0, 0, 36000))));
    assert_eq!(ws.timeline_inspect(P, None, None, None).unwrap().ducks[1], timing(1, -20.0, 0, 36000));
    assert_eq!(ws.edit_undo(P, deeper.revision).unwrap().state_hash, set.state_hash, "undo puts the earlier duck back");
    assert!(same(&track(&mut ws, MUSIC), &expected));
    head = deeper.revision + 1;

    // Only heard tracks with a named role count.
    for (ops, why) in [
        (vec![Op::SetTrack { track: VOICE, role: None, muted: Some(true), solo: None }], "the voice is muted"),
        (vec![Op::SetTrack { track: EFFECTS, role: None, muted: None, solo: Some(true) }, Op::SetTrack { track: MUSIC, role: None, muted: None, solo: Some(true) }], "others are soloed, the voice is not"),
        (vec![Op::SetTrack { track: VOICE, role: Some(Role::Effects), muted: None, solo: None }], "the voice track has another role"),
    ] {
        let off = ws.edit_apply(P, head, &ops, None, None).unwrap();
        assert!(same(&track(&mut ws, MUSIC), &raw[1]), "no duck when {why}");
        let seen = ws.timeline_inspect(P, None, None, None).unwrap();
        assert!(seen.ducks.is_empty() && seen.tracks[1].duck.is_some(), "{why}: the setting stays, nothing ducks");
        head = ws.edit_undo(P, off.revision).unwrap().revision;
        assert!(same(&track(&mut ws, MUSIC), &expected), "back when it is undone: {why}");
    }
    // The music soloed with the voice still ducks; a role the effect has ducks under the effect too.
    let both = ws.edit_apply(P, head, &[Op::SetTrack { track: VOICE, role: None, muted: None, solo: Some(true) }, Op::SetTrack { track: MUSIC, role: None, muted: None, solo: Some(true) }], None, None).unwrap();
    assert!(same(&track(&mut ws, MUSIC), &expected));
    head = ws.edit_undo(P, both.revision).unwrap().revision;
    let wider = ws.edit_apply(P, head, &[duck(&[Role::Effects, Role::Voiceover], -12.0, t(1, 5), t(1, 2))], None, None).unwrap();
    let mut with_hit = spans.clone();
    with_hit.push((144_000, 158_400));
    assert!(same(&track(&mut ws, MUSIC), &under(&raw[1], |n| down(n, &with_hit, -12.0, attack, recovery))));
    let seen = ws.timeline_inspect(P, None, None, None).unwrap().ducks;
    assert_eq!(seen.iter().map(|d| d.clip.as_str()).collect::<Vec<_>>(), ["v0", "v1", "v2", "hit", "v3"], "by time");
    head = ws.edit_undo(P, wider.revision).unwrap().revision;

    // Removing it, undoing that, and a new process.
    let removed = ws.edit_apply(P, head, &[Op::RemoveDuck { track: MUSIC }], None, None).unwrap();
    assert_eq!(removed.state_hash, made.state_hash, "a track with no duck stores none");
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, plain.audio_sha256);
    let back = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(back.state_hash, set.state_hash);
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, whole.audio_sha256, "a new process makes the same file");
    assert_eq!(ws.project_replay(P).unwrap().head_revision, back.revision);

    // What is refused.
    for (op, why) in [
        (duck(&[], -12.0, t(1, 5), t(1, 2)), "no role"),
        (duck(&[Role::Voiceover], 0.0, t(1, 5), t(1, 2)), "no depth"),
        (duck(&[Role::Voiceover], 3.0, t(1, 5), t(1, 2)), "up, not down"),
        (duck(&[Role::Voiceover], -121.0, t(1, 5), t(1, 2)), "too deep"),
        (duck(&[Role::Voiceover], f64::NAN, t(1, 5), t(1, 2)), "not a number"),
        (duck(&[Role::Voiceover], -12.0, t(-1, 5), t(1, 2)), "a negative attack"),
        (duck(&[Role::Voiceover], -12.0, t(1, 5), t(21, 2)), "a recovery over ten seconds"),
        (duck(&[Role::Voiceover, Role::Dialogue], -12.0, t(1, 5), t(1, 2)), "changes nothing"),
        (Op::SetDuck { track: 64, by: vec![Role::Voiceover], depth_db: -12.0, attack: Time::ZERO, recovery: Time::ZERO }, "no such track"),
        (Op::RemoveDuck { track: VOICE }, "no duck there"),
    ] {
        assert_eq!(ws.edit_apply(P, back.revision, &[op], None, None).expect_err(why).code, Code::InvalidOp, "{why}");
    }
    assert_eq!(ws.project_status(P, None).unwrap().revision, back.revision, "a refused edit commits nothing");
    // The defaults, and what an export says.
    let short: Op = serde_json::from_value(serde_json::json!({ "op": "set_duck", "track": 5, "by": ["voiceover"], "depth_db": -9 })).unwrap();
    assert_eq!(short, Op::SetDuck { track: 5, by: vec![Role::Voiceover], depth_db: -9.0, attack: t(1, 5), recovery: t(1, 2) });
    let export = ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    let note = export.report.dropped.iter().find(|n| n.item == "audio track 1 (A2)").expect("the music track is noted");
    assert!(note.note.starts_with("its role and its duck are not part"), "{}", note.note);
}
