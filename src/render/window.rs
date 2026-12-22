//! Where a layer that is drawn alone is drawn, and how much of it each of its
//! passes has to work out: its ink, what its blur and its effects reach from
//! there, and of that only what the canvas can show.

/// Whole pixels, from the first up to and without the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl Area {
    pub fn new(x0: i64, y0: i64, x1: i64, y1: i64) -> Area {
        Area { x0, y0, x1, y1 }
    }

    pub fn grown(self, by: i64) -> Area {
        Area::new(self.x0 - by, self.y0 - by, self.x1 + by, self.y1 + by)
    }

    pub fn both(self, o: Area) -> Area {
        Area::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }

    pub fn round(self, o: Area) -> Area {
        Area::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }

    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// x, y, width and height in a texture whose corner is that of `window`.
    pub fn within(&self, window: &Area) -> [u32; 4] {
        let a = self.both(*window);
        if a.is_empty() {
            return [0; 4];
        }
        [a.x0 - window.x0, a.y0 - window.y0, a.x1 - a.x0, a.y1 - a.y0].map(|v| v as u32)
    }
}

/// How far a step whose file does not say is taken to read from.
pub(super) const UNSAID: i64 = 64;
/// The most room there is round the canvas: ink farther out than this, or what
/// is made of it there, is not drawn. It limits nothing on the canvas.
const MOST: i64 = 1024;
/// Windows are whole numbers of these large, so one that grows by a pixel as
/// its layer moves still fits the texture of the frame before.
const STEP: i64 = 64;

/// The largest side a texture may have, and so a canvas.
const LARGEST: i64 = super::MAX_FRAMED as i64;

/// One side of a window: made a whole number of steps long and no longer than
/// a texture may be, with all of what is shown still in it.
fn side((mut from, to): (i64, i64), shown: (i64, i64)) -> (i64, i64) {
    if shown.1 - shown.0 > LARGEST {
        // Only a clip can be: its middle is what there is room for.
        let from = (shown.0 + shown.1 - LARGEST) / 2;
        return (from, from + LARGEST);
    }
    let over = to - from - LARGEST;
    if over > 0 {
        from += (over / 2).clamp((over - (to - shown.1)).max(0), (shown.0 - from).max(0));
    }
    (from, from + ((to - from + STEP - 1) / STEP * STEP).min(LARGEST))
}

/// In canvas pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    /// The texture the layer is drawn into.
    pub window: Area,
    /// Its own blur, across and then down.
    pub blur: [Area; 2],
    /// What each step has to draw.
    pub steps: Vec<Area>,
    /// What of the last one is laid on the canvas.
    pub laid: Area,
}

impl Plan {
    /// Of a texture the size of the window, with four halves of a float.
    pub fn bytes(&self) -> u64 {
        ((self.window.x1 - self.window.x0) * (self.window.y1 - self.window.y0)) as u64 * 8
    }
}

