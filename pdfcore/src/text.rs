//! A text layer on top of `hayro-interpret`: collect every positioned glyph on a page, rebuild
//! lines, blocks and a reading order, and answer the two questions a viewer asks for text
//! selection: "which caret position is under this point?" and "what text and which boxes lie
//! between two caret positions?".
//!
//! Coordinates are page points with the origin at the top-left, y down, after the page's
//! rotation and crop box (`Page::initial_transform(true)`). Multiply by the render scale to get
//! pixels.

use std::collections::HashMap;
use std::ops::Range;

use hayro::hayro_interpret::font::{Glyph as HGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect, Vec2};

/// Font descent assumed below the baseline, as a fraction of the em. PDFs rarely give reliable
/// per-glyph ascent/descent, so every glyph gets the same em box: 0.2 below, 0.8 above.
const DESCENT: f64 = 0.2;
/// Largest gap (in ems) between two glyphs that still counts as the same line. Bigger gaps split
/// a line, which keeps the columns of a multi-column page apart.
const MAX_WORD_GAP: f64 = 1.2;
/// Glyphs drawn one after another in the content stream may be further apart and still be one
/// line: a justified line's stretched word gaps can be as wide as a column gap, but the stream
/// draws a line before moving on, while columns come one after the other.
const MAX_RUN_GAP: f64 = 3.0;
/// A gap wider than this (in ems) between two glyphs means a word break.
const SPACE_GAP: f64 = 0.15;
/// Lines whose baselines are further apart than this (in ems) start a new block.
const MAX_LINE_STEP: f64 = 1.6;

#[derive(Clone, Debug)]
pub struct Glyph {
    /// The Unicode text this glyph stands for ("fi" for a ligature), or U+FFFD if the PDF gives
    /// no way to map it.
    pub text: String,
    pub mapped: bool,
    /// Drawn with text render mode 3 (invisible): the OCR layer of a scanned document.
    pub invisible: bool,
    /// Explicit space glyph. Removed during layout; it only marks a word break.
    is_space: bool,
    /// Baseline start, page space.
    pub origin: Point,
    /// Unit vector along the baseline.
    pub dir: Vec2,
    /// Unit vector from baseline towards the ascender.
    pub up: Vec2,
    /// Em size in points.
    pub size: f64,
    /// Advance along `dir`, in points.
    pub advance: f64,
    /// A word break comes before this glyph (set by layout).
    pub space_before: bool,
}

impl Glyph {
    /// The glyph's em box as four corners: baseline-start, baseline-end, top-end, top-start.
    pub fn quad(&self) -> [Point; 4] {
        let base = self.origin - self.up * (DESCENT * self.size);
        let along = self.dir * self.advance;
        let top = self.up * self.size;
        [base, base + along, base + along + top, base + top]
    }

    pub fn bbox(&self) -> Rect {
        bbox_of(&self.quad())
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    /// Glyphs of this line, as a range of `TextPage::glyphs`.
    pub glyphs: Range<usize>,
    pub bbox: Rect,
    pub block: usize,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub lines: Range<usize>,
    pub bbox: Rect,
}

/// All text on one page, in reading order.
pub struct TextPage {
    pub width: f64,
    pub height: f64,
    pub glyphs: Vec<Glyph>,
    pub lines: Vec<Line>,
    pub blocks: Vec<Block>,
    line_of: Vec<usize>,
    /// From the PDF's user space to these page points (the page's initial transform).
    to_page: Affine,
}

pub struct Selection {
    /// Glyph range, in reading order.
    pub range: Range<usize>,
    /// One highlight quad per line the selection touches.
    pub quads: Vec<[Point; 4]>,
    pub text: String,
}

// ---------------------------------------------------------------------------------------------
// Collecting glyphs

/// Interpret `page` and return its text layer.
pub fn extract(page: &Page<'_>, settings: &InterpreterSettings) -> TextPage {
    let (w, h) = page.render_dimensions();
    let (w, h) = (w as f64, h as f64);
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0.0, 0.0, w, h),
        &cache,
        page.xref(),
        settings.clone(),
    );
    let mut collector = Collector { glyphs: Vec::new(), page: Rect::new(0.0, 0.0, w, h).inflate(2.0, 2.0) };
    interpret_page(page, &mut ctx, &mut collector);
    let glyphs = dedup(collector.glyphs);
    TextPage { to_page: page.initial_transform(true).to_kurbo(), ..layout(glyphs, w, h) }
}

