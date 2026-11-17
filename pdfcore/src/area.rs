//! The area of a page that a comment takes: where the pointer is on it. Words and icons take
//! their whole quad; what's drawn with a pen (the lines of shapes, and ink) only the stroke,
//! within a tolerance, and the inside of a filled shape.
//!
//! Positions are page points, as for links (see `links.rs`).

use hayro::kurbo::{Point, Rect, Vec2};

use crate::links::Quad;

/// The area of a page that a comment takes, in page points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    parts: Vec<Part>,
}

/// A piece of an [`Area`].
#[derive(Clone, Debug, PartialEq)]
enum Part {
    /// All of a quad: the words of a text mark on one line, or the rect of an icon.
    Quad(Quad),
    /// A stroke of the pen.
    Stroke(Stroke),
}

/// What a pen draws: a line through some points, maybe back to the first and filled.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stroke {
    /// The points it goes through, in order; one alone is a dot.
    points: Vec<Point>,
    /// Does it go back from the last point to the first?
    closed: bool,
    /// Is its inside filled (closed strokes only)?
    filled: bool,
    /// Half its width.
    half_width: f64,
}

impl Stroke {
    /// A line through `points` (at least one), `width` wide.
    pub(crate) fn open(points: Vec<Point>, width: f64) -> Stroke {
        assert!(!points.is_empty(), "a stroke goes through a point at least");
        Stroke { points, closed: false, filled: false, half_width: width.max(0.0) / 2.0 }
    }

    /// The outline of a shape through `points` (at least one) and back to the first, `width`
    /// wide, its inside `filled` or not.
    pub(crate) fn closed(points: Vec<Point>, filled: bool, width: f64) -> Stroke {
        Stroke { closed: true, filled, ..Stroke::open(points, width) }
    }

    /// Its segments, each from a point to the next (and back to the first if it's closed).
    fn segments(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        let back = self.closed.then(|| (self.points[self.points.len() - 1], self.points[0]));
        self.points.windows(2).map(|w| (w[0], w[1])).chain(back)
    }

    /// Is `p` within `tolerance` of what's drawn (or inside it, if it's filled)?
    fn contains(&self, p: Point, tolerance: f64) -> bool {
        let reach = tolerance + self.half_width;
        let near = match self.points.as_slice() {
            [dot] => dot.distance(p) <= reach,
            _ => self.segments().any(|(a, b)| distance_to_segment(p, a, b) <= reach),
        };
        near || (self.filled && self.encloses(p))
    }

