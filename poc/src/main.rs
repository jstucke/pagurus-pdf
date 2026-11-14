//! pdftext-poc: renders PDF pages with hayro and overlays the text layer from `text.rs`, so its
//! quality can be judged by eye and against poppler's `pdftotext`.
//!
//! Usage:
//!   pdftext-poc FILE.pdf [--pages 1-3,7] [--out DIR] [--scale 2] [--no-render] [--compare]
//!                        [--select PAGE:X1,Y1:X2,Y2]...
//!
//! Per page it writes DIR/page-NNN.png (render + overlay) and DIR/page-NNN.txt (extracted text).
//! Overlay: light blue = glyph boxes, red = glyphs with no Unicode mapping, green = invisible
//! (OCR) text, thin blue = lines, orange = blocks with their reading-order number, magenta =
//! reading-order path, yellow = selection.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use hayro::hayro_interpret::InterpreterSettings;
use pdfcore::text;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Point;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use image::{Rgba, RgbaImage};

struct Args {
    file: PathBuf,
    pages: Option<Vec<usize>>,
    out: PathBuf,
    scale: f32,
    render: bool,
    compare: bool,
    selects: Vec<(usize, Point, Point)>,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let mut file = None;
    let mut a = Args { file: PathBuf::new(), pages: None, out: PathBuf::new(), scale: 2.0, render: true, compare: false, selects: vec![] };
    let mut out = None;
    while let Some(arg) = it.next() {
        let mut val = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--pages" => a.pages = Some(parse_pages(&val("--pages")?)?),
            "--out" => out = Some(PathBuf::from(val("--out")?)),
            "--scale" => a.scale = val("--scale")?.parse().map_err(|e| format!("--scale: {e}"))?,
            "--no-render" => a.render = false,
            "--compare" => a.compare = true,
            "--select" => a.selects.push(parse_select(&val("--select")?)?),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s => file = Some(PathBuf::from(s)),
        }
    }
    a.file = file.ok_or("usage: pdftext-poc FILE.pdf [--pages 1-3,7] [--out DIR] [--scale 2] [--no-render] [--compare] [--select PAGE:X1,Y1:X2,Y2]")?;
    let stem = a.file.file_stem().map(|s| s.to_string_lossy().replace(' ', "_")).unwrap_or_default();
    a.out = out.unwrap_or_else(|| PathBuf::from("out").join(stem));
    Ok(a)
}

/// "1-3,7" -> [1, 2, 3, 7] (1-based).
fn parse_pages(s: &str) -> Result<Vec<usize>, String> {
    let mut v = Vec::new();
    for part in s.split(',') {
        let num = |x: &str| x.trim().parse::<usize>().map_err(|e| format!("--pages {x}: {e}"));
        match part.split_once('-') {
            Some((a, b)) => v.extend(num(a)?..=num(b)?),
            None => v.push(num(part)?),
        }
    }
    Ok(v)
}

