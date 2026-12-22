//! The method, with stand-ins for the models: people are coloured blocks,
//! and each stand-in makes the mistakes the real model makes.

use super::*;
use std::path::PathBuf;
use std::process::Command;

const W: usize = 320;
const H: usize = 180;
const RED: [f32; 3] = [200.0, 40.0, 40.0];
const BLUE: [f32; 3] = [40.0, 40.0, 200.0];

/// Sees red and blue people on a dark wall with a bright door.
#[derive(Default)]
struct Blocks {
    picture: Vec<f32>,
    coming: std::collections::VecDeque<(Vec<f32>, Vec<f32>)>,
    /// The edge model misses this much of the middle of a red person.
    hole: bool,
    /// The person model takes this door for part of whoever is asked about.
    door: bool,
    /// The edge model takes the door for a person too.
    fooled: bool,
    asked: usize,
}

fn like(p: &[f32], n: usize, i: usize, c: [f32; 3]) -> bool {
    (0..3).all(|k| (p[k * n + i] - c[k]).abs() < 45.0)
}

const DOOR: [f32; 3] = [200.0, 200.0, 60.0];

impl Models for Blocks {
    fn device(&self) -> String {
        "stand-in".into()
    }
    fn ahead(&mut self, _: i64, picture: Vec<f32>, low: Vec<f32>) -> Result<()> {
        let part = SEE / G;
        let picture = (0..3)
            .flat_map(|c| (0..CELLS).map(move |i| (c, i)))
            .map(|(c, i)| picture[c * SEE * SEE + (i / G * part + 2) * SEE + i % G * part + 2])
            .collect();
        self.coming.push_back((picture, low));
        Ok(())
    }
    fn see(&mut self) -> Result<Vec<f32>> {
        let (picture, low) = self.coming.pop_front().expect("a picture was given first");
        self.picture = picture;
        self.outline(low, LOW.0, LOW.1)
    }
    fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
        self.asked += 1;
        let at = |p: &(f32, f32)| (p.1 as usize).min(G - 1) * G + (p.0 as usize).min(G - 1);
        let is = |i: usize, c| like(&self.picture, CELLS, i, c);
        let votes = |c| ask.yes.iter().filter(|p| is(at(p), c)).count();
        let door = self.door && !ask.no.iter().any(|p| is(at(p), DOOR)) || votes(DOOR) > 0;
        let who = if votes(RED) == 0 && votes(BLUE) == 0 {
            DOOR
        } else if votes(RED) >= votes(BLUE) {
            RED
        } else {
            BLUE
        };
        let mask = |f: &dyn Fn(usize) -> bool| (0..CELLS).map(|i| if f(i) { 6.0 } else { -6.0 }).collect::<Vec<f32>>();
        // As with a face: surest of a small part, the whole person less so.
        let p = ask.yes.first().copied().unwrap_or((0.0, 0.0));
        let bit = mask(&|i| ((i % G) as f32 - p.0).abs() < 5.0 && ((i / G) as f32 - p.1).abs() < 5.0);
        Ok(vec![
            Candidate { score: 0.9, mask: bit },
            Candidate {
                score: 0.4,
                mask: mask(&|i| is(i, who) || (door && who != RED && is(i, DOOR))),
            },
        ])
    }
    fn edges(&mut self, _: i64, _: Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        self.outline(p, w, h)
    }
}

impl Blocks {
    fn outline(&mut self, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        let n = w * h;
        let mut out: Vec<f32> = (0..n)
            .map(|i| (like(&p, n, i, RED) || like(&p, n, i, BLUE) || self.fooled && like(&p, n, i, DOOR)) as u8 as f32)
            .collect();
        if self.hole {
            let red: Vec<usize> = (0..n).filter(|i| like(&p, n, *i, RED)).collect();
            let (x, y) = red.iter().fold((0, 0), |(x, y), i| (x + i % w, y + i / w));
            let (x, y) = (x as i64 / red.len().max(1) as i64, y as i64 / red.len().max(1) as i64);
            red.iter()
                .filter(|i| ((**i % w) as i64 - x).abs() < w as i64 / 20 && ((**i / w) as i64 - y).abs() < h as i64 / 10)
                .for_each(|i| out[*i] = 0.0);
        }
        Ok(out)
    }
}

struct Clip {
    dir: PathBuf,
    index: Index,
}

impl Clip {
    /// Two seconds at 30: red comes from the left and stops touching blue,
    /// who sways. A door stands at the right edge.
    fn new(name: &str) -> Clip {
        let graph = format!("color=0x202020:s={W}x{H}:r=30:d=2[w];color=0xC82828:s=60x120:r=30:d=2[r];color=0x2828C8:s=60x120:r=30:d=2[b];color=0xC8C83C:s=20x60:r=30:d=2[d];[w][d]overlay=300:60[a];[a][b]overlay='160+4*sin(t*3)':60[c];[c][r]overlay='min(20+t*120,100)':60,format=rgb24");
        Clip::of(name, &graph)
    }

    /// Two seconds at 30 of a filter graph.
    fn of(name: &str, graph: &str) -> Clip {
        let dir = std::env::temp_dir().join(format!("tomada-cutout-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", graph, "-c:v", "ffv1"])
            .arg(dir.join("two.mkv"))
            .status()
            .expect("run ffmpeg");
        assert!(ok.success());
        Clip {
            dir,
            index: Index {
                time_base: crate::contract::Time::new(1, 30),
                pts: (0..60).collect(),
                matrix: None,
            },
        }
    }

