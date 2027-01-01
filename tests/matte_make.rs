//! `matte_make` from a request to a masked picture, with a stand-in for the
//! models: nothing is downloaded. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::json;
use tomada::cutout::{grid, Candidate, Models, Prompt, LOW, SEE};
use tomada::{CacheConfig, Code, Job, MatteOrder, MattePoint, MatteTouch, Op, Result, Time, Workspace};

const P: &str = "cut.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-matte-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    /// Two seconds on grey at 29.97 frames a second: a red block that goes
    /// 8 pixels further each frame, to and fro, and a blue one that stays.
    /// `times` changes the frames' timestamps.
    fn film(&self, file: &str, times: &str) {
        let r = "r=30000/1001:d=2.002";
        let graph = format!(
            "color=0x606060:s={W}x{H}:{r}[w];color=0xC82828:s=60x110:{r}[r];color=0x2828C8:s=60x50:{r}[b];\
             [w][b]overlay=130:4[a];[a][r]overlay='10+abs(mod(n*8,480)-240)':70,format=rgb24{times}"
        );
        let ok = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &graph,
                "-fps_mode",
                "passthrough",
                // Or some versions round the times to a rate they guess.
                "-enc_time_base",
                "demux",
                "-c:v",
                "ffv1",
            ])
            .arg(self.0.join(file))
            .status()
            .expect("run ffmpeg");
        assert!(ok.success());
    }

    fn workspace(&self) -> Workspace {
        let mut ws = Workspace::with_cache(
            &self.0,
            CacheConfig {
                dir: Some(self.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::new(30000, 1001).unwrap(), None)
            .unwrap();
        ws
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Red and blue are people, exactly.
#[derive(Default)]
struct Colours {
    coming: Vec<(Vec<f32>, Vec<f32>)>,
    now: Vec<f32>,
}

fn person(p: &[f32], n: usize, i: usize) -> Option<bool> {
    let (r, b) = (p[i], p[2 * n + i]);
    (r > 150.0 && b < 90.0 || b > 150.0 && r < 90.0).then_some(r > b)
}

impl Models for Colours {
    fn device(&self) -> String {
        "stand-in".into()
    }
    fn ahead(&mut self, _: i64, picture: Vec<f32>, low: Vec<f32>) -> Result<()> {
        self.coming.push((picture, low));
        Ok(())
    }
    fn see(&mut self) -> Result<Vec<f32>> {
        let (picture, low) = self.coming.remove(0);
        self.now = picture;
        self.edges(0, (0, 0, 0, 0), low, LOW.0, LOW.1)
    }
    fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
        let of = |x: usize, y: usize| person(&self.now, SEE * SEE, (y * SEE + x) * (SEE / grid::G));
        let at = |p: &(f32, f32)| of(p.0 as usize, p.1 as usize);
        // A quick block has left its old points; then it is the one that is not the other.
        let who = ask.yes.iter().find_map(at).or_else(|| ask.no.iter().find_map(at).map(|other| !other));
        let mask = (0..grid::CELLS)
            .map(|i| if who.is_some() && of(i % grid::G, i / grid::G) == who { 8.0 } else { -8.0 })
            .collect();
        Ok(vec![Candidate { score: 0.9, mask }])
    }
    fn edges(&mut self, _: i64, _: grid::Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        Ok((0..w * h).map(|i| person(&p, w * h, i).is_some() as u8 as f32).collect())
    }
}

/// On the red block, on the frame shown at `at`.
fn on_red(at: Time) -> Option<MattePoint> {
    let n = (at.as_f64() * 30000.0 / 1001.0 + 1e-6).floor();
    Some(MattePoint {
        at,
        x: 40.0 + ((n * 8.0) % 480.0 - 240.0).abs(),
        y: 120.0,
    })
}

fn ops(ops: serde_json::Value) -> Vec<Op> {
    serde_json::from_value(ops).unwrap()
}

/// On a row through the red block: how many pixels are red, and how many
/// show the wall. One frame out of step takes 8 off the red.
fn row(rgb: &[u8]) -> (usize, usize) {
    let at = |x: usize| &rgb[(120 * W + x) * 3..][..3];
    let red = |p: &[u8]| p[0] > 150 && p[1] < 90;
    (
        (0..W).filter(|x| red(at(*x))).count(),
        (0..W).filter(|x| !red(at(*x)) && at(*x).iter().any(|v| *v > 40)).count(),
    )
}

fn in_step(rgb: &[u8], what: &str) {
    let (red, wall) = row(rgb);
    assert!((57..=61).contains(&red) && wall <= 10, "{what}: {red} of 60 red pixels, and {wall} of the wall");
}

/// Waits until no part file is in `dir`: an encoder that isn't wanted any more has a moment to let go of its own.
fn let_go(dir: &std::path::Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp")) {
        assert!(std::time::Instant::now() < until, "a part file is left in {dir:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_clip_is_cut_out_masked_and_made_only_once() {
    let root = Root::new("clip");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap().hash;
    // From between two frames of the source.
    let clip = json!([{ "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": "1/2", "duration": 1 }]);
    let head = ws.edit_apply(P, 0, &ops(clip), None, None).unwrap().revision;
    let order = MatteOrder {
        clip: Some("a".into()),
        person: on_red(Time::new(1, 2).unwrap()),
        ..Default::default()
    };
    let made = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    assert!(
        !made.reused && made.start < Time::new(1, 2).unwrap() && made.end >= Time::new(3, 2).unwrap(),
        "{} .. {}",
        made.start,
        made.end
    );
    assert_eq!(made.media.warnings, [""; 0], "its times are whole milliseconds, and still 29.97 a second");
    assert_eq!(made.people.iter().filter(|p| p.chosen).count(), 1);
    assert!(root.0.join(&made.media.path).is_file() && root.0.join(&made.sheet.path).is_file());
    assert_eq!(made.sheet.frames.len(), 12);

    // The mask goes in as it came, and shows red alone, whole, in step on every frame.
    let head = ws
        .edit_apply(P, head, &ops(json!([{ "op": "set_mask", "clip": "a", "mask": made.mask }])), None, None)
        .unwrap()
        .revision;
    for frame in 0..30 {
        let (_, rgb) = ws.render_frame_pixels(P, Some(head), frame).unwrap();
        in_step(&rgb, &format!("frame {frame}"));
        assert!(rgb[(25 * W + 160) * 3 + 2] < 12, "frame {frame}: blue is not there");
    }
    // And one frame out of step would have been seen.
    let late = made.mask.matte_start.plus(Time::new(1001, 30000).unwrap()).unwrap();
    let shifted = json!([{ "op": "set_mask", "clip": "a", "mask": { "matte": made.mask.matte, "matte_start": late } }]);
    let off = ws.edit_apply(P, head, &ops(shifted), None, None).unwrap().revision;
    for frame in [3, 15, 27] {
        let (_, rgb) = ws.render_frame_pixels(P, Some(off), frame).unwrap();
        assert!(row(&rgb).0 <= 53, "frame {frame}: {} red pixels a frame out of step", row(&rgb).0);
    }
    let warnings = ws.timeline_inspect(P, Some(head), None, None).unwrap().warnings;
    assert!(!warnings.iter().any(|w| w.contains("matte")), "{warnings:?}");

    // Every time it gave can be given back: the first is before the clip's own start.
    let back = MatteOrder {
        start: Some(made.start),
        end: Some(made.end),
        person: Some(MattePoint {
            at: made.start,
            ..on_red(made.start).unwrap()
        }),
        points: made
            .people
            .iter()
            .filter(|p| p.chosen)
            .map(|p| MatteTouch {
                at: p.at,
                x: p.x,
                y: p.y,
                belongs: true,
            })
            .collect(),
        ..order.clone()
    };
    let same = ws.matte_make_with(P, &back, &mut Colours::default()).unwrap();
    assert_eq!((same.start, same.end, same.frames), (made.start, made.end, made.frames));
    for at in made.people.iter().map(|p| p.at).chain(made.sheet.frames.iter().map(|f| f.at)) {
        let point = MatteTouch {
            at,
            x: 5.0,
            y: 5.0,
            belongs: false,
        };
        ws.matte_make_with(
            P,
            &MatteOrder {
                points: vec![point],
                ..order.clone()
            },
            &mut Colours::default(),
        )
        .unwrap();
    }

    // The same again is not made again; anything else is.
    struct Never;
    impl Models for Never {
        fn device(&self) -> String {
            unreachable!()
        }
        fn ahead(&mut self, _: i64, _: Vec<f32>, _: Vec<f32>) -> Result<()> {
            panic!("the matte was made again")
        }
        fn see(&mut self) -> Result<Vec<f32>> {
            unreachable!()
        }
        fn pick(&mut self, _: &Prompt) -> Result<Vec<Candidate>> {
            unreachable!()
        }
        fn edges(&mut self, _: i64, _: grid::Rect, _: Vec<f32>, _: usize, _: usize) -> Result<Vec<f32>> {
            unreachable!()
        }
    }
    let again = ws.matte_make_with(P, &order, &mut Never).unwrap();
    assert!(again.reused && again.mask == made.mask && again.sheet == made.sheet);
    // A note 0.4.1 left beside the matte says nothing of its edge, and it is asked for all the same.
    let note = std::fs::read_dir(root.0.join("mattes")).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|e| e == "json") && std::fs::read_to_string(f).unwrap().contains(&made.mask.matte)).unwrap();
    let mut old: serde_json::Value = serde_json::from_slice(&std::fs::read(&note).unwrap()).unwrap();
    old["mask"].as_object_mut().unwrap().remove("clean_edge").unwrap();
    std::fs::write(&note, serde_json::to_vec(&old).unwrap()).unwrap();
    let again = ws.matte_make_with(P, &order, &mut Never).unwrap();
    assert!(again.reused && again.mask.clean_edge == 1.0 && again.mask == made.mask);
    let point = MatteTouch {
        at: Time::int(1),
        x: 80.0,
        y: 120.0,
        belongs: false,
    };
    let other = ws
        .matte_make_with(
            P,
            &MatteOrder {
                points: vec![point],
                ..order.clone()
            },
            &mut Colours::default(),
        )
        .unwrap();
    assert!(!other.reused && other.media.path != made.media.path);
    // Nor is one that is another file by now: it is neither used nor linked.
    let other_file = root.0.join(&other.media.path);
    std::fs::copy(root.0.join("film.mkv"), &other_file).unwrap();
    let linked = |ws: &mut Workspace| ws.project_status(P, None).unwrap().media.len();
    let before = linked(&mut ws);
    let point = MatteTouch {
        at: Time::int(1),
        x: 5.0,
        y: 8.0,
        belongs: false,
    };
    let anew = ws
        .matte_make_with(
            P,
            &MatteOrder {
                points: vec![point],
                ..order.clone()
            },
            &mut Colours::default(),
        )
        .unwrap();
    assert!(!anew.reused && anew.media.path != other.media.path && linked(&mut ws) == before);
    // What a crash left long ago goes; what is being written stays.
    let (old, new) = (root.0.join("mattes/.film-x.mkv.1-0.tmp"), root.0.join("mattes/.film-y.mkv.1-0.tmp"));
    for f in [&old, &new] {
        std::fs::write(f, "half").unwrap();
    }
    let hours = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(hours).unwrap();
    // Nor is one whose sheet was deleted taken for whole.
    std::fs::remove_file(root.0.join(&made.sheet.path)).unwrap();
    let new = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    assert!(!new.reused && new.media.path != made.media.path);
    assert!(!old.exists() && root.0.join("mattes/.film-y.mkv.1-0.tmp").exists());
    assert!(ws.matte_make_with(P, &order, &mut Never).unwrap().reused);
}

#[test]
fn a_dissolve_plays_on_with_the_matte_past_the_clips_edge() {
    let root = Root::new("dissolve");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap().hash;
    // The film twice, each time with more of it on both sides, over nothing.
    let a = json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": "1/4", "duration": 1 },
        { "op": "add_clip", "id": "b", "media": film, "stream": "video", "track": 0, "start": 1, "source_in": "3/4", "duration": 1 }]);
    let cut = ws.edit_apply(P, 0, &ops(a), None, None).unwrap().revision;
    let order = |id: &str, at: Time| MatteOrder {
        clip: Some(id.into()),
        person: on_red(at),
        ..Default::default()
    };
    let short = ws.matte_make_with(P, &order("a", Time::new(1, 2).unwrap()), &mut Colours::default()).unwrap();

    // Added after the matte: the clip now plays past it, and that is said.
    let t = json!([
        { "op": "set_mask", "clip": "a", "mask": short.mask },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "3/10", "after": "3/10" }]);
    let head = ws.edit_apply(P, cut, &ops(t), None, None).unwrap().revision;
    let warnings = ws.timeline_inspect(P, Some(head), None, None).unwrap().warnings;
    assert!(
        warnings.iter().any(|w| w.contains("matte of clip a") && w.contains("matte_make")),
        "{warnings:?}"
    );

    // Made again, for both clips, each matte has the frames the dissolve plays.
    let (one, two) = (order("a", Time::new(1, 2).unwrap()), order("b", Time::int(1)));
    let one = ws.matte_make_with(P, &one, &mut Colours::default()).unwrap();
    let two = ws.matte_make_with(P, &two, &mut Colours::default()).unwrap();
    assert!(!one.reused && one.end >= Time::new(31, 20).unwrap(), "to {}", one.end);
    assert!(two.start <= Time::new(9, 20).unwrap(), "from {}", two.start);
    let masks = json!([{ "op": "set_mask", "clip": "a", "mask": one.mask }, { "op": "set_mask", "clip": "b", "mask": two.mask }]);
    let head = ws.edit_apply(P, head, &ops(masks), None, None).unwrap().revision;
    let warnings = ws.timeline_inspect(P, Some(head), None, None).unwrap().warnings;
    assert!(!warnings.iter().any(|w| w.contains("matte")), "{warnings:?}");
    for frame in 18..42 {
        let (_, rgb) = ws.render_frame_pixels(P, Some(head), frame).unwrap();
        // The two blocks fade over each other; neither brings any wall, which is grey, along.
        let wall = (0..W).map(|x| &rgb[(120 * W + x) * 3..][..3]).filter(|p| p[1] > 48).count();
        assert!(wall <= 6, "frame {frame}: {wall} pixels of wall");
    }
}