/// "2:72,100:300,140" -> page 2, from (72,100) to (300,140), in page points.
fn parse_select(s: &str) -> Result<(usize, Point, Point), String> {
    let err = || format!("--select {s}: expected PAGE:X1,Y1:X2,Y2");
    let mut parts = s.split(':');
    let page = parts.next().and_then(|p| p.parse().ok()).ok_or_else(err)?;
    let mut pt = || -> Result<Point, String> {
        let (x, y) = parts.next().and_then(|p| p.split_once(',')).ok_or_else(err)?;
        Ok(Point::new(x.parse().map_err(|_| err())?, y.parse().map_err(|_| err())?))
    };
    Ok((page, pt()?, pt()?))
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let data = std::fs::read(&args.file).unwrap_or_else(|e| panic!("reading {}: {e}", args.file.display()));
    let t = Instant::now();
    let pdf = Pdf::new(data).unwrap_or_else(|e| panic!("parsing {}: {e:?}", args.file.display()));
    let load_ms = t.elapsed().as_secs_f64() * 1000.0;
    let n_pages = pdf.pages().len();
    std::fs::create_dir_all(&args.out).expect("creating output dir");
    println!("{}: {n_pages} pages, parsed in {load_ms:.1} ms -> {}", args.file.display(), args.out.display());

    let pages: Vec<usize> = args.pages.clone().unwrap_or_else(|| (1..=n_pages).collect());
    let settings = InterpreterSettings::default();
    let cache = RenderCache::new();
    let has_pdftotext = args.compare && Command::new("pdftotext").arg("-v").output().is_ok();

    println!(
        "{:>5} {:>7} {:>6} {:>6} {:>5} {:>6} {:>8} {:>8} {:>7} {:>7}",
        "page", "glyphs", "unmap", "invis", "lines", "blocks", "text ms", "rend ms", "words%", "order%"
    );
    let mut totals = Totals::default();
    for &p in &pages {
        if p == 0 || p > n_pages {
            eprintln!("page {p} out of range 1..={n_pages}");
            continue;
        }
        let page = &pdf.pages()[p - 1];

        let t = Instant::now();
        let tp = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| text::extract(page, &settings))) {
            Ok(tp) => tp,
            Err(_) => {
                println!("{p:>5} text extraction panicked");
                totals.panics += 1;
                continue;
            }
        };
        let text_ms = t.elapsed().as_secs_f64() * 1000.0;
        let page_text = tp.text();
        std::fs::write(args.out.join(format!("page-{p:03}.txt")), &page_text).expect("writing text");

        let mut render_ms = f64::NAN;
        let mut img = None;
        if args.render {
            let t = Instant::now();
            let ps = PixmapSettings { x_scale: args.scale, y_scale: args.scale, bg_color: WHITE };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render(page, &cache, &settings, &RenderSettings::default(), &ps)
            })) {
                Ok(pix) => {
                    render_ms = t.elapsed().as_secs_f64() * 1000.0;
                    // Rendered on opaque white, so premultiplied == straight alpha.
                    img = RgbaImage::from_raw(pix.width() as u32, pix.height() as u32, pix.data_as_u8_slice().to_vec());
                }
                Err(_) => {
                    println!("{p:>5} rendering panicked");
                    totals.panics += 1;
                }
            }
        }

        let (words, order) = if has_pdftotext {
            compare(&args.file, p, &page_text).unwrap_or((f64::NAN, f64::NAN))
        } else {
            (f64::NAN, f64::NAN)
        };

        let unmapped = tp.glyphs.iter().filter(|g| !g.mapped).count();
        let invisible = tp.glyphs.iter().filter(|g| g.invisible).count();
        println!(
            "{p:>5} {:>7} {unmapped:>6} {invisible:>6} {:>5} {:>6} {text_ms:>8.1} {render_ms:>8.1} {:>7} {:>7}",
            tp.glyphs.len(),
            tp.lines.len(),
            tp.blocks.len(),
            pct(words),
            pct(order)
        );
        totals.add(tp.glyphs.len(), unmapped, text_ms, render_ms, words, order);

        let mut selections = Vec::new();
        for &(sp, a, b) in args.selects.iter().filter(|s| s.0 == p) {
            let sel = tp.select(a, b);
            println!("      select page {sp} ({:.0},{:.0})->({:.0},{:.0}): glyphs {:?}\n      ┌──\n{}\n      └──",
                a.x, a.y, b.x, b.y, sel.range, indent(&sel.text));
            std::fs::write(args.out.join(format!("page-{p:03}.selection.txt")), &sel.text).expect("writing selection");
            selections.push((a, b, sel));
        }

        if let Some(mut img) = img {
            overlay(&mut img, &tp, &selections, args.scale as f64);
            img.save(args.out.join(format!("page-{p:03}.png"))).expect("writing png");
        }
    }
    totals.print();
}

fn pct(x: f64) -> String {
    if x.is_nan() { "-".into() } else { format!("{:.1}", x * 100.0) }
}

fn indent(s: &str) -> String {
    s.lines().map(|l| format!("      │ {l}")).collect::<Vec<_>>().join("\n")
}

#[derive(Default)]
struct Totals {
    pages: usize,
    glyphs: usize,
    unmapped: usize,
    text_ms: Vec<f64>,
    render_ms: Vec<f64>,
    words: Vec<f64>,
    order: Vec<f64>,
    panics: usize,
}