    fn order<'a>(&'a self, file: &'a Path) -> Order<'a> {
        Order {
            video: "film",
            file,
            index: &self.index,
            width: W,
            height: H,
            first: 0,
            last: 59,
            step: 5,
            person: None,
            touches: Vec::new(),
        }
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const GO_ON: &(dyn Fn() -> bool + Sync) = &|| false;

fn run(o: &Order, models: &mut dyn Models) -> (Made, Vec<Vec<u8>>) {
    let mut out = Vec::new();
    let made = make(
        o,
        models,
        &mut |_, a| {
            out.push(a.to_vec());
            Ok(())
        },
        &|_, _| {},
        GO_ON,
    )
    .unwrap();
    (made, out)
}

fn touch(frame: i64, x: f32, y: f32, belongs: bool) -> Touch {
    Touch {
        frame,
        x: x / W as f32,
        y: y / H as f32,
        belongs,
    }
}

/// The left edge of each block on a frame.
fn places(frame: usize) -> (usize, usize) {
    let t = frame as f32 / 30.0;
    ((20.0 + t * 120.0).min(100.0) as usize, (160.0 + 4.0 * (t * 3.0).sin()) as usize)
}

/// How much of the 60 by 120 block at `x`, two pixels in from its sides, shows.
fn shown(a: &[u8], x: usize) -> f32 {
    let sum: u64 = (62..178).flat_map(|y| (x + 3..x + 57).map(move |x| a[y * W + x] as u64)).sum();
    sum as f32 / (116.0 * 54.0 * 255.0)
}

#[test]
fn one_of_two_people_who_meet_is_cut_out_alone_through_the_range() {
    let clip = Clip::new("meet");
    let file = clip.dir.join("two.mkv");
    // Pointed out in the middle, so the choice holds both ways.
    for (x, red) in [(125.0, true), (200.0, false)] {
        let o = Order {
            person: Some(touch(33, x, 120.0, true)),
            ..clip.order(&file)
        };
        let (made, out) = run(&o, &mut Blocks::default());
        assert_eq!(out.len(), 60);
        assert_eq!(made.people.iter().map(|p| p.chosen).collect::<Vec<_>>(), [true, false], "{:?}", made.people);
        assert!(made.lost.is_empty());
        for (f, a) in out.iter().enumerate() {
            let (r, b) = places(f);
            let (mine, other) = if red { (r, b) } else { (b, r) };
            assert!(shown(a, mine) > 0.97, "frame {f}: {} of the one asked for", shown(a, mine));
            assert!(shown(a, other) < 0.03, "frame {f}: {} of the other", shown(a, other));
        }
    }
    let (made, out) = run(&clip.order(&file), &mut Blocks::default());
    assert_eq!(made.people.len(), 2);
    for (f, a) in out.iter().enumerate() {
        assert!(shown(a, places(f).0) > 0.97 && shown(a, places(f).1) > 0.97, "everyone, frame {f}");
    }
}

#[test]
fn what_the_edge_model_misses_inside_a_person_is_filled_and_doubted() {
    let clip = Clip::new("hole");
    let file = clip.dir.join("two.mkv");
    let o = Order {
        person: Some(touch(0, 40.0, 120.0, true)),
        ..clip.order(&file)
    };
    let (sound, _) = run(&o, &mut Blocks::default());
    let (holed, out) = run(
        &o,
        &mut Blocks {
            hole: true,
            ..Default::default()
        },
    );
    let least = out.iter().enumerate().map(|(f, a)| shown(a, places(f).0)).fold(1.0, f32::min);
    assert!(
        least > 0.95,
        "{least} {:?}",
        out.iter().enumerate().map(|(f, a)| (shown(a, places(f).0) * 100.0) as i32).collect::<Vec<_>>()
    );
    assert!(
        holed.doubts[0].doubt > sound.doubts[0].doubt + 0.02,
        "{:?} {:?}",
        holed.doubts[0],
        sound.doubts[0]
    );
    let split = |m: &Made| m.doubts.iter().filter(|d| d.why.contains("disagree")).count();
    assert!(split(&holed) > 6 && split(&sound) < 4, "{:?} {:?}", holed.doubts, sound.doubts);
    assert!(holed.doubts.windows(2).all(|d| d[0].doubt >= d[1].doubt), "worst first");
    let png = crate::image::decode_png(&holed.sheet.png(&clip.index).unwrap()).unwrap();
    assert_eq!((png.width as usize, png.height as usize), (holed.sheet.cell().0 * 4, holed.sheet.cell().1 * 3));
}

#[test]
fn furniture_the_person_model_takes_along_is_left_out() {
    let clip = Clip::new("door");
    let file = clip.dir.join("two.mkv");
    let o = Order {
        person: Some(touch(0, 200.0, 120.0, true)),
        ..clip.order(&file)
    };
    let (_, out) = run(
        &o,
        &mut Blocks {
            door: true,
            ..Default::default()
        },
    );
    for (f, a) in out.iter().enumerate() {
        let door = (70..110).flat_map(|y| (304..318).map(move |x| a[y * W + x] as u32)).max().unwrap();
        assert!(door < 10 && shown(a, places(f).1) > 0.97, "frame {f}: {door}");
    }
}

#[test]
fn a_point_adds_or_removes_on_both_sides_of_its_frame() {
    let clip = Clip::new("points");
    let file = clip.dir.join("two.mkv");
    let door = |a: &[u8]| (70..110).flat_map(|y| (304..318).map(move |x| a[y * W + x] as u32)).sum::<u32>() as f32 / (40.0 * 14.0 * 255.0);
    let blue = Some(touch(0, 200.0, 120.0, true));
    // Added: the door, from a point half way.
    let o = Order {
        person: blue,
        touches: vec![touch(30, 310.0, 90.0, true)],
        ..clip.order(&file)
    };
    let (_, plain) = run(
        &Order {
            person: blue,
            ..clip.order(&file)
        },
        &mut Blocks::default(),
    );
    let (_, added) = run(&o, &mut Blocks::default());
    assert!(plain.iter().all(|a| door(a) < 0.02));
    for f in [26, 30, 34, 40] {
        assert!(door(&added[f]) > 0.8, "frame {f}: {}", door(&added[f]));
    }
    // Removed: two boxes the models both take for people, one of them not wanted.
    let o = Order {
        touches: vec![touch(30, 200.0, 120.0, false)],
        ..clip.order(&file)
    };
    let (made, out) = run(&o, &mut Blocks::default());
    assert_eq!(made.people.iter().filter(|p| p.chosen).count(), 1);
    for (f, a) in out.iter().enumerate() {
        assert!(
            shown(a, places(f).0) > 0.95 && shown(a, places(f).1) < 0.05,
            "frame {f}: {} {}",
            shown(a, places(f).0),
            shown(a, places(f).1)
        );
    }
}

#[test]
fn one_point_takes_background_away_for_the_whole_range() {
    let clip = Clip::new("background");
    let file = clip.dir.join("two.mkv");
    let door = |a: &[u8]| (78..102).flat_map(|y| (302..318).map(move |x| a[y * W + x] as u32)).sum::<u32>() as f32 / (24.0 * 16.0 * 255.0);
    let fooled = || Blocks {
        door: true,
        fooled: true,
        ..Default::default()
    };
    let o = Order {
        person: Some(touch(0, 200.0, 120.0, true)),
        ..clip.order(&file)
    };
    let (_, with) = run(&o, &mut fooled());
    assert!(door(&with[50]) > 0.9, "both models take the door along: {}", door(&with[50]));
    let o = Order {
        touches: vec![touch(30, 310.0, 90.0, false)],
        ..o
    };
    let (made, out) = run(&o, &mut fooled());
    assert!(made.taken.is_none_or(|t| t.1 < MUCH), "the door is not a part of the person: {:?}", made.taken);
    for (f, a) in out.iter().enumerate() {
        assert!(
            door(a) < 0.05 && shown(a, places(f).1) > 0.95,
            "frame {f}: {} of the door, {} of the person",
            door(a),
            shown(a, places(f).1)
        );
    }
}

#[test]
fn a_point_on_a_wall_takes_writing_with_it_and_leaves_hair() {
    // A bright wall with a thin dark stroke on it, over a dark head, all of it taken for the person.
    let (w, h) = (720, 400);
    let wall = |x: usize, y: usize| y < 200 && !(160..163).contains(&y) && x > 0;
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| if wall(i % w, i / w) { [220, 210, 190] } else { [90, 70, 50] })
        .collect();
    let at = Touch {
        frame: 0,
        x: 0.5,
        y: 180.0 / 400.0,
        belongs: false,
    };
    let mut alpha = vec![1f32; w * h];
    Unlike::new(at, &rgb, w).erase(&mut alpha, &rgb, (0, 0, w, h), (w, h), &vec![0.0; CELLS], &vec![0.0; CELLS]);
    let at = |x: usize, y: usize| alpha[y * w + x];
    assert!(at(360, 180) < 0.02 && at(360, 161) < 0.02 && at(380, 195) < 0.02, "wall and writing go");
    assert!(at(360, 201) > 0.98 && at(360, 212) > 0.98, "the head stays to its edge");
    assert!(at(500, 180) > 0.98, "far from the point nothing changes");
}

#[test]
fn a_point_on_the_first_frame_counts_too() {
    let clip = Clip::new("first");
    let file = clip.dir.join("two.mkv");
    // Everyone but blue, said on the frame everyone is first found on.
    let o = Order {
        touches: vec![touch(0, 200.0, 120.0, false)],
        ..clip.order(&file)
    };
    let (_, out) = run(&o, &mut Blocks::default());
    // Blue and the door, both said on the frame blue is pointed out on.
    let o = Order {
        person: Some(touch(0, 200.0, 120.0, true)),
        touches: vec![touch(0, 310.0, 90.0, true)],
        ..clip.order(&file)
    };
    let (_, both) = run(&o, &mut Blocks::default());
    for f in [0, 5, 30, 59] {
        assert!(
            shown(&out[f], places(f).0) > 0.95 && shown(&out[f], places(f).1) < 0.05,
            "frame {f}: blue is still there"
        );
        let a = &both[f];
        let door = (70..110).flat_map(|y| (304..318).map(move |x| a[y * W + x] as u32)).sum::<u32>() as f32 / (40.0 * 14.0 * 255.0);
        assert!(f >= 30 || door > 0.8, "frame {f}: {door} of the door");
        assert!(shown(&both[f], places(f).1) > 0.95, "frame {f}: {} of blue", shown(&both[f], places(f).1));
    }
}

#[test]
fn an_edge_that_shimmers_is_steadied_where_the_picture_is_still() {
    /// The edge model gives each side of a person a different width each frame.
    struct Shimmer(Blocks, usize);
    impl Models for Shimmer {
        fn device(&self) -> String {
            self.0.device()
        }
        fn ahead(&mut self, at: i64, p: Vec<f32>, low: Vec<f32>) -> Result<()> {
            self.0.ahead(at, p, low)
        }
        fn see(&mut self) -> Result<Vec<f32>> {
            self.0.see()
        }
        fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
            self.0.pick(ask)
        }
        fn edges(&mut self, at: i64, part: Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
            self.1 += 1;
            let mut out = self.0.edges(at, part, p, w, h)?;
            if self.1 % 2 == 0 {
                let was = out.clone();
                (0..w * h).filter(|i| was[(i + 4).min(w * h - 1)] > 0.5).for_each(|i| out[i] = 1.0);
            }
            Ok(out)
        }
    }
    let clip = Clip::new("shimmer");
    let file = clip.dir.join("two.mkv");
    // Red stands still from frame 20 on.
    let o = Order {
        person: Some(touch(30, 120.0, 120.0, true)),
        first: 25,
        ..clip.order(&file)
    };
    let flicker = |out: &[Vec<u8>]| {
        let total: u64 = out
            .windows(2)
            .skip(4)
            .map(|w| {
                (80..160)
                    .flat_map(|y| (92..104).map(move |x| y * W + x))
                    .map(|i| w[0][i].abs_diff(w[1][i]) as u64)
                    .sum::<u64>()
            })
            .sum();
        total as f32 / (out.len() - 5) as f32 / 80.0 / 255.0
    };
    let (_, out) = run(&o, &mut Shimmer(Blocks::default(), 0));
    // Unsteadied, the edge jumps by more than a pixel each frame.
    assert!(flicker(&out) < 0.5, "{} pixels of edge change a frame", flicker(&out));
}