struct Collector {
    glyphs: Vec<Glyph>,
    page: Rect,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for g in run.glyphs() {
            // Glyph space is 1000 units per em; this is the transform hayro renders the outline with.
            let t = props.transform * g.transform();
            let o = t * Point::ZERO;
            let x = t * Point::new(1000.0, 0.0) - o;
            let y = t * Point::new(0.0, 1000.0) - o;
            let size = y.hypot();
            if size < 0.5 || x.hypot() < 1e-6 || !self.page.contains(o) {
                continue; // degenerate, microscopic, or off the page
            }
            let (unicode, adv) = match &**g {
                HGlyph::Outline(g) => (g.as_unicode(), g.advance_width()),
                HGlyph::Type3(g) => (g.as_unicode(), g.advance_width()),
            };
            let up = y / size;
            let (dir, advance) = if vertical {
                (-up, size)
            } else {
                let units = adv.filter(|a| *a > 0.0).unwrap_or(500.0) as f64;
                (x / x.hypot(), (t * Point::new(units, 0.0) - o).hypot())
            };
            let (text, mapped) = match unicode {
                Some(BfString::Char(c)) => (normalize(&c.to_string()), true),
                Some(BfString::String(s)) => (normalize(&s), true),
                None => ("\u{FFFD}".to_string(), false),
            };
            let (text, mapped) = if text.is_empty() { ("\u{FFFD}".to_string(), false) } else { (text, mapped) };
            let is_space = mapped && text.chars().all(char::is_whitespace);
            self.glyphs.push(Glyph {
                text,
                mapped,
                invisible: matches!(mode, DrawMode::Invisible),
                is_space,
                origin: o,
                dir,
                up,
                size,
                advance,
                space_before: false,
            });
        }
    }
}