impl Totals {
    fn add(&mut self, glyphs: usize, unmapped: usize, text_ms: f64, render_ms: f64, words: f64, order: f64) {
        self.pages += 1;
        self.glyphs += glyphs;
        self.unmapped += unmapped;
        self.text_ms.push(text_ms);
        if !render_ms.is_nan() {
            self.render_ms.push(render_ms);
        }
        if !words.is_nan() {
            self.words.push(words);
            self.order.push(order);
        }
    }
    fn print(&self) {
        let stat = |v: &[f64]| -> String {
            if v.is_empty() {
                return "-".into();
            }
            let mut s = v.to_vec();
            s.sort_by(f64::total_cmp);
            format!("median {:.1}, max {:.1}", s[s.len() / 2], s[s.len() - 1])
        };
        let mean = |v: &[f64]| if v.is_empty() { f64::NAN } else { v.iter().sum::<f64>() / v.len() as f64 };
        println!("---");
        println!(
            "{} pages, {} glyphs, {} unmapped ({:.2}%), {} panics",
            self.pages,
            self.glyphs,
            self.unmapped,
            100.0 * self.unmapped as f64 / self.glyphs.max(1) as f64,
            self.panics
        );
        println!("text ms: {}   render ms: {}", stat(&self.text_ms), stat(&self.render_ms));
        if !self.words.is_empty() {
            let worst = self.order.iter().copied().fold(f64::INFINITY, f64::min);
            println!(
                "vs pdftotext: words {}% (mean), order {}% (mean), worst page order {}%",
                pct(mean(&self.words)),
                pct(mean(&self.order)),
                pct(worst)
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Comparison with poppler's pdftotext (a reference, not ground truth)

/// (words, order): `words` is the F1 score of the two word multisets; `order` is the longest
/// common subsequence of the two word sequences over the longer one, so it drops when the
/// reading order differs.
fn compare(file: &Path, page: usize, ours: &str) -> Option<(f64, f64)> {
    let out = Command::new("pdftotext")
        .args(["-q", "-enc", "UTF-8", "-f", &page.to_string(), "-l", &page.to_string()])
        .arg(file)
        .arg("-")
        .output()
        .ok()?;
    let theirs = String::from_utf8_lossy(&out.stdout);
    let a = words(ours);
    let b = words(&theirs);
    if a.is_empty() && b.is_empty() {
        return Some((1.0, 1.0));
    }
    if a.is_empty() || b.is_empty() {
        return Some((0.0, 0.0));
    }
    let mut counts = std::collections::HashMap::<&str, i64>::new();
    for w in &b {
        *counts.entry(w).or_default() += 1;
    }
    let mut common = 0;
    for w in &a {
        if let Some(c) = counts.get_mut(w.as_str()).filter(|c| **c > 0) {
            *c -= 1;
            common += 1;
        }
    }
    let f1 = 2.0 * common as f64 / (a.len() + b.len()) as f64;
    Some((f1, lcs(&a, &b) as f64 / a.len().max(b.len()) as f64))
}

/// Words with surrounding punctuation trimmed, and words hyphenated across lines rejoined, so the
/// two tools' different handling of these doesn't count as a difference.
fn words(s: &str) -> Vec<String> {
    let s = s.replace("-\n", "");
    s.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

fn lcs(a: &[String], b: &[String]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for x in a {
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y { prev[j] + 1 } else { prev[j + 1].max(cur[j]) };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

// ---------------------------------------------------------------------------------------------
// Overlay drawing

fn overlay(img: &mut RgbaImage, tp: &text::TextPage, selections: &[(Point, Point, text::Selection)], s: f64) {
    let sc = |p: Point| Point::new(p.x * s, p.y * s);
    for g in &tp.glyphs {
        let color = if !g.mapped {
            [230, 30, 30, 110]
        } else if g.invisible {
            [0, 170, 60, 60]
        } else {
            [40, 140, 255, 38]
        };
        fill_quad(img, g.quad().map(sc), color);
    }
    for (_, _, sel) in selections {
        for q in &sel.quads {
            fill_quad(img, q.map(sc), [255, 215, 0, 110]);
        }
    }
    for l in &tp.lines {
        stroke_rect(img, l.bbox.scale_from_origin(s), [30, 90, 255, 160], 1);
    }
    let centers: Vec<Point> = tp.blocks.iter().map(|b| sc(b.bbox.center())).collect();
    for w in centers.windows(2) {
        line(img, w[0], w[1], [210, 0, 160, 170], 2);
    }
    for (k, b) in tp.blocks.iter().enumerate() {
        let r = b.bbox.scale_from_origin(s).inflate(2.0, 2.0);
        stroke_rect(img, r, [255, 130, 0, 230], 2);
        label(img, r.x0 as i64, r.y0 as i64 - 17, k + 1);
    }
    for (a, b, _) in selections {
        for p in [a, b] {
            let c = sc(*p);
            fill_quad(img, [c + (-4.0, -4.0), c + (4.0, -4.0), c + (4.0, 4.0), c + (-4.0, 4.0)], [255, 0, 0, 255]);
        }
    }
}

fn blend(img: &mut RgbaImage, x: i64, y: i64, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i64 || y >= img.height() as i64 {
        return;
    }
    let px = img.get_pixel_mut(x as u32, y as u32);
    let a = c[3] as u32;
    for k in 0..3 {
        px.0[k] = ((c[k] as u32 * a + px.0[k] as u32 * (255 - a)) / 255) as u8;
    }
    px.0[3] = 255;
}

/// Fill a convex quad.
fn fill_quad(img: &mut RgbaImage, q: [Point; 4], c: [u8; 4]) {
    let (x0, x1) = (q.iter().map(|p| p.x).fold(f64::MAX, f64::min), q.iter().map(|p| p.x).fold(f64::MIN, f64::max));
    let (y0, y1) = (q.iter().map(|p| p.y).fold(f64::MAX, f64::min), q.iter().map(|p| p.y).fold(f64::MIN, f64::max));
    let inside = |x: f64, y: f64| {
        let mut sign = 0.0;
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            let cross = (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
            if cross.abs() < 1e-9 {
                continue;
            }
            if sign == 0.0 {
                sign = cross.signum();
            } else if cross.signum() != sign {
                return false;
            }
        }
        true
    };
    for y in y0.floor() as i64..=y1.ceil() as i64 {
        for x in x0.floor() as i64..=x1.ceil() as i64 {
            if inside(x as f64 + 0.5, y as f64 + 0.5) {
                blend(img, x, y, c);
            }
        }
    }
}

fn line(img: &mut RgbaImage, a: Point, b: Point, c: [u8; 4], w: i64) {
    let steps = (b - a).hypot().ceil().max(1.0) as i64;
    for i in 0..=steps {
        let p = a.lerp(b, i as f64 / steps as f64);
        for dx in 0..w {
            for dy in 0..w {
                blend(img, p.x as i64 + dx, p.y as i64 + dy, c);
            }
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, r: hayro::kurbo::Rect, c: [u8; 4], w: i64) {
    let (a, b, cc, d) = (Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1));
    for (p, q) in [(a, b), (b, cc), (cc, d), (d, a)] {
        line(img, p, q, c, w);
    }
}

/// A block number in a 3x5 pixel font, scaled 3x, white on orange.
fn label(img: &mut RgbaImage, x: i64, y: i64, n: usize) {
    const DIGITS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7], [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7], [7, 4, 7, 5, 7], [7, 1, 1, 1, 1], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7],
    ];
    let s = n.to_string();
    let w = s.len() as i64 * 12 + 4;
    for yy in 0..19 {
        for xx in 0..w {
            blend(img, x + xx, y.max(0) + yy, [255, 130, 0, 235]);
        }
    }
    let y = y.max(0);
    for (k, ch) in s.bytes().enumerate() {
        let glyph = DIGITS[(ch - b'0') as usize];
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3 {
                if bits & (4 >> col) != 0 {
                    for dy in 0..3 {
                        for dx in 0..3 {
                            let px = x + 3 + k as i64 * 12 + col * 3 + dx;
                            let py = y + 2 + row as i64 * 3 + dy;
                            if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() {
                                img.put_pixel(px as u32, py as u32, Rgba([255, 255, 255, 255]));
                            }
                        }
                    }
                }
            }
        }
    }
}