#[test]
fn nobody_a_cancel_and_a_failed_write_are_errors() {
    let clip = Clip::new("errors");
    let file = clip.dir.join("two.mkv");
    let mut none = |_: i64, _: &[u8]| Ok(());
    let wall = Order {
        person: Some(touch(0, 280.0, 20.0, true)),
        ..clip.order(&file)
    };
    struct Nobody;
    impl Models for Nobody {
        fn device(&self) -> String {
            String::new()
        }
        fn ahead(&mut self, _: i64, _: Vec<f32>, _: Vec<f32>) -> Result<()> {
            Ok(())
        }
        fn see(&mut self) -> Result<Vec<f32>> {
            Ok(vec![0.0; LOW.0 * LOW.1])
        }
        fn pick(&mut self, _: &Prompt) -> Result<Vec<Candidate>> {
            Ok(vec![Candidate {
                score: 0.1,
                mask: vec![-6.0; CELLS],
            }])
        }
        fn edges(&mut self, _: i64, _: Rect, _: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
            Ok(vec![0.0; w * h])
        }
    }
    for o in [&wall, &clip.order(&file)] {
        assert_eq!(make(o, &mut Nobody, &mut none, &|_, _| {}, GO_ON).err().unwrap().code, Code::NotFound);
    }
    // Cancelled part way through the drawing.
    let asked = std::sync::atomic::AtomicBool::new(false);
    let progress = |f: f64, _: &str| {
        if f > 0.7 {
            asked.store(true, std::sync::atomic::Ordering::Relaxed)
        }
    };
    let e = make(&clip.order(&file), &mut Blocks::default(), &mut none, &progress, &|| {
        asked.load(std::sync::atomic::Ordering::Relaxed)
    })
    .err()
    .unwrap();
    assert_eq!(e.code, Code::Cancelled);
    let e = make(
        &clip.order(&file),
        &mut Blocks::default(),
        &mut |f, _| if f == 9 { Err(Error::new(Code::Io, "full")) } else { Ok(()) },
        &|_, _| {},
        GO_ON,
    )
    .err()
    .unwrap();
    assert_eq!(e.message, "full");
}