/// Spell out presentation-form ligatures and drop control characters.
fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            '\u{00A0}' => out.push(' '),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Drop glyphs drawn twice at (almost) the same place: fake bold, drop shadows, and the stroke
/// of text that is filled and stroked in separate operations.
fn dedup(glyphs: Vec<Glyph>) -> Vec<Glyph> {
    const CELL: f64 = 2.0;
    let mut seen: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut out: Vec<Glyph> = Vec::with_capacity(glyphs.len());
    'next: for g in glyphs {
        let tol = 0.15 * g.size;
        let key = |p: Point| ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
        let (kx, ky) = key(g.origin);
        // Search every cell a duplicate within `tol` can be in (large text has a wide tolerance).
        let r = (tol / CELL).ceil() as i64;
        for dx in -r..=r {
            for dy in -r..=r {
                for &i in seen.get(&(kx + dx, ky + dy)).into_iter().flatten() {
                    let o = &out[i];
                    if o.text == g.text && (o.origin - g.origin).hypot() < tol && o.dir.dot(g.dir) > 0.99 {
                        continue 'next;
                    }
                }
            }
        }
        seen.entry((kx, ky)).or_default().push(out.len());
        out.push(g);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Layout: glyphs -> lines -> blocks -> reading order

/// A glyph in its text direction's frame: `u` along the baseline, `v` across it (growing towards
/// the next line).
#[derive(Clone, Copy)]
struct Placed {
    i: usize,
    u: f64,
    v: f64,
    size: f64,
    adv: f64,
}

impl Placed {
    fn u_end(&self) -> f64 {
        self.u + self.adv
    }
    /// Vertical extent of the em box in the line frame (ascender has the smaller `v`).
    fn extent(&self) -> (f64, f64) {
        (self.v - (1.0 - DESCENT) * self.size, self.v + DESCENT * self.size)
    }
}

struct LineBuild {
    glyphs: Vec<Placed>,
    u0: f64,
    u1: f64,
    top: f64,
    bottom: f64,
    /// Baseline and size of the largest glyph: the line's own baseline, not a superscript's.
    v: f64,
    size: f64,
}

impl LineBuild {
    fn new(p: Placed) -> Self {
        let (top, bottom) = p.extent();
        LineBuild { glyphs: vec![p], u0: p.u, u1: p.u_end(), top, bottom, v: p.v, size: p.size }
    }
    fn push(&mut self, p: Placed) {
        let (top, bottom) = p.extent();
        self.u0 = self.u0.min(p.u);
        self.u1 = self.u1.max(p.u_end());
        self.top = self.top.min(top);
        self.bottom = self.bottom.max(bottom);
        if p.size > self.size {
            self.size = p.size;
            self.v = p.v;
        }
        self.glyphs.push(p);
    }
    fn last(&self) -> &Placed {
        self.glyphs.last().unwrap()
    }
    /// Shares enough of the line's height to sit on the same line (superscripts do, the
    /// next line doesn't).
    fn same_row(&self, top: f64, bottom: f64) -> bool {
        let overlap = self.bottom.min(bottom) - self.top.max(top);
        overlap > 0.5 * (self.bottom - self.top).min(bottom - top)
    }
}

fn layout(glyphs: Vec<Glyph>, width: f64, height: f64) -> TextPage {
    // 1. Group glyphs by text direction (to the nearest degree).
    let mut groups: HashMap<i32, Vec<usize>> = HashMap::new();
    for (i, g) in glyphs.iter().enumerate() {
        let mut deg = g.dir.y.atan2(g.dir.x).to_degrees().round() as i32;
        if deg <= -180 {
            deg += 360;
        }
        groups.entry(deg).or_default().push(i);
    }

    // Lines and blocks of all groups, in page space, before ordering.
    struct RawLine {
        glyphs: Vec<usize>,
        spaces: Vec<bool>,
        bbox: Rect,
    }
    struct RawBlock {
        lines: Vec<RawLine>,
        bbox: Rect,
    }
    let mut raw_blocks: Vec<RawBlock> = Vec::new();

    let mut keys: Vec<i32> = groups.keys().copied().collect();
    keys.sort();
    for deg in keys {
        let idx = &groups[&deg];
        let a = (deg as f64).to_radians();
        let d = Vec2::new(a.cos(), a.sin());
        let n = Vec2::new(-d.y, d.x);
        let placed: Vec<Placed> = idx
            .iter()
            .map(|&i| {
                let g = &glyphs[i];
                let o = g.origin.to_vec2();
                Placed { i, u: o.dot(d), v: o.dot(n), size: g.size, adv: g.advance }
            })
            .collect();

        // 2. Runs: consecutive glyphs of the content stream that continue each other.
        let mut runs: Vec<LineBuild> = Vec::new();
        for p in placed {
            if let Some(run) = runs.last_mut() {
                let (top, bottom) = p.extent();
                let gap = p.u - run.last().u_end();
                let em = p.size.max(run.last().size);
                if run.same_row(top, bottom) && gap > -0.5 * em && gap < MAX_RUN_GAP * em {
                    run.push(p);
                    continue;
                }
            }
            runs.push(LineBuild::new(p));
        }

        // 3. Merge runs into lines: same row, left to right, no column-sized gap.
        runs.sort_by(|a, b| a.u0.total_cmp(&b.u0));
        let mut lines: Vec<LineBuild> = Vec::new();
        for run in runs {
            let em = run.size;
            let best = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.same_row(run.top, run.bottom))
                .map(|(k, l)| (k, run.u0 - l.u1))
                .filter(|(_, gap)| *gap > -0.3 * em && *gap < MAX_WORD_GAP * em)
                .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
            match best {
                Some((k, _)) => run.glyphs.into_iter().for_each(|p| lines[k].push(p)),
                None => lines.push(run),
            }
        }

        // 4. Order each line's glyphs, turn space glyphs and gaps into word breaks.
        let mut built: Vec<(LineBuild, RawLine)> = Vec::new();
        for mut l in lines {
            l.glyphs.sort_by(|a, b| a.u.total_cmp(&b.u));
            let mut ids = Vec::new();
            let mut spaces = Vec::new();
            let mut pending = false;
            let mut prev: Option<Placed> = None;
            for p in &l.glyphs {
                if glyphs[p.i].is_space {
                    pending = true;
                    continue;
                }
                let gap_space = prev.is_some_and(|q| p.u - q.u_end() > SPACE_GAP * p.size.max(q.size));
                spaces.push(!ids.is_empty() && (pending || gap_space));
                ids.push(p.i);
                pending = false;
                prev = Some(*p);
            }
            if ids.is_empty() {
                continue;
            }
            let bbox = ids.iter().map(|&i| glyphs[i].bbox()).reduce(|a, b| a.union(b)).unwrap();
            built.push((l, RawLine { glyphs: ids, spaces, bbox }));
        }

        // 5. Blocks: a line continues the block whose last line sits just above it, overlaps it
        //    horizontally and has a similar size.
        built.sort_by(|a, b| a.0.v.total_cmp(&b.0.v).then(a.0.u0.total_cmp(&b.0.u0)));
        struct BlockBuild {
            lines: Vec<RawLine>,
            last_v: f64,
            last_u: (f64, f64),
            last_size: f64,
        }
        let mut blocks: Vec<BlockBuild> = Vec::new();
        for (l, raw) in built {
            let best = blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| {
                    let dv = l.v - b.last_v;
                    let ratio = l.size.max(b.last_size) / l.size.min(b.last_size);
                    let overlap = l.u1.min(b.last_u.1) - l.u0.max(b.last_u.0);
                    let min_w = (l.u1 - l.u0).min(b.last_u.1 - b.last_u.0).max(1e-3);
                    dv > 0.0 && dv < MAX_LINE_STEP * l.size.max(b.last_size) && ratio < 1.3 && overlap > 0.5 * min_w
                })
                .min_by(|a, b| (l.v - a.1.last_v).total_cmp(&(l.v - b.1.last_v)))
                .map(|(k, _)| k);
            match best {
                Some(k) => {
                    let b = &mut blocks[k];
                    b.last_v = l.v;
                    b.last_u = (l.u0, l.u1);
                    b.last_size = l.size;
                    b.lines.push(raw);
                }
                None => {
                    blocks.push(BlockBuild { lines: vec![raw], last_v: l.v, last_u: (l.u0, l.u1), last_size: l.size })
                }
            }
        }
        for b in blocks {
            let bbox = b.lines.iter().map(|l| l.bbox).reduce(|a, b| a.union(b)).unwrap();
            raw_blocks.push(RawBlock { lines: b.lines, bbox });
        }
    }

    // 6. Reading order of blocks: recursive XY-cut on their boxes.
    let boxes: Vec<Rect> = raw_blocks.iter().map(|b| b.bbox).collect();
    let mut order = Vec::new();
    xy_cut((0..boxes.len()).collect(), &boxes, &mut order);

    // 7. Flatten into reading order.
    let mut slots: Vec<Option<Glyph>> = glyphs.into_iter().map(Some).collect();
    let mut page = TextPage {
        width,
        height,
        glyphs: Vec::new(),
        lines: Vec::new(),
        blocks: Vec::new(),
        line_of: Vec::new(),
        to_page: Affine::IDENTITY,
    };
    for bi in order {
        let rb = &raw_blocks[bi];
        let first_line = page.lines.len();
        for rl in &rb.lines {
            let start = page.glyphs.len();
            for (&gi, &sp) in rl.glyphs.iter().zip(&rl.spaces) {
                let mut g = slots[gi].take().unwrap();
                g.space_before = sp;
                page.glyphs.push(g);
                page.line_of.push(page.lines.len());
            }
            page.lines.push(Line { glyphs: start..page.glyphs.len(), bbox: rl.bbox, block: page.blocks.len() });
        }
        page.blocks.push(Block { lines: first_line..page.lines.len(), bbox: rb.bbox });
    }
    page
}

