//! A frame of a live preview drawn on a smaller canvas than the film's, with everything in the place
//! and as large as it is there, seen from further away: lengths in pixels, such as a blur's, too.

use std::sync::Arc;

use super::{Group, Looks, Paint, Plate, Scope, MAX_BLUR};
use crate::contract::Rect;
use crate::effects::look::Place;
use crate::solid::draw;
use crate::shutter::{inverse, Move};
use crate::svg::{compose, Affine, IDENTITY};
use crate::text::Shape;

/// From the film's canvas to a smaller one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Smaller {
    full: (u32, u32),
    /// How long a pixel of the film is there.
    pub part: f64,
    map: Affine,
}

impl Smaller {
    /// Middle on middle. [`Smaller::size`] gives a size of the canvas's own shape; where there is none quite so, what is over
    /// at a side is cut off, for a line of black there would be seen.
    pub fn new(full: (u32, u32), to: (u32, u32)) -> Smaller {
        let part = (f64::from(to.0) / f64::from(full.0)).max(f64::from(to.1) / f64::from(full.1));
        let over = |to: u32, full: u32| (f64::from(to) - f64::from(full) * part) / 2.0;
        Smaller { full, part, map: [part, 0.0, 0.0, part, over(to.0, full.0), over(to.1, full.1)] }
    }

    /// The size nearest to `part` of the `view` in which the whole canvas has the very shape it has: sides are whole
    /// pixels, and a size that is only rounded would shift the picture when it turns sharp. Never larger than the view.
    pub fn size(full: (u32, u32), view: (u32, u32), part: f64) -> (u32, u32) {
        let (wide, high) = (f64::from(view.0) * part, f64::from(full.1) / f64::from(full.0));
        let most = if part < 1.0 { (wide * 1.06) as u32 } else { view.0 };
        let sizes = (((wide * 0.94).ceil() as u32).max(1)..=most.min(view.0)).map(|w| (w, (f64::from(w) * high).round() as u32)).filter(|(_, h)| (1..=view.1).contains(h));
        // To a sixty-fourth of a pixel: what is nearer than that is nobody's to see, and then the nearer size counts.
        let off = |(w, h): &(u32, u32)| (((f64::from(*w) * high - f64::from(*h)).abs() * 64.0) as u32, (f64::from(*w) - wide).abs() as u32);
        sizes.min_by_key(off).unwrap_or(((wide.round() as u32).clamp(1, view.0), ((f64::from(view.1) * part).round() as u32).clamp(1, view.1)))
    }

    /// Where the whole canvas lies, for an effect: it counts in the film's pixels.
    pub fn place(&self) -> Place {
        Place { size: (f64::from(self.full.0), f64::from(self.full.1)), there: self.map, corner: (0.0, 0.0), open: false }
    }

    /// A map from the canvas to the canvas.
    fn within(&self, m: Affine) -> Affine {
        inverse(self.map).map_or(m, |back| compose(self.map, compose(m, back)))
    }

    fn shape(&self, s: &Shape) -> Shape {
        let [k, _, _, _, x, y] = self.map;
        let b = s.bounds;
        Shape { segs: s.segs.iter().map(|[x0, y0, x1, y1]| [x0 * k + x, y0 * k + y, x1 * k + x, y1 * k + y]).collect(), bounds: Rect { x0: b.x0 * k + x, y0: b.y0 * k + y, x1: b.x1 * k + x, y1: b.y1 * k + y } }
    }

    fn solid(&self, frame: &draw::Frame) -> draw::Frame {
        let mut out = frame.clone();
        // It fills whatever canvas it is drawn on: only what moves it there is another length.
        out.lay = self.within(frame.lay);
        // Kept by this: the film's own size is another picture.
        out.key.extend(b"smaller");
        self.map.iter().for_each(|v| out.key.extend(v.to_le_bytes()));
        out
    }

    /// Hand the parts of a frame on as they lie on the smaller canvas.
    pub fn with<T>(&self, plates: &[Plate], groups: &[Group], scopes: &[Scope], then: impl FnOnce(&[Plate], &[Group], &[Scope]) -> T) -> T {
        let k = self.part;
        let moves: Vec<Vec<Move>> = plates.iter().map(|p| p.moves.iter().map(|m| Move { x: m.x * k, y: m.y * k, scale: m.scale * k, ..*m }).collect()).collect();
        let plates: Vec<Plate> = plates.iter().zip(&moves).map(|(p, moves)| Plate { x: p.x * k, y: p.y * k, scale: p.scale * k, held: p.held * k, moves, ..*p }).collect();
        let shapes: Vec<Vec<Vec<Shape>>> = groups.iter().map(|g| g.paints.iter().map(|p| p.shapes.iter().map(|s| self.shape(s)).collect()).collect()).collect();
        let groups: Vec<Group> = groups
            .iter()
            .zip(&shapes)
            .map(|(g, shapes)| Group {
                paints: g.paints.iter().zip(shapes).map(|(p, shapes)| Paint { shapes: shapes.iter().collect(), color: p.color, even_odd: p.even_odd, brush: p.brush.as_ref().map(|b| b.moved(self.map)), folds: p.folds.clone() }).collect(),
                blur: g.blur.min(MAX_BLUR) * k,
                over: g.over,
                looks: g.looks.as_ref().map(|l| Looks { place: Place { there: compose(self.map, l.place.there), ..l.place }, ..l.clone() }),
                smear: g.smear.iter().map(|m| self.within(*m)).collect(),
                sheet: g.sheet.as_ref().map(|s| s.within(self.map)),
                solid: g.solid.as_ref().map(|s| Arc::new(self.solid(s))),
            })
            .collect();
        let scopes: Vec<Scope> = scopes.iter().map(|s| Scope { smear: s.smear.iter().map(|m| self.within(*m)).collect(), sheet: s.sheet.as_ref().map(|s| s.within(self.map)), on: if s.on == IDENTITY { IDENTITY } else { self.within(s.on) }, ..s.clone() }).collect();
        then(&plates, &groups, &scopes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_picture_has_the_films_own_shape() {
        let hd = (1920, 1080);
        assert_eq!([Smaller::size(hd, (1600, 900), 0.5), Smaller::size(hd, (1280, 720), 0.25), Smaller::size((3840, 2160), (1600, 900), 1.0)], [(800, 450), (320, 180), (1600, 900)]);
        // Whatever the viewer's size, nothing is shifted by as much as a quarter of one of its pixels.
        for (full, most) in [(hd, 0.25), ((3840, 2160), 0.25), ((1080, 1920), 0.25), ((1080, 1350), 0.25), ((1234, 777), 0.25)] {
            for wide in 300..1300u32 {
                let view = (wide, (f64::from(wide) * f64::from(full.1) / f64::from(full.0)).round() as u32);
                for part in [1.0, 0.5, 0.25] {
                    let to = Smaller::size(full, view, part);
                    assert!(to.0 <= view.0 && to.1 <= view.1 && (f64::from(to.0) / f64::from(view.0) - part).abs() < 0.065 * part + 0.002, "{full:?} in {view:?} at {part}: {to:?}");
                    let map = Smaller::new(full, to).map;
                    let shift = (map[4].abs() / f64::from(to.0) * f64::from(view.0)).max(map[5].abs() / f64::from(to.1) * f64::from(view.1));
                    assert!(shift < most, "{full:?} in {view:?} at {part}: {to:?} is shifted by {shift:.2}");
                }
            }
        }
    }
}