#[test]
fn key_frames_are_visited_out_from_the_point_and_back_from_each_correction() {
    let all = |count, anchor, corrected: &[usize]| passes(count, anchor, corrected).into_iter().map(|p| (p.from, p.keys)).collect::<Vec<_>>();
    assert_eq!(all(4, 0, &[]), [(None, vec![0, 1, 2, 3])]);
    assert_eq!(all(6, 2, &[2]), [(None, vec![2, 2, 3, 4, 5]), (Some(2), vec![1, 0])]);
    assert_eq!(all(10, 2, &[8]), [(None, (2..10).collect()), (Some(2), vec![1, 0]), (Some(8), vec![7, 6])]);
    assert_eq!(all(10, 8, &[2]), [(None, vec![8, 9]), (Some(8), (0..8).rev().collect()), (Some(2), vec![3, 4])]);
}

#[test]
fn an_edge_seen_small_is_drawn_along_the_full_size_picture() {
    // A dark shape with a slanting, toothed edge on a bright wall, 960 wide;
    // the model saw it, and answered, at a quarter of that.
    let (w, h, nw, nh) = (960, 640, 240, 160);
    let inside = |x: usize, y: usize| (x as f32) < 400.0 + y as f32 * 0.35 + if y / 12 % 2 == 0 { 7.0 } else { 0.0 };
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| if inside(i % w, i / w) { [40, 35, 30] } else { [200, 205, 210] })
        .collect();
    let part = (0, 0, w, h);
    let p = grid::planes(&rgb, w, part, nw, nh);
    let n = nw * nh;
    let guide: Vec<f32> = (0..n).map(|i| luma(p[i], p[n + i], p[2 * n + i])).collect();
    let answer = box_means::<1>(nw, nh, 1, |y, out| {
        out.iter_mut().zip(&guide[y * nw..]).for_each(|(o, g)| *o = 1.0 - (g - 0.14) / 0.66)
    });
    let wrong = |a: &[f32]| (0..w * h).map(|i| (a[i] - inside(i % w, i / w) as u8 as f32).abs()).sum::<f32>() / h as f32;
    let plain = resize(&answer, (nw, nh), (0.0, 0.0, nw as f32, nh as f32), (w, h));
    let made = Refined::new(&answer, &guide, (nw, nh), part);
    let (rows, mut held, mut refined) = (made.rows(), RefinedHeld::default(), vec![0f32; w * h]);
    refined
        .chunks_exact_mut(w)
        .enumerate()
        .for_each(|(y, out)| rows.row(y, &rgb[y * w * 3..][..w * 3], out, &mut held));
    assert!(
        wrong(&refined) < 0.65 * wrong(&plain),
        "{} pixels a row off, against {} stretched",
        wrong(&refined),
        wrong(&plain)
    );
}

