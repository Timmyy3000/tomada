//! Behaviour that needs no font: synthetic anchors only. Ported unchanged from the lab evaluator.

use super::*;

fn anchor(id: u64, text: &str, advance: f64, ink: Option<Rect>) -> Anchor {
    Anchor { id, text: text.into(), advance, ink }
}

fn boxed(id: u64, text: &str) -> Anchor {
    anchor(id, text, 100.0, Some(Rect { x0: 10.0, y0: -80.0, x1: 90.0, y1: 0.0 }))
}

fn line(anchors: Vec<Anchor>, align: Align) -> Line {
    Line { anchors, x: 500.0, baseline: 300.0, align, rows: Vec::new() }
}

fn still() -> LineMotion {
    LineMotion {
        depth: Channel::constant(0.0),
        opacity: Channel::constant(1.0),
        squash: Channel::constant(1.0),
        tracking: Channel::constant(0.0),
        projection: Projection { vanish_x: 500.0, vanish_y: 300.0, focal: 1000.0 },
        camera: None,
    }
}

fn step(amount: f64, start: f64) -> Track {
    Track { amount, start, duration: 0.0, stagger: 0.0, ease: Ease::Linear }
}

#[test]
fn a_still_motion_leaves_the_resting_layout() {
    for (align, left) in [(Align::Left, 500.0), (Align::Center, 350.0), (Align::Right, 200.0)] {
        let got = evaluate_line(&still(), &line(vec![boxed(1, "a"), anchor(2, " ", 100.0, None), boxed(3, "b")], align), 12.0).unwrap();
        assert_eq!((got.left, got.width, got.camera_scale, got.camera_centre), (left, 300.0, 1.0, None));
        assert_eq!(got.glyphs[0].ink, Some(Rect { x0: left + 10.0, y0: 220.0, x1: left + 90.0, y1: 300.0 }));
        assert_eq!((got.glyphs[1].ink, got.glyphs[1].rest_ink), (None, None));
        assert_eq!(got.glyphs[2].xf, Xf { sx: 1.0, sy: 1.0, tx: left + 200.0, ty: 300.0 });
    }
}

#[test]
fn an_empty_line_is_not_an_error() {
    let got = evaluate_line(&still(), &line(vec![], Align::Center), 0.0).unwrap();
    assert!(got.glyphs.is_empty());
    assert_eq!((got.left, got.width), (500.0, 0.0));
    assert_eq!(evaluate_paths(&PathMotion { trim: Channel::constant(0.5) }, &[], 0.0).unwrap(), vec![]);
}

#[test]
fn tracks_clamp_step_and_stagger() {
    let c = Channel::constant(10.0).track(Track { amount: 6.0, start: 2.0, duration: 4.0, stagger: 1.0, ease: Ease::Linear });
    assert_eq!([c.at(-5.0, 0), c.at(2.0, 0), c.at(4.0, 0), c.at(6.0, 0), c.at(99.0, 0)], [10.0, 10.0, 13.0, 16.0, 16.0]);
    assert_eq!([c.at(4.0, 2), c.at(6.0, 2), c.at(8.0, 2)], [10.0, 13.0, 16.0]);
    let s = Channel::constant(0.0).track(step(1.0, 3.0));
    assert_eq!([s.at(2.999, 0), s.at(3.0, 0), s.at(4.0, 0)], [0.0, 1.0, 1.0]);
    // Tracks add, in order.
    let two = Channel::constant(0.0).track(step(2.0, 0.0)).track(step(-0.5, 1.0));
    assert_eq!([two.at(0.0, 0), two.at(1.0, 0)], [2.0, 1.5]);
}

#[test]
fn eases_start_at_zero_and_end_where_they_should() {
    for ease in [Ease::Linear, Ease::In(2), Ease::In(3), Ease::Out(3), Ease::InOut(2), Ease::InOut(3)] {
        assert_eq!((ease.weight(0.0), ease.weight(1.0)), (0.0, 1.0), "{ease:?}");
        let mut last = 0.0;
        for i in 0..=100 {
            let w = ease.weight(i as f64 / 100.0);
            assert!(w >= last, "{ease:?} goes backwards at {i}");
            last = w;
        }
    }
    assert_eq!(Ease::InOut(3).weight(0.5), 0.5);
    for cycles in [1.0, 2.0, 3.0] {
        let wobble = Ease::Wobble { cycles };
        assert_eq!((wobble.weight(0.0), wobble.weight(1.0)), (0.0, 0.0));
    }
    assert_eq!(Ease::Wobble { cycles: 1.0 }.weight(0.25), 0.75);
}

