//! `matte_make` from a request to a masked picture, with a stand-in for the
//! models: nothing is downloaded. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::json;
use tomada::cutout::{grid, Candidate, Models, Prompt, SEE};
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

    /// A red block that moves right and a blue one, on grey, for two seconds.
    /// `times` changes the frames' timestamps.
    fn film(&self, file: &str, times: &str) {
        let graph = format!("color=0x606060:s={W}x{H}:r=30:d=2[w];color=0xC82828:s=60x120:r=30:d=2[r];color=0x2828C8:s=60x120:r=30:d=2[b];[w][b]overlay=200:60[a];[a][r]overlay='20+t*40':60,format=rgb24{times}");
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
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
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
    coming: Vec<Vec<f32>>,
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
    fn ahead(&mut self, picture: Vec<f32>) -> Result<()> {
        self.coming.push(picture);
        Ok(())
    }
    fn see(&mut self) -> Result<()> {
        self.now = self.coming.remove(0);
        Ok(())
    }
    fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
        let of = |x: usize, y: usize| person(&self.now, SEE * SEE, (y * SEE + x) * (SEE / grid::G));
        let who = ask.yes.iter().find_map(|p| of(p.0 as usize, p.1 as usize));
        let mask = (0..grid::CELLS)
            .map(|i| if who.is_some() && of(i % grid::G, i / grid::G) == who { 8.0 } else { -8.0 })
            .collect();
        Ok(vec![Candidate { score: 0.9, mask }])
    }
    fn edges(&mut self, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        Ok((0..w * h).map(|i| person(&p, w * h, i).is_some() as u8 as f32).collect())
    }
}

fn on_blue() -> Option<MattePoint> {
    Some(MattePoint {
        at: Time::new(1, 2).unwrap(),
        x: 230.0,
        y: 120.0,
    })
}

#[test]
fn a_clip_is_cut_out_masked_and_made_only_once() {
    let root = Root::new("clip");
    root.film("film.mkv", "");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap().hash;
    let ops: Vec<Op> = serde_json::from_value(
        json!([{ "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": "1/2", "duration": 1 }]),
    )
    .unwrap();
    let head = ws.edit_apply(P, 0, &ops, None, None).unwrap().revision;
    let order = MatteOrder {
        clip: Some("a".into()),
        person: on_blue(),
        ..Default::default()
    };
    let made = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    assert_eq!((made.frames, made.start, made.reused), (30, Time::new(1, 2).unwrap(), false));
    assert_eq!(made.people.iter().filter(|p| p.chosen).count(), 1);
    assert!(root.0.join(&made.media.path).is_file() && root.0.join(&made.sheet.path).is_file());
    assert_eq!(made.sheet.frames.len(), 12);

    // The mask goes in as it came, and shows blue alone, whole, in step.
    let mask = serde_json::to_value(&made.mask).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "set_mask", "clip": "a", "mask": mask }])).unwrap();
    let head = ws.edit_apply(P, head, &ops, None, None).unwrap().revision;
    for frame in [0, 13, 29] {
        let (_, rgb) = ws.render_frame_pixels(P, Some(head), frame).unwrap();
        let at = |x: usize, y: usize| &rgb[(y * W + x) * 3..][..3];
        for (x, y) in [(204, 70), (230, 120), (256, 176)] {
            assert!(at(x, y)[2] > 180 && at(x, y)[0] < 60, "frame {frame} at {x},{y}: {:?}", at(x, y));
        }
        for (x, y) in [(70, 120), (190, 120), (290, 30)] {
            assert!(at(x, y).iter().all(|v| *v < 12), "frame {frame} at {x},{y}: {:?}", at(x, y));
        }
    }

    // The same again is not made again; anything else is.
    struct Never;
    impl Models for Never {
        fn device(&self) -> String {
            unreachable!()
        }
        fn ahead(&mut self, _: Vec<f32>) -> Result<()> {
            panic!("the matte was made again")
        }
        fn see(&mut self) -> Result<()> {
            unreachable!()
        }
        fn pick(&mut self, _: &Prompt) -> Result<Vec<Candidate>> {
            unreachable!()
        }
        fn edges(&mut self, _: Vec<f32>, _: usize, _: usize) -> Result<Vec<f32>> {
            unreachable!()
        }
    }
    let again = ws.matte_make_with(P, &order, &mut Never).unwrap();
    assert!(again.reused && again.mask == made.mask && again.sheet == made.sheet);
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
    // Nor is one whose sheet was deleted taken for whole.
    std::fs::remove_file(root.0.join(&made.sheet.path)).unwrap();
    let new = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    assert!(!new.reused && new.media.path != made.media.path);
    assert!(ws.matte_make_with(P, &order, &mut Never).unwrap().reused);
}

#[test]
fn uneven_frame_times_keep_the_matte_in_step() {
    let root = Root::new("uneven");
    // Every third frame comes late.
    root.film("film.mkv", ",settb=1/1000,setpts='(N*33+12*eq(mod(N\\,3)\\,1))'");
    let mut ws = root.workspace();
    let film = ws.media_import(P, "film.mkv").unwrap();
    assert!(film.warnings.iter().any(|w| w.contains("irregular")), "{:?}", film.warnings);
    let order = MatteOrder {
        media: Some("film.mkv".into()),
        person: Some(MattePoint {
            at: Time::ZERO,
            x: 50.0,
            y: 120.0,
        }),
        ..Default::default()
    };
    let made = ws.matte_make_with(P, &order, &mut Colours::default()).unwrap();
    let clip = json!([{ "op": "add_clip", "id": "a", "media": film.hash, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": "3/2" },
        { "op": "set_mask", "clip": "a", "mask": made.mask }]);
    let head = ws
        .edit_apply(P, 0, &serde_json::from_value::<Vec<Op>>(clip).unwrap(), None, None)
        .unwrap()
        .revision;
    for frame in 0..45 {
        let (_, rgb) = ws.render_frame_pixels(P, Some(head), frame).unwrap();
        // The red block, 60 wide, moves over a pixel a frame: out of step, a side of it is missing.
        let lit = (0..W).filter(|x| rgb[(120 * W + x) * 3] > 150).count();
        assert!((58..=62).contains(&lit), "frame {frame}: {lit} of 60 pixels");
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
                at: Time::int(1),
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
    let e = ws
        .matte_make(
            P,
            &MatteOrder {
                media: Some("film.mkv".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    if cfg!(any(target_arch = "x86_64", target_os = "macos")) {
        assert!(
            e.code == Code::NotFound && e.message.contains("MB") && e.message.contains("download: true"),
            "{e}"
        );
    }
    assert!(!root.0.join("models").exists());
}