#[test]
fn a_part_of_a_picture_gives_the_cells_of_the_whole() {
    let (w, h) = (640, 360);
    let rgb: Vec<u8> = (0..w * h)
        .flat_map(|i| [(i % w / 3) as u8, (i / w * 7 % 256) as u8, ((i % w) * (i / w) % 251) as u8])
        .collect();
    let whole = Grid::new((0, 0, w, h), w, h).small(&rgb);
    let part = (100, 40, 420, 360);
    let cut: Vec<u8> = (part.1..part.3)
        .flat_map(|y| rgb[(y * w + part.0) * 3..(y * w + part.2) * 3].to_vec())
        .collect();
    let some = Grid::new(part, w, h).small(&cut);
    let (mut same, mut unread) = (0, 0);
    for i in 0..CELLS {
        if some[i] == UNREAD {
            unread += 1;
            continue;
        }
        // The blur reaches three cells: right beside the cut it has less to go on.
        let (x, y) = (i % G, i / G);
        if (45..163).contains(&x) && y > 33 {
            same += 1;
            assert!(
                (0..3).all(|c| (some[i][c] - whole[i][c]).abs() < 0.05),
                "cell {x},{y}: {:?} {:?}",
                some[i],
                whole[i]
            );
        }
    }
    assert!(same > 20_000 && unread > CELLS / 3, "{same} {unread}");
}

#[test]
fn a_part_looked_at_before_does_only_with_the_same_detail() {
    let on = (20, 50, 130, 256);
    let fresh = part_of(on, 720, 404, &[]);
    assert!(does_for(&fresh, &fresh));
    // One drawn for two people holds this one, but shows them smaller.
    let both = part_of((20, 50, 230, 256), 720, 404, &[]);
    assert!(!does_for(&both, &fresh), "{both:?} {fresh:?}");
    // One that holds the person but not the room round them would cut hair straight off.
    let ((x0, y0, x1, y1), net) = fresh;
    let tight = |by: usize| ((x0, y0 + by, x1, y1), net);
    assert!(does_for(&tight(0), &fresh) && !does_for(&tight(4), &fresh));
    // One for the other person does not hold this one at all.
    let other = part_of((130, 50, 240, 256), 720, 404, &[]);
    assert!(!does_for(&other, &fresh));
    // A size that is ready is taken when it costs no detail, and not otherwise.
    let detail = |p: &(Rect, (usize, usize))| p.1 .0 as f32 / (p.0 .2 - p.0 .0) as f32;
    let used = part_of(on, 720, 404, &[(608, 512)]);
    assert!(detail(&used) > 0.93 * detail(&fresh));
    assert_ne!(part_of(on, 720, 404, &[(256, 256)]).1, (256, 256));
    // To the last row and column of a picture with odd sides.
    assert_eq!(part_of((0, 0, 256, 256), 719, 405, &[]).0, (0, 0, 719, 405));
    // Even corners, inside the picture, and round the person.
    for on in [(0, 0, 256, 256), (3, 7, 9, 11), (251, 250, 256, 256), (100, 20, 141, 201)] {
        let ((x0, y0, x1, y1), _) = part_of(on, 719, 405, &[(608, 512)]);
        assert!(x0 % 2 == 0 && y0 % 2 == 0 && (x1 % 2 == 0 || x1 == 719) && (y1 % 2 == 0 || y1 == 405), "{on:?}");
        assert!(x1 <= 719 && y1 <= 405 && x0 < x1 && y0 < y1, "{on:?}");
    }
}

/// Models that know where the one person is, whatever the picture shows:
/// for a frame and a place in it, what each of the two says.
struct Knows<F: Fn(i64, f32, f32) -> (bool, bool)> {
    who: F,
    coming: std::collections::VecDeque<i64>,
    now: i64,
}

fn knows<F: Fn(i64, f32, f32) -> (bool, bool)>(who: F) -> Knows<F> {
    Knows {
        who,
        coming: Default::default(),
        now: 0,
    }
}

impl<F: Fn(i64, f32, f32) -> (bool, bool)> Models for Knows<F> {
    fn device(&self) -> String {
        "stand-in".into()
    }
    fn ahead(&mut self, at: i64, _: Vec<f32>, _: Vec<f32>) -> Result<()> {
        self.coming.push_back(at);
        Ok(())
    }
    fn see(&mut self) -> Result<Vec<f32>> {
        self.now = self.coming.pop_front().expect("a picture was given first");
        self.edges(self.now, (0, 0, W, H), Vec::new(), LOW.0, LOW.1)
    }
    fn pick(&mut self, _: &Prompt) -> Result<Vec<Candidate>> {
        let at = |i: usize, size: usize| (i as f32 + 0.5) * size as f32 / G as f32;
        let mask = (0..CELLS)
            .map(|i| if (self.who)(self.now, at(i % G, W), at(i / G, H)).0 { 6.0 } else { -6.0 })
            .collect();
        Ok(vec![Candidate { score: 0.9, mask }])
    }
    fn edges(&mut self, at: i64, (x0, y0, x1, y1): Rect, _: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        let to = |i: usize, n: usize, lo: usize, hi: usize| lo as f32 + (i as f32 + 0.5) * (hi - lo) as f32 / n as f32;
        Ok((0..w * h)
            .map(|i| (self.who)(at, to(i % w, w, x0, x1), to(i / w, h, y0, y1)).1 as u8 as f32)
            .collect())
    }
}