/// Recursive XY-cut: split the boxes at the widest horizontal or vertical band of empty space,
/// top part before bottom, left part before right, until no band is left.
fn xy_cut(idx: Vec<usize>, boxes: &[Rect], out: &mut Vec<usize>) {
    if idx.len() <= 1 {
        out.extend(idx);
        return;
    }
    let y = widest_gap(&idx, |i| (boxes[i].y0, boxes[i].y1));
    let x = widest_gap(&idx, |i| (boxes[i].x0, boxes[i].x1));
    let cut = match (y, x) {
        (Some(y), Some(x)) if x.1 > y.1 => Some((false, x.0)),
        (Some(y), _) => Some((true, y.0)),
        (None, Some(x)) => Some((false, x.0)),
        (None, None) => None,
    };
    match cut {
        Some((horizontal, at)) => {
            let (first, second): (Vec<usize>, Vec<usize>) = idx.into_iter().partition(|&i| {
                let c = boxes[i].center();
                if horizontal { c.y < at } else { c.x < at }
            });
            xy_cut(first, boxes, out);
            xy_cut(second, boxes, out);
        }
        None => {
            let mut idx = idx;
            idx.sort_by(|&a, &b| boxes[a].y0.total_cmp(&boxes[b].y0).then(boxes[a].x0.total_cmp(&boxes[b].x0)));
            out.extend(idx);
        }
    }
}