#[test]
fn squash_holds_the_baseline_and_depth_pulls_toward_the_vanishing_point() {
    let mut m = still();
    m.squash = Channel::constant(0.5);
    let got = evaluate_line(&m, &line(vec![boxed(1, "a")], Align::Left), 0.0).unwrap();
    assert_eq!(got.glyphs[0].ink, Some(Rect { x0: 510.0, y0: 260.0, x1: 590.0, y1: 300.0 }));

    // A negative squash flips the glyph; the bounds stay ordered.
    m.squash = Channel::constant(-1.0);
    let flipped = evaluate_line(&m, &line(vec![boxed(1, "a")], Align::Left), 0.0).unwrap().glyphs[0].ink.unwrap();
    assert_eq!(flipped, Rect { x0: 510.0, y0: 300.0, x1: 590.0, y1: 380.0 });

    let mut m = still();
    m.depth = Channel::constant(1000.0);
    let g = &evaluate_line(&m, &line(vec![boxed(1, "a")], Align::Left), 0.0).unwrap().glyphs[0];
    assert_eq!(g.perspective, 0.5);
    assert_eq!(g.ink, Some(Rect { x0: 505.0, y0: 260.0, x1: 545.0, y1: 300.0 }));
}

#[test]
fn the_camera_scales_about_the_target_ink_centre() {
    let mut m = still();
    m.camera = Some(Camera { scale: Channel::constant(2.0), target: Selector::Text { text: "o".into(), nth: 1 } });
    let l = line(vec![boxed(1, "o"), boxed(2, "x"), boxed(3, "o")], Align::Left);
    let got = evaluate_line(&m, &l, 0.0).unwrap();
    assert_eq!(got.camera_centre, Some((750.0, 260.0)));
    assert_eq!(got.glyphs[2].ink, Some(Rect { x0: 670.0, y0: 180.0, x1: 830.0, y1: 340.0 }));
    assert_eq!(got.glyphs[0].ink, Some(Rect { x0: 270.0, y0: 180.0, x1: 430.0, y1: 340.0 }));
}

#[test]
fn bad_input_is_reported() {
    let l = line(vec![boxed(1, "a"), anchor(2, " ", 50.0, None)], Align::Left);
    assert_eq!(evaluate_line(&still(), &l, f64::NAN), Err(MotionError::BadTime));

    let mut m = still();
    m.tracking = Channel::constant(f64::INFINITY);
    assert_eq!(evaluate_line(&m, &l, 0.0), Err(MotionError::BadChannel("tracking")));
    let mut m = still();
    m.depth = Channel::constant(0.0).track(Track { amount: 1.0, start: 0.0, duration: -1.0, stagger: 0.0, ease: Ease::Linear });
    assert_eq!(evaluate_line(&m, &l, 0.0), Err(MotionError::BadChannel("depth")));

    let mut m = still();
    m.projection.focal = 0.0;
    assert_eq!(evaluate_line(&m, &l, 0.0), Err(MotionError::BadProjection));

    let mut m = still();
    m.depth = Channel::constant(-1000.0);
    assert_eq!(evaluate_line(&m, &l, 0.0), Err(MotionError::BehindViewer { id: 1 }));

    for (target, want) in [(Selector::Id(9), MotionError::NoTarget), (Selector::Ordinal(2), MotionError::NoTarget), (Selector::Text { text: "a".into(), nth: 1 }, MotionError::NoTarget), (Selector::Id(2), MotionError::TargetHasNoInk { id: 2 })] {
        let mut m = still();
        m.camera = Some(Camera { scale: Channel::constant(2.0), target });
        assert_eq!(evaluate_line(&m, &l, 0.0), Err(want));
    }
    let mut m = still();
    m.camera = Some(Camera { scale: Channel::constant(0.0), target: Selector::Id(1) });
    assert_eq!(evaluate_line(&m, &l, 0.0), Err(MotionError::BadCameraScale));

    let mut broken = l.clone();
    broken.anchors[0].advance = f64::NAN;
    assert_eq!(evaluate_line(&still(), &broken, 0.0), Err(MotionError::BadLayout));
    assert_eq!(evaluate_paths(&PathMotion { trim: Channel::constant(1.0) }, &[PathAnchor { id: 1, length: -1.0 }], 0.0), Err(MotionError::BadLayout));
    assert!(MotionError::NoTarget.to_string().contains("camera target"));
}

#[test]
fn paths_trim_by_length_with_stagger() {
    let motion = PathMotion { trim: Channel::constant(0.0).track(Track { amount: 1.5, start: 0.0, duration: 10.0, stagger: 5.0, ease: Ease::Linear }) };
    let paths = [PathAnchor { id: 7, length: 200.0 }, PathAnchor { id: 8, length: 50.0 }];
    let got = evaluate_paths(&motion, &paths, 5.0).unwrap();
    assert_eq!((got[0].id, got[0].fraction, got[0].drawn_length), (7, 0.75, 150.0));
    assert_eq!((got[1].id, got[1].fraction, got[1].drawn_length), (8, 0.0, 0.0));
    // Overshoot is clamped.
    assert_eq!(evaluate_paths(&motion, &paths, 100.0).unwrap()[0].fraction, 1.0);
}