/// Fair skin before a wall nearly as light, and a strip of that wall along
/// the body that both models take for the person.
const FAIR: &str = "color=0xDACCBC:s=320x180:r=30:d=2[w];color=0xE2C4B0:s=120x120:r=30:d=2[p];[w][p]overlay=100:60,format=rgb24";

/// The doubt nearest to a frame.
fn doubt_at(made: &Made, frame: i64) -> f64 {
    made.doubts.iter().min_by_key(|d| ((d.at.as_f64() * 30.0).round() as i64 - frame).abs()).expect("some doubts").doubt
}

/// How far in from the left edge of the body at 100 row `y` was taken away.
fn bitten(a: &[u8], y: usize) -> usize {
    (100..220).take_while(|x| a[y * W + x] < 128).count()
}

#[test]
fn a_point_beside_someone_the_colour_of_the_wall_takes_little_of_them() {
    let clip = Clip::of("fair", FAIR);
    let file = clip.dir.join("two.mkv");
    let body = |_: i64, x: f32, y: f32| {
        let on = (100.0..220.0).contains(&x) && y > 60.0;
        (on, on)
    };
    let person = Some(touch(0, 160.0, 120.0, true));
    let o = Order { person, ..clip.order(&file) };
    let (before, _) = run(&o, &mut knows(body));
    let o = Order {
        touches: vec![touch(30, 90.0, 110.0, false)],
        ..o
    };
    let (made, out) = run(&o, &mut knows(body));
    let most = out.iter().map(|a| (100..121).map(|y| bitten(a, y)).max().unwrap()).max().unwrap();
    assert!(most <= 5, "{most} pixels in from the edge, of 320");
    // What was taken is counted, and said.
    assert!(
        made.doubts[0].doubt > before.doubts[0].doubt + 0.005,
        "{:?} {:?}",
        made.doubts[0],
        before.doubts[0]
    );
    assert!(made.doubts[0].why.contains("a point"), "{:?}", made.doubts[0]);
    // Nor does a point on them, on something both models rightly take for them.
    let o = Order {
        touches: vec![touch(30, 104.0, 110.0, false)],
        ..o
    };
    let (made, out) = run(&o, &mut knows(body));
    let most = out.iter().map(|a| (100..121).map(|y| bitten(a, y)).max().unwrap()).max().unwrap();
    assert!(most <= 5, "{most} pixels in from the edge, of 320, by a point on them");
    // In a still picture it is counted as much on every frame.
    let (first, last) = (doubt_at(&made, 25), doubt_at(&made, 50));
    assert!(last > 0.8 * first, "{first} and later {last}: {:?}", made.doubts);
    // A point that says this does belong keeps its surroundings whole.
    let o = Order {
        touches: vec![touch(30, 90.0, 110.0, false), touch(30, 104.0, 110.0, true)],
        ..o
    };
    let (_, out) = run(&o, &mut knows(body));
    let most = out.iter().map(|a| (107..114).map(|y| bitten(a, y)).max().unwrap()).max().unwrap();
    assert!(most <= 1, "{most} pixels taken beside a point that belongs");
}

#[test]
fn wall_that_only_one_model_takes_for_the_person_still_goes() {
    let clip = Clip::of("strip", FAIR);
    let file = clip.dir.join("two.mkv");
    // The person model takes a strip of wall along, ten pixels wide.
    let who = |_: i64, x: f32, y: f32| {
        let body = (100.0..220.0).contains(&x) && y > 60.0;
        (body || (90.0..101.0).contains(&x) && (95.0..125.0).contains(&y), body)
    };
    let o = Order {
        person: Some(touch(0, 160.0, 120.0, true)),
        ..clip.order(&file)
    };
    let strip = |a: &[u8]| (105..116).flat_map(|y| (94..99).map(move |x| a[y * W + x] as u32)).sum::<u32>() / (11 * 5);
    let (_, with) = run(&o, &mut knows(who));
    assert!(strip(&with[40]) > 180, "{}", strip(&with[40]));
    let o = Order {
        touches: vec![touch(30, 86.0, 110.0, false)],
        ..o
    };
    let (_, out) = run(&o, &mut knows(who));
    assert!(out.iter().all(|a| strip(a) < 25), "{}", strip(&out[40]));
}

#[test]
fn a_dark_sleeve_before_a_dark_wall_stays_filled() {
    // The sleeve has the wall's own colour, and stands where bare wall was a moment ago.
    let clip = Clip::of(
        "dark",
        "color=0x181818:s=320x180:r=30:d=2[w];color=0xC82828:s=60x120:r=30:d=2[p];[w][p]overlay='60+n':60:eval=frame,format=rgb24",
    );
    let file = clip.dir.join("two.mkv");
    // Body 60 wide and a sleeve of 14 on its right, which the edge model does not see.
    let who = |at: i64, x: f32, y: f32| {
        let x = x - 60.0 - at as f32;
        let sleeve = (59.0..74.0).contains(&x) && (100.0..128.0).contains(&y);
        let body = (0.0..60.0).contains(&x) && y > 60.0;
        (body || sleeve, body)
    };
    let o = Order {
        person: Some(touch(0, 90.0, 120.0, true)),
        ..clip.order(&file)
    };
    let (_, out) = run(&o, &mut knows(who));
    for (f, a) in out.iter().enumerate().skip(12) {
        let x = 60 + f + 60;
        let least = (108..120).flat_map(|y| (x + 1..x + 3).map(move |x| a[y * W + x])).min().unwrap();
        assert!(least > 200, "frame {f}: the sleeve is down to {least} of 255");
    }
}