/// The widest empty band along one axis, as (center, width), if one is at least 1 pt wide.
fn widest_gap(idx: &[usize], span: impl Fn(usize) -> (f64, f64)) -> Option<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = idx.iter().map(|&i| span(i)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f64, f64)> = None;
    let mut end = spans[0].1;
    for &(s, e) in &spans[1..] {
        let gap = s - end;
        if gap >= 1.0 && best.is_none_or(|b| gap > b.1) {
            best = Some(((s + end) / 2.0, gap));
        }
        end = end.max(e);
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Queries

impl TextPage {
    /// The page's text in reading order: words split by spaces, lines by `\n`, blocks by a blank
    /// line.
    pub fn text(&self) -> String {
        self.text_of(0..self.glyphs.len())
    }

    pub fn text_of(&self, range: Range<usize>) -> String {
        let mut s = String::new();
        for i in range.clone() {
            if i > range.start {
                let (a, b) = (self.line_of[i - 1], self.line_of[i]);
                if a != b {
                    s.push_str(if self.lines[a].block != self.lines[b].block { "\n\n" } else { "\n" });
                } else if self.glyphs[i].space_before {
                    s.push(' ');
                }
            }
            s.push_str(&self.glyphs[i].text);
        }
        s
    }

    /// The caret position (0..=glyphs.len()) nearest to `p`, as a click or drag would place it:
    /// the nearest line, then before or after the nearest glyph in it.
    pub fn caret_at(&self, p: Point) -> usize {
        self.nearest(p).map_or(0, |(i, past_middle)| if past_middle { i + 1 } else { i })
    }

    /// The glyph nearest to `p` (what a double or triple click is on), if the page has text.
    pub fn glyph_at(&self, p: Point) -> Option<usize> {
        self.nearest(p).map(|(i, _)| i)
    }

    /// Whether `p` lies in the box of one of the page's lines, the gaps between its words
    /// included: where a viewer shows the I-beam.
    pub fn in_line(&self, p: Point) -> bool {
        self.lines.iter().any(|l| l.bbox.contains(p))
    }

    /// The glyph nearest to `p` in the nearest line, and whether `p` is past its middle.
    fn nearest(&self, p: Point) -> Option<(usize, bool)> {
        let line = self.lines.iter().min_by(|a, b| rect_distance(a.bbox, p).total_cmp(&rect_distance(b.bbox, p)))?;
        let mut best = (f64::INFINITY, line.glyphs.start, false);
        for i in line.glyphs.clone() {
            let g = &self.glyphs[i];
            // Position along the baseline relative to the glyph's start, in points.
            let along = (p - g.origin).dot(g.dir);
            let dist = if along < 0.0 {
                -along
            } else if along > g.advance {
                along - g.advance
            } else {
                0.0
            };
            if dist < best.0 {
                best = (dist, i, along > g.advance / 2.0);
            }
        }
        Some((best.1, best.2))
    }

    /// Everything between the carets nearest to `a` and `b`, whichever way round they are.
    pub fn select(&self, a: Point, b: Point) -> Selection {
        let (ca, cb) = (self.caret_at(a), self.caret_at(b));
        let range = ca.min(cb)..ca.max(cb);
        Selection { text: self.text_of(range.clone()), quads: self.quads(range.clone()), range }
    }

    /// Number of glyphs, which is also the last caret position.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Highlight quads for a glyph range: one per line it touches, from the first glyph's
    /// baseline-start to the last glyph's top-end.
    pub fn quads(&self, range: Range<usize>) -> Vec<[Point; 4]> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let mut quads = Vec::new();
        let mut i = range.start;
        while i < range.end {
            let line = &self.lines[self.line_of[i]];
            let end = line.glyphs.end.min(range.end);
            let (first, last) = (self.glyphs[i].quad(), self.glyphs[end - 1].quad());
            quads.push([first[0], last[1], last[2], first[3]]);
            i = end;
        }
        quads
    }

    /// The quads a text mark over glyph range `range` covers: one per line it touches, as
    /// [`TextPage::quads`], taken back to the PDF's user space (before the page's rotation and
    /// crop box), each one's corners in the order Acrobat writes `/QuadPoints`: top-left,
    /// top-right, bottom-left, bottom-right of the line as it reads.
    pub fn mark_quads(&self, range: Range<usize>) -> Vec<[Point; 4]> {
        let to_user = self.to_page.inverse();
        self.quads(range).into_iter().map(|[bs, be, te, ts]| [ts, te, bs, be].map(|p| to_user * p)).collect()
    }

    /// The word around glyph `glyph` (a double click, with [`TextPage::glyph_at`]): glyphs up to
    /// the nearest word breaks on its line.
    pub fn word_at(&self, glyph: usize) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        let i = glyph.min(self.len() - 1);
        // Letters and digits form words; punctuation next to them doesn't join in (as in a browser).
        let wordy = |k: usize| self.glyphs[k].text.chars().next().is_some_and(char::is_alphanumeric);
        let joined = |a: usize, b: usize| {
            self.line_of[a] == self.line_of[b] && !self.glyphs[b].space_before && wordy(a) == wordy(b)
        };
        let mut start = i;
        while start > 0 && joined(start - 1, start) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < self.len() && joined(end - 1, end) {
            end += 1;
        }
        start..end
    }

    /// The line around glyph `glyph` (a triple click).
    pub fn line_at(&self, glyph: usize) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        self.lines[self.line_of[glyph.min(self.len() - 1)]].glyphs.clone()
    }
}

