//! A frame of a live preview drawn on a smaller canvas than the film's, with everything in the place
//! and as large as it is there, seen from further away: lengths in pixels, such as a blur's, too.

use std::sync::Arc;

use super::{Group, Looks, Paint, Plate, Scope};
use crate::contract::Rect;
use crate::effects::look::Place;
use crate::solid::draw;
use crate::shutter::{inverse, Move};
use crate::svg::{compose, Affine};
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
    /// Middle on middle. Sides are whole pixels: what is over at one of them, never as much as a pixel, is cut off,
    /// for a line of black there would be seen.
    pub fn new(full: (u32, u32), to: (u32, u32)) -> Smaller {
        let part = (f64::from(to.0) / f64::from(full.0)).max(f64::from(to.1) / f64::from(full.1));
        let over = |to: u32, full: u32| (f64::from(to) - f64::from(full) * part) / 2.0;
        Smaller { full, part, map: [part, 0.0, 0.0, part, over(to.0, full.0), over(to.1, full.1)] }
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
                blur: g.blur * k,
                over: g.over,
                looks: g.looks.as_ref().map(|l| Looks { place: Place { there: compose(self.map, l.place.there), ..l.place }, ..l.clone() }),
                smear: g.smear.iter().map(|m| self.within(*m)).collect(),
                solid: g.solid.as_ref().map(|s| Arc::new(self.solid(s))),
            })
            .collect();
        let scopes: Vec<Scope> = scopes.iter().map(|s| Scope { smear: s.smear.iter().map(|m| self.within(*m)).collect(), ..s.clone() }).collect();
        then(&plates, &groups, &scopes)
    }
}