#[test]
fn a_point_against_one_of_everyone_takes_nothing_of_the_other() {
    // Two people in the same colour, side by side: one is to go.
    let clip = Clip::of(
        "same",
        "color=0x202020:s=320x180:r=30:d=2[w];color=0xC82828:s=60x120:r=30:d=2[r];color=0xC83C3C:s=60x120:r=30:d=2[b];[w][r]overlay=100:60[a];[a][b]overlay=160:60,format=rgb24",
    );
    let file = clip.dir.join("two.mkv");
    struct Two(Knows<fn(i64, f32, f32) -> (bool, bool)>);
    impl Models for Two {
        fn device(&self) -> String {
            self.0.device()
        }
        fn ahead(&mut self, at: i64, p: Vec<f32>, low: Vec<f32>) -> Result<()> {
            self.0.ahead(at, p, low)
        }
        fn see(&mut self) -> Result<Vec<f32>> {
            self.0.see()
        }
        fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
            // Whoever most points are on, left or right of the middle.
            let middle = 160.0 * G as f32 / W as f32;
            let left = ask.yes.iter().filter(|p| p.0 < middle).count() * 2 >= ask.yes.len();
            let mut all = self.0.pick(ask)?;
            for c in &mut all {
                (0..CELLS).filter(|i| ((i % G) as f32 + 0.5 < middle) != left).for_each(|i| c.mask[i] = -6.0);
            }
            Ok(all)
        }
        fn edges(&mut self, at: i64, part: Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
            self.0.edges(at, part, p, w, h)
        }
    }
    let both: fn(i64, f32, f32) -> (bool, bool) = |_, x, y| {
        let on = (100.0..220.0).contains(&x) && y > 60.0;
        (on, on)
    };
    // Right beside the line between them; and once more, on whom is left out by then.
    for touches in [vec![touch(30, 166.0, 110.0, false)], vec![touch(20, 190.0, 110.0, false), touch(40, 166.0, 110.0, false)]] {
        let o = Order {
            touches,
            ..clip.order(&file)
        };
        let (made, out) = run(&o, &mut Two(knows(both)));
        assert_eq!(made.people.iter().filter(|p| p.chosen).count(), 1, "{:?}", made.people);
        for (f, a) in out.iter().enumerate() {
            let kept = (104..116).flat_map(|y| (146..156).map(move |x| a[y * W + x])).min().unwrap();
            assert!(kept > 200, "frame {f}: {kept} of 255 of the one who stays");
        }
    }
}

#[test]
fn a_person_does_not_become_a_scrap_when_scraps_are_all_the_model_offers() {
    /// Asked with a point against something, it only answers with bits.
    struct Scraps(Blocks);
    impl Models for Scraps {
        fn device(&self) -> String {
            self.0.device()
        }
        fn ahead(&mut self, at: i64, p: Vec<f32>, low: Vec<f32>) -> Result<()> {
            self.0.ahead(at, p, low)
        }
        fn see(&mut self) -> Result<Vec<f32>> {
            self.0.see()
        }
        fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
            let mut all = self.0.pick(ask)?;
            let against = ask.no.iter().any(|p| p.0 > 0.9 * G as f32);
            if against {
                all.truncate(1);
            }
            Ok(all)
        }
        fn edges(&mut self, at: i64, part: Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
            self.0.edges(at, part, p, w, h)
        }
    }
    let clip = Clip::new("scraps");
    let file = clip.dir.join("two.mkv");
    let o = Order {
        person: Some(touch(0, 200.0, 120.0, true)),
        touches: vec![touch(30, 310.0, 90.0, false)],
        ..clip.order(&file)
    };
    let (made, out) = run(&o, &mut Scraps(Blocks::default()));
    assert!(made.lost.is_empty());
    for (f, a) in out.iter().enumerate() {
        assert!(shown(a, places(f).1) > 0.95, "frame {f}: {} of the person", shown(a, places(f).1));
    }
}

/// [`Blocks`] that keep what they made of the frames, as the real models do.
struct Remembers {
    blocks: Blocks,
    kept: kept::Kept<Vec<f32>>,
    looked: usize,
}

impl Remembers {
    fn new() -> Remembers {
        Remembers {
            blocks: Blocks::default(),
            kept: kept::Kept::new(40, 900),
            looked: 0,
        }
    }
}

impl Models for Remembers {
    fn device(&self) -> String {
        self.blocks.device()
    }
    fn begin(&mut self, video: &str, first: i64, last: i64) {
        self.kept.begin(video, first, last);
    }
    fn ahead(&mut self, at: i64, p: Vec<f32>, low: Vec<f32>) -> Result<()> {
        if self.kept.next(at) {
            self.looked += 1;
            self.blocks.ahead(at, p, low)?;
        }
        Ok(())
    }
    fn see(&mut self) -> Result<Vec<f32>> {
        let blocks = &mut self.blocks;
        let low = self.kept.go_on(|| {
            let low = blocks.see()?;
            Ok((blocks.picture.clone(), low))
        })?;
        self.blocks.picture = self.kept.now().expect("just gone on to").clone();
        Ok(low)
    }
    fn pick(&mut self, ask: &Prompt) -> Result<Vec<Candidate>> {
        self.blocks.pick(ask)
    }
    fn edges(&mut self, at: i64, part: Rect, p: Vec<f32>, w: usize, h: usize) -> Result<Vec<f32>> {
        if let Some(kept) = self.kept.outline(at, (part, (w, h))) {
            return Ok(kept);
        }
        let made = self.blocks.outline(p, w, h)?;
        Ok(self.kept.keep_outline(at, &made))
    }
    fn drawn(&self) -> Option<(Rect, (usize, usize))> {
        self.kept.drawn()
    }
}