#[test]
fn uneven_frame_times_keep_the_matte_in_step() {
    let root = Root::new("uneven");
    // Steady at first; then every third frame comes late, and once two are 8 ms apart.
    root.film("film.mkv", ",settb=1/1000,setpts='(N*33+gte(N\\,24)*(12*eq(mod(N\\,3)\\,1)-13*eq(N\\,32)))'");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap();
    assert!(film.warnings.iter().any(|w| w.contains("irregular")), "{:?}", film.warnings);
    let order = MatteOrder {
        media: Some("film.mkv".into()),
        person: on_red(Time::ZERO),
        ..Default::default()
    };
    let made = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    // Close frames do not make it longer: each is written once.
    assert_eq!(made.media.video.as_ref().unwrap().frames, made.frames);
    let clip = json!([{ "op": "add_clip", "id": "a", "media": film.hash, "stream": "video", "track": 0, "start": 0, "source_in": "1/10", "duration": "3/2" },
        { "op": "set_mask", "clip": "a", "mask": made.mask }]);
    let head = ws.edit_apply(P, 0, &ops(clip), None, None).unwrap().revision;
    for frame in 0..44 {
        let (_, rgb) = ws.render_frame_pixels(P, Some(head), frame).unwrap();
        in_step(&rgb, &format!("frame {frame}"));
    }
}