/// `ink` is the box round what the layer paints, `radius` the reach of its
/// own blur, and `reaches` that of its steps, `None` for one that can draw
/// anywhere. `None`: nothing of it can show.
pub(super) fn plan(canvas: Area, ink: Option<Area>, radius: i64, reaches: &[Option<i64>]) -> Option<Plan> {
    let ink = ink.filter(|i| !i.is_empty());
    let known = reaches.iter().all(Option::is_some);
    // From here on what a step reaches at the most, and how far the ink has come.
    let sum = |of: &[Option<i64>]| of.iter().map(|r| r.unwrap_or(UNSAID)).sum::<i64>();
    let total = radius + sum(reaches);
    let shown = match (ink, known) {
        (Some(ink), true) => canvas.both(ink.grown(total)),
        (None, true) => return None,
        (_, false) => canvas,
    };
    if shown.is_empty() {
        return None;
    }
    let mut window = shown.grown(total).both(canvas.grown(total.min(MOST)));
    if let (Some(ink), true) = (ink, known) {
        window = window.both(ink.grown(total));
    }
    (window.x0, window.x1) = side((window.x0, window.x1), (shown.x0, shown.x1));
    (window.y0, window.y1) = side((window.y0, window.y1), (shown.y0, shown.y1));
    let none = Area::new(0, 0, 0, 0);
    let blur = ink.map_or([none; 2], |i| [Area::new(i.x0 - radius, i.y0, i.x1 + radius, i.y1), i.grown(radius)]);
    let mut come = ink.map(|i| i.grown(radius));
    let steps = (0..reaches.len())
        .map(|k| {
            come = come.zip(reaches[k]).map(|(c, r)| c.grown(r));
            let needed = shown.grown(sum(&reaches[k + 1..])).both(window);
            come.map_or(needed, |c| needed.both(c))
        })
        .collect();
    Some(Plan {
        window,
        blur,
        steps,
        laid: shown.both(window),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Area = Area {
        x0: 0,
        y0: 0,
        x1: 1920,
        y1: 1080,
    };

    #[test]
    fn a_layer_is_drawn_no_larger_than_it_can_show() {
        let ink = Area::new(400, 300, 900, 400);
        // Nothing done to it but a blur of 30, then one that stays where it is and one that reaches 20.
        let p = plan(CANVAS, Some(ink), 30, &[Some(0), Some(20)]).unwrap();
        assert_eq!(p.laid, Area::new(350, 250, 950, 450));
        assert_eq!(p.steps, [Area::new(370, 270, 930, 430), Area::new(350, 250, 950, 450)]);
        assert_eq!(p.blur, [Area::new(370, 300, 930, 400), Area::new(370, 270, 930, 430)]);
        assert_eq!(
            (p.window.x0, p.window.y0, p.window.x1 - p.window.x0, p.window.y1 - p.window.y0),
            (350, 250, 640, 256)
        );
        // A step that does not say can draw on all of the canvas, also where there is no ink at all.
        for ink in [Some(ink), None] {
            let p = plan(CANVAS, ink, 0, &[Some(5), None, Some(7)]).unwrap();
            assert_eq!((p.laid, p.steps[2]), (CANVAS, CANVAS));
            assert_eq!(p.steps[1], CANVAS.grown(7));
            assert!(p.window.both(CANVAS.grown(76)) == CANVAS.grown(76));
        }
        assert!(plan(CANVAS, None, 9, &[Some(5)]).is_none());
    }

    #[test]
    fn what_shows_is_never_larger_than_a_texture() {
        let wide = Area::new(0, 0, 9000, 100);
        let p = plan(wide, Some(wide), 0, &[Some(50)]).unwrap();
        assert_eq!((p.window.x0, p.window.x1, p.laid.x1), (404, 8596, 8596));
    }

    /// However far an effect says it reaches, it is not cut there on the canvas.
    #[test]
    fn a_long_reach_is_followed_to_its_end() {
        let canvas = Area::new(0, 0, 6000, 6000);
        let p = plan(canvas, Some(Area::new(100, 100, 200, 200)), 0, &[Some(1500), Some(10)]).unwrap();
        assert_eq!((p.laid, p.window.x0, p.window.y0), (Area::new(0, 0, 1710, 1710), -1024, -1024));
        assert!(p.window.x1 >= 1710 && p.steps[0].x1 == 1700 && p.steps[1].x1 == 1710);
    }

    #[test]
    fn what_is_off_the_canvas_is_kept_only_as_far_as_it_reaches_in() {
        let left = Area::new(-500, 100, -10, 200);
        assert!(plan(CANVAS, Some(left), 0, &[Some(10)]).is_none());
        let p = plan(CANVAS, Some(left), 0, &[Some(40)]).unwrap();
        assert_eq!((p.laid, p.window.x0), (Area::new(0, 60, 30, 240), -40));
        // Ink much larger than the canvas costs no more than the canvas.
        let p = plan(CANVAS, Some(CANVAS.grown(50_000)), 0, &[Some(10)]).unwrap();
        assert_eq!((p.window.x0, p.window.x1), (-10, 1974));
        // The largest canvas has no room round it; one a little smaller has what is left.
        for (width, from) in [(8192, 0), (8000, -96)] {
            let canvas = Area::new(0, 0, width, 100);
            let p = plan(canvas, Some(canvas.grown(5000)), 0, &[Some(1000)]).unwrap();
            assert_eq!((p.window.x0, p.window.x1, p.laid), (from, from + 8192, canvas));
        }
    }
}
