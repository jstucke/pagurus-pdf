//! Background work for the open document: which pages to render and extract, which thumbnails
//! to render (after the pages, while the sidebar shows them), in what order, and which far-away
//! images and text layers to release.

use rune::Pixels;

use crate::pages::thumb_scale;
use crate::state::State;
use crate::worker::{Job, Kind};

/// Pages this far beyond the visible ones are rendered ahead; twice as far, released.
pub(crate) const AHEAD: usize = 2;
/// How long the zoom must hold still before pages re-render at the new resolution.
pub(crate) const SETTLE: f64 = 0.25;

impl State {
    /// Store text layers (and links and comments) the workers finished. True when the view must re-run.
    pub(crate) fn apply_texts(&mut self) -> bool {
        let Some(w) = &self.workers else { return false };
        let mut changed = false;
        for done in w.take_texts() {
            if let Some(doc) = self.doc.as_mut().filter(|d| d.id == done.doc) {
                let slot = &mut doc.pages[done.page];
                slot.text_failed = done.text.is_none();
                slot.text = done.text;
                changed |= self.per_doc.sel.is_some() || !done.links.is_empty() || !done.comments.is_empty();
                slot.links = done.links;
                slot.comments = done.comments;
            }
        }
        changed
    }

    /// Ask the workers for what the visible pages need, nearest first, and release images far
    /// from view. True when the view must re-run (an image was released).
    pub(crate) fn schedule(&mut self) -> bool {
        // No pages show (`State::no_pages`): nothing to render or read.
        if self.no_pages() {
            return false;
        }
        let Some((first, last)) = self.visible() else { return false };
        let waiting = self.per_doc.copy_pending || self.per_doc.mark_pending.is_some();
        let copying = if waiting { self.missing_text() } else { Vec::new() };
        let settled = self.now - self.zoom_at >= SETTLE;
        let device = self.scale.get().max(1.0);
        let zoom = self.zoom;
        let thumbs = self.pages_shown().then(|| self.thumbs_in_view.clone());
        let Some(doc) = self.doc.as_mut() else { return false };
        let n = doc.pages.len();

        // Visible pages first, then the ones just past either end.
        let mut order: Vec<usize> = (first..=last).collect();
        for k in 1..=AHEAD {
            order.extend(last.checked_add(k).filter(|&p| p < n));
            order.extend(first.checked_sub(k));
        }
        let mut jobs = Vec::new();
        let mut sig = Vec::new();
        for &i in &order {
            let slot = &doc.pages[i];
            if slot.text.is_none() && !slot.text_failed {
                jobs.push(Job::Text { page: i });
                sig.push((i, Kind::Text, 0));
            }
        }
        // A pending copy's pages come after what's on screen.
        for &i in copying.iter().filter(|i| !order.contains(i)) {
            jobs.push(Job::Text { page: i });
            sig.push((i, Kind::Text, 0));
        }
        for &i in &order {
            let slot = &doc.pages[i];
            let want = (zoom * device).min(pdfcore::MAX_RENDER_SIDE as f32 / slot.size[0].max(slot.size[1]));
            let have = slot.rendered_scale();
            if have == 0.0 || (settled && (have - want).abs() / want > 0.15) {
                jobs.push(Job::Render { page: i, scale: want, pixels: slot.pixels.clone() });
                sig.push((i, Kind::Render, (want * 100.0) as u32));
            }
        }
        // Thumbnails come after every page, so they never hold up reading.
        if let Some(thumbs) = &thumbs {
            for i in thumbs.wanted(n) {
                let slot = &doc.pages[i];
                // Measured along the page's longer side, as the scale is fitted.
                let want = thumb_scale(slot.size) * device;
                let (w, h) = slot.thumb.size();
                let have = w.max(h) as f32 / slot.size[0].max(slot.size[1]).max(1.0);
                if have == 0.0 || (have - want).abs() / want > 0.15 {
                    jobs.push(Job::Thumb { page: i, scale: want, pixels: slot.thumb.clone() });
                    sig.push((i, Kind::Thumb, (want * 100.0) as u32));
                }
            }
        }
        if sig != self.per_doc.submitted {
            let skipped = self.workers.as_ref().map_or(0, |w| w.submit(jobs));
            // Jobs for pages still being worked on were left out: forget this submission, so the
            // next poll (woken when the running job finishes) submits them again.
            self.per_doc.submitted = if skipped > 0 { Vec::new() } else { sig };
        }

        // Release images and text layers well away from the viewport (text is kept while a
        // copy waits for it).
        let keep = first.saturating_sub(2 * AHEAD)..=(last + 2 * AHEAD);
        let mut released = false;
        for (i, slot) in doc.pages.iter_mut().enumerate() {
            if keep.contains(&i) {
                continue;
            }
            if slot.rendered_scale() > 0.0 {
                slot.pixels = Pixels::new();
                released = true;
            }
            if !waiting {
                slot.text = None;
            }
        }
        // And thumbnails well away from the grid's view, while it shows.
        if let Some(thumbs) = &thumbs {
            let keep = thumbs.kept();
            for (i, slot) in doc.pages.iter_mut().enumerate() {
                if keep.contains(&i) {
                    continue;
                }
                if slot.thumb.size().0 > 0 {
                    slot.thumb = Pixels::new();
                    released = true;
                }
            }
        }
        released
    }
}