#[test]
fn what_cannot_be_made_is_refused_and_a_cancel_leaves_nothing() {
    let root = Root::new("refused");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    ws.media_import(P, "film.mkv").unwrap();
    let whole = MatteOrder {
        media: Some("film.mkv".into()),
        ..Default::default()
    };
    let mut refused = |o: MatteOrder, code: Code, needle: &str| {
        let e = ws.matte_make_with(P, &o, &mut Colours::default()).unwrap_err();
        assert!(e.code == code && e.message.contains(needle), "{needle}: {e}");
    };
    refused(MatteOrder::default(), Code::InvalidRequest, "clip or media");
    refused(
        MatteOrder {
            media: Some("none.mkv".into()),
            ..Default::default()
        },
        Code::NotFound,
        "none.mkv",
    );
    refused(
        MatteOrder {
            start: Some(Time::int(5)),
            ..whole.clone()
        },
        Code::InvalidRequest,
        "empty",
    );
    refused(
        MatteOrder {
            person: Some(MattePoint {
                at: Time::ZERO,
                x: 900.0,
                y: 1.0,
            }),
            ..whole.clone()
        },
        Code::InvalidRequest,
        "320 by 180",
    );
    refused(
        MatteOrder {
            person: Some(MattePoint {
                at: Time::new(11, 10).unwrap(),
                x: 1.0,
                y: 1.0,
            }),
            end: Some(Time::int(1)),
            ..whole.clone()
        },
        Code::InvalidRequest,
        "range",
    );
    refused(
        MatteOrder {
            person: Some(MattePoint {
                at: Time::ZERO,
                x: 5.0,
                y: 5.0,
            }),
            ..whole.clone()
        },
        Code::NotFound,
        "no person at that point",
    );

    let job = Job::new();
    let stop = job.clone();
    ws.set_job(Job::new());
    let watched = {
        let stop = stop.clone();
        job.on_progress(move |f, _| {
            if f > 0.6 {
                stop.cancel()
            }
        })
    };
    ws.set_job(watched);
    assert_eq!(ws.matte_make_with(P, &whole, &mut Colours::default()).unwrap_err().code, Code::Cancelled);
    let_go(&root.0.join("mattes"));
    let left: Vec<_> = std::fs::read_dir(root.0.join("mattes")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn the_models_are_only_downloaded_when_the_user_agreed() {
    let root = Root::new("asked");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    ws.media_import(P, "film.mkv").unwrap();
    // An empty folder of its own, whatever this machine has. No other test here reads it.
    std::env::set_var("TOMADA_MODELS", root.0.join("models"));
    // Not even with download: true, before it was said what is downloaded.
    for download in [json!(true), json!(false), json!("1 MB"), json!("140 MB")] {
        let order = MatteOrder {
            media: Some("film.mkv".into()),
            download: serde_json::from_value(download).unwrap(),
            ..Default::default()
        };
        let e = ws.matte_make(P, &order).unwrap_err();
        if cfg!(any(target_arch = "x86_64", target_os = "macos")) {
            assert!(
                e.code == Code::NotFound && e.message.contains("MB") && e.message.contains("again with download: \"") && e.message.contains("Ask the user"),
                "{e}"
            );
        }
    }
    assert!(!root.0.join("models").exists());
}

/// Nobody from frame 30 on.
#[derive(Default)]
struct Leaves(Colours, Vec<i64>, i64);

impl Models for Leaves {
    fn device(&self) -> String {
        self.0.device()
    }
    fn ahead(&mut self, at: i64, p: Vec<f32>, low: Vec<f32>) -> Result<()> {
        self.1.push(at);
        self.0.ahead(at, p, low)
    }
    fn see(&mut self) -> Result<Vec<f32>> {
        self.2 = self.1.remove(0);
        let seen = self.0.see()?;
        Ok(if self.2 < 30 { seen } else { vec![0.0; seen.len()] })
    }
    fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
        if self.2 < 30 {
            return self.0.pick(ask);
        }
        Ok(vec![Candidate {
            score: 0.1,
            mask: vec![-8.0; grid::CELLS],
        }])
    }
    fn edges(&mut self, at: i64, part: grid::Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        let seen = self.0.edges(at, part, p, w, h)?;
        Ok(if at < 30 { seen } else { vec![0.0; seen.len()] })
    }
}

#[test]
fn the_times_someone_was_not_found_can_be_passed_back() {
    let root = Root::new("leaves");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    ws.media_import(P, "film.mkv").unwrap();
    let order = MatteOrder {
        media: Some("film.mkv".into()),
        person: on_red(Time::ZERO),
        ..Default::default()
    };
    let made = ws.matte_make_with(P, &order, &mut Leaves::default()).unwrap();
    let said = made
        .warnings
        .iter()
        .find(|w| w.contains("not found"))
        .unwrap_or_else(|| panic!("{:?}", made.warnings));
    let times: Vec<Time> = said.split_whitespace().filter_map(|w| Time::parse(w.trim_end_matches([',', ';']))).collect();
    assert!(times.len() >= 2 && times[0] > Time::new(9, 10).unwrap() && times[0] < times[1], "{said}");
    let back = MatteOrder {
        points: vec![MatteTouch {
            at: times[0],
            x: 5.0,
            y: 5.0,
            belongs: false,
        }],
        ..order
    };
    ws.matte_make_with(P, &back, &mut Colours::default()).unwrap();
}

#[test]
fn a_clip_within_the_limit_stays_within_it_with_its_dissolves() {
    let root = Root::new("long");
    let ok = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=64x36:r=30:d=126",
            "-c:v",
            "ffv1",
        ])
        .arg(root.0.join("long.mkv"))
        .status()
        .unwrap();
    assert!(ok.success());
    let mut ws = root.workspace();
    ws.project_create_timeline("long.toma", 64, 36, Time::int(30), None).unwrap();
    let film = ws.media_import("long.toma", "long.mkv").unwrap().hash;
    // 3590 frames, and 30 more in the dissolve; and a clip that is too long by itself.
    let made = json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": 1, "duration": "359/3" },
        { "op": "add_clip", "id": "b", "media": film, "stream": "video", "track": 0, "start": "359/3", "source_in": 2, "duration": 5 },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": 1, "after": 1 },
        { "op": "add_clip", "id": "c", "media": film, "stream": "video", "track": 1, "start": 0, "source_in": 0, "duration": 125 }]);
    let head = ws.edit_apply("long.toma", 0, &ops(made), None, None).unwrap().revision;
    // Stopped before any work: it was not refused for its length.
    let job = Job::new();
    job.cancel();
    ws.set_job(job);
    let mut ask = |clip: &str| {
        let order = MatteOrder {
            clip: Some(clip.into()),
            ..Default::default()
        };
        ws.matte_make_with("long.toma", &order, &mut Colours::default()).unwrap_err()
    };
    assert_eq!(ask("a").code, Code::Cancelled);
    let e = ask("c");
    assert!(e.code == Code::InvalidRequest && e.message.contains("split_clip"), "{e}");
    // Nor does the warning recommend a call that is refused.
    ws.set_job(Job::new());
    let short = MatteOrder {
        media: Some("long.mkv".into()),
        start: Some(Time::ZERO),
        end: Some(Time::int(1)),
        ..Default::default()
    };
    let short = ws.matte_make_with("long.toma", &short, &mut Colours::default()).unwrap();
    let masks = json!([{ "op": "set_mask", "clip": "a", "mask": short.mask }, { "op": "set_mask", "clip": "c", "mask": short.mask }]);
    let head = ws.edit_apply("long.toma", head, &ops(masks), None, None).unwrap().revision;
    let warnings = ws.timeline_inspect("long.toma", Some(head), None, None).unwrap().warnings;
    let of = |clip: &str| {
        warnings
            .iter()
            .find(|w| w.contains(&format!("matte of clip {clip}")))
            .unwrap_or_else(|| panic!("{warnings:?}"))
    };
    assert!(of("a").contains("call matte_make with clip a") && !of("a").contains("split_clip"));
    assert!(of("c").contains("split_clip"));
}

/// The folder for mattes may have come with the project: a link in its place, or of a matte in it, is not followed.
#[cfg(unix)]
#[test]
fn links_beside_the_project_are_not_followed() {
    use std::os::unix::fs::symlink;
    let root = Root::new("links");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap().hash;
    let clip = json!([{ "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 1 }]);
    ws.edit_apply(P, 0, &ops(clip), None, None).unwrap();
    let order = MatteOrder {
        clip: Some("a".into()),
        ..Default::default()
    };
    let (far, mattes) = (root.0.join("far"), root.0.join("mattes"));
    std::fs::create_dir(&far).unwrap();
    symlink(&far, &mattes).unwrap();
    let e = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap_err();
    assert!(e.code == Code::UnsafePath && e.message.contains("is a link"), "{e}");
    assert_eq!(std::fs::read_dir(&far).unwrap().count(), 0);
    std::fs::remove_file(&mattes).unwrap();
    // One made before, whose file is now a link to the same: made anew beside it.
    let made = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    let file = root.0.join(&made.media.path);
    std::fs::rename(&file, far.join("matte.mkv")).unwrap();
    symlink(far.join("matte.mkv"), &file).unwrap();
    let again = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    assert!(!again.reused && again.media.path != made.media.path);
}