#[test]
fn a_matte_from_kept_answers_is_the_one_a_fresh_start_gives() {
    let clip = Clip::new("kept");
    let file = clip.dir.join("two.mkv");
    let blue = Some(touch(0, 200.0, 120.0, true));
    let red = Some(touch(33, 125.0, 120.0, true));
    // In the order someone would ask: one person, corrections, everyone, the other, part of it.
    let order = |person: Option<Touch>, touches: Vec<Touch>| Order {
        person,
        touches,
        ..clip.order(&file)
    };
    let orders = [
        order(blue, vec![]),
        order(blue, vec![touch(30, 310.0, 90.0, true)]),
        order(blue, vec![touch(22, 150.0, 30.0, false)]),
        order(None, vec![]),
        order(red, vec![]),
        Order {
            first: 10,
            last: 44,
            ..order(red, vec![])
        },
    ];
    let mut one = Remembers::new();
    let mut looked = Vec::new();
    for (i, o) in orders.iter().enumerate() {
        let before = one.looked;
        let (kept, a) = run(o, &mut one);
        looked.push(one.looked - before);
        let (fresh, b) = run(o, &mut Remembers::new());
        assert_eq!(kept.people, fresh.people, "request {i}");
        for (f, (a, b)) in a.iter().zip(&b).enumerate() {
            // The last asks for less of the video, where a fresh start looks at a
            // smaller part of the picture. The part kept still does, so its edges
            // may fall otherwise between pixels, and nothing else may change.
            let near = |at: usize| {
                let (x, y) = (at % W, at / W);
                let round = (y.max(2) - 2..(y + 3).min(H)).flat_map(|y| (x.max(2) - 2..(x + 3).min(W)).map(move |x| b[y * W + x]));
                round.fold((255, 0), |(lo, hi), v| (v.min(lo), v.max(hi)))
            };
            let off = |at: usize| match i {
                5 => a[at].saturating_add(8) < near(at).0 || a[at] > near(at).1.saturating_add(8),
                _ => a[at] != b[at],
            };
            let off: Vec<_> = (0..W * H).filter(|at| off(*at)).map(|at| (at % W, at / W, a[at], b[at])).collect();
            assert!(off.is_empty(), "request {i}, frame {f}: {} pixels differ: {:?}", off.len(), &off[..off.len().min(12)]);
        }
    }
    // Every key frame at first, and later only those not asked about before.
    assert!(looked[0] >= 13 && looked[1..].iter().sum::<usize>() < 13, "{looked:?}");
    // Another video, by its content, has nothing to do with this one.
    let before = one.looked;
    let other = Order {
        video: "another",
        ..order(blue, vec![])
    };
    run(&other, &mut one);
    assert!(one.looked - before >= 13);
}

#[test]
fn large_pictures_wait_in_shorter_queues() {
    let of = |w: usize, h: usize| depth(w * h * 3, 60_000_000, 3);
    assert_eq!([of(720, 404), of(1920, 1080), of(3840, 2160), of(7680, 4320)], [3, 3, 2, 0]);
}

#[test]
fn a_thing_goes_whole_and_the_body_beside_it_does_not() {
    // On the grid: a body, a block that hangs on it by a neck, and a hand apart.
    let mut on = vec![0f32; CELLS];
    let mut fill = |x: std::ops::Range<usize>, y: std::ops::Range<usize>| y.for_each(|y| x.clone().for_each(|x| on[y * G + x] = 1.0));
    fill(60..120, 60..200);
    fill(120..126, 90..93);
    fill(126..150, 80..104);
    fill(20..40, 150..170);
    let bodies = body(&on);
    let cells = |x: usize, y: usize| foreign(&on, &bodies, &touch(0, (x as f32 + 0.5) * W as f32 / G as f32, (y as f32 + 0.5) * H as f32 / G as f32, false));
    let size = |v: &[f32]| v.iter().sum::<f32>() as usize;
    assert_eq!(size(&cells(140, 90)), 24 * 24, "the block, and not the body it hangs on");
    assert_eq!(size(&cells(30, 160)), 20 * 20, "the hand, when the point is on it");
    assert_eq!(size(&cells(43, 160)), 0, "and not when it is beside it");
    assert_eq!(size(&cells(64, 100)), 0, "nothing of the body");
}

#[test]
fn someone_who_leaves_after_a_correction_is_said_to_be_lost() {
    let clip = Clip::of(
        "leaves",
        "color=0x202020:s=320x180:r=30:d=2[w];color=0xC82828:s=120x120:r=30:d=2[p];[w][p]overlay=100:60:enable='lt(n,36)',format=rgb24",
    );
    let file = clip.dir.join("two.mkv");
    let who = |at: i64, x: f32, y: f32| {
        let on = at < 36 && (100.0..220.0).contains(&x) && y > 60.0;
        (on, on)
    };
    let o = Order {
        person: Some(touch(0, 160.0, 120.0, true)),
        touches: vec![touch(30, 90.0, 110.0, false)],
        ..clip.order(&file)
    };
    let (made, _) = run(&o, &mut knows(who));
    assert_eq!(made.lost, [(40, 59)]);
}