    /// Is `p` inside the closed line (even-odd rule)?
    fn encloses(&self, p: Point) -> bool {
        let mut inside = false;
        for (a, b) in self.segments() {
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                inside = !inside;
            }
        }
        inside
    }

    /// The smallest rectangle around the points it goes through.
    fn point_bounds(&self) -> Rect {
        let start = Rect::from_points(self.points[0], self.points[0]);
        self.points.iter().fold(start, |r, p| r.union_pt(*p))
    }

    /// Rectangles that between them cover it, grown by `tolerance`: one per stretch of the line,
    /// the stretches of equal length, `stretch` at most; a filled shape's in bands across it, as
    /// high as a stretch at most, each as wide as the shape in it.
    fn boxes(&self, tolerance: f64, stretch: f64) -> Vec<Rect> {
        let grow = tolerance + self.half_width;
        if self.filled {
            return self.bands(stretch).into_iter().map(|r| r.inflate(grow, grow)).collect();
        }
        let length: f64 = self.segments().map(|(a, b)| a.distance(b)).sum();
        let piece = length / (length / stretch).ceil().max(1.0);
        let mut boxes = Vec::new();
        // The stretch so far, and how long it is.
        let (mut current, mut done) = (Rect::from_points(self.points[0], self.points[0]), 0.0);
        for (a, b) in self.segments() {
            let len = a.distance(b);
            // How far along this segment the last stretch to end on it ended.
            let mut at = 0.0;
            while done + (len - at) > piece + 1e-9 {
                at += piece - done;
                let end = a.lerp(b, at / len);
                boxes.push(current.union_pt(end).inflate(grow, grow));
                (current, done) = (Rect::from_points(end, end), 0.0);
            }
            done += len - at;
            current = current.union_pt(b);
        }
        if done > 1e-9 || boxes.is_empty() {
            boxes.push(current.inflate(grow, grow));
        }
        boxes
    }

    /// The closed shape cut across into bands of equal height, `height` at most, each as wide as
    /// the shape is within it: as its points and the crossings of its sides inside the band reach.
    fn bands(&self, height: f64) -> Vec<Rect> {
        let all = self.point_bounds();
        let n = (all.height() / height).ceil().max(1.0) as usize;
        let band = all.height() / n as f64;
        (0..n)
            .filter_map(|k| {
                let (y0, y1) = (all.y0 + band * k as f64, all.y0 + band * (k + 1) as f64);
                let points = self.points.iter().copied().filter(|p| (y0..=y1).contains(&p.y));
                let crossings = self.segments().filter(|(a, b)| a.y != b.y).flat_map(|(a, b)| {
                    let across = move |y: &f64| (a.y.min(b.y)..=a.y.max(b.y)).contains(y);
                    [y0, y1].into_iter().filter(across).map(move |y| a.lerp(b, (y - a.y) / (b.y - a.y)))
                });
                let xs: Vec<f64> = points.chain(crossings).map(|p| p.x).collect();
                let (x0, x1) = (xs.iter().copied().reduce(f64::min)?, xs.iter().copied().reduce(f64::max)?);
                Some(Rect::new(x0, y0, x1, y1))
            })
            .collect()
    }
}

/// How far `p` is from the segment from `a` to `b`.
fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab: Vec2 = b - a;
    let len2 = ab.hypot2();
    let t = if len2 == 0.0 { 0.0 } else { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) };
    p.distance(a + ab * t)
}

impl Area {
    /// An area of `quads`, each taken whole.
    pub(crate) fn quads(quads: Vec<Quad>) -> Area {
        Area { parts: quads.into_iter().map(Part::Quad).collect() }
    }

    /// An area of `strokes`.
    pub(crate) fn strokes(strokes: Vec<Stroke>) -> Area {
        Area { parts: strokes.into_iter().map(Part::Stroke).collect() }
    }

    /// Adds `other` to it.
    pub(crate) fn extend(&mut self, other: Area) {
        self.parts.extend(other.parts);
    }

    /// Is page point `p` on it: inside a quad or a filled shape, or within `tolerance` page
    /// points of a stroke?
    pub fn contains(&self, p: Point, tolerance: f64) -> bool {
        self.parts.iter().any(|part| match part {
            Part::Quad(q) => q.contains(p),
            Part::Stroke(s) => s.contains(p, tolerance),
        })
    }

    /// The bounds of each of its parts, in order: each line of a text mark's words, an icon's
    /// rect, each stroke of the pen as a whole (its width taken in).
    pub fn part_bounds(&self) -> Vec<Rect> {
        self.parts
            .iter()
            .map(|part| match part {
                Part::Quad(q) => q.bounds(),
                Part::Stroke(s) => s.point_bounds().inflate(s.half_width, s.half_width),
            })
            .collect()
    }

    /// Rectangles that between them cover it, its strokes grown by `tolerance` page points, in
    /// order: each quad's bounds; along a stroke one per stretch of it, the stretches of equal
    /// length, `stretch` page points at most; a filled shape in bands across it, as high as a
    /// stretch at most. So that between them they take little more than the area.
    pub fn boxes(&self, tolerance: f64, stretch: f64) -> Vec<Rect> {
        self.parts
            .iter()
            .flat_map(|part| match part {
                Part::Quad(q) => vec![q.bounds()],
                Part::Stroke(s) => s.boxes(tolerance, stretch),
            })
            .collect()
    }
}