fn rect_distance(r: Rect, p: Point) -> f64 {
    let dx = (r.x0 - p.x).max(0.0).max(p.x - r.x1);
    let dy = (r.y0 - p.y).max(0.0).max(p.y - r.y1);
    dx.hypot(dy)
}

fn bbox_of(points: &[Point]) -> Rect {
    let mut r = Rect::from_points(points[0], points[0]);
    for &p in &points[1..] {
        r = r.union_pt(p);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(text: &str, x: f64, y: f64, size: f64) -> Glyph {
        Glyph {
            text: text.into(),
            mapped: true,
            invisible: false,
            is_space: false,
            origin: Point::new(x, y),
            dir: Vec2::new(1.0, 0.0),
            up: Vec2::new(0.0, -1.0),
            size,
            advance: size * 0.5,
            space_before: false,
        }
    }

    #[test]
    fn dedup_drops_a_large_heading_drawn_twice_a_few_points_apart() {
        // A 30 pt "T" drawn again 4.4 pt to the right (fake bold): inside 0.15 em (4.5 pt), two cells away.
        let out = dedup(vec![glyph("T", 100.0, 100.0, 30.0), glyph("T", 104.4, 100.0, 30.0)]);
        assert_eq!(out.len(), 1);
        // A real second letter one advance further on stays.
        let out = dedup(vec![glyph("T", 100.0, 100.0, 30.0), glyph("T", 115.0, 100.0, 30.0)]);
        assert_eq!(out.len(), 2);
    }
}
