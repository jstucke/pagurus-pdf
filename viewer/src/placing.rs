//! "Sign…" in the toolbar, and placing mode (see the glossary), in which the reader chooses
//! where the signature goes: a dragged box for a visible signature, an empty signature field to
//! click, or a click anywhere else on a page to sign without a visible one.
//!
//! Placing mode lies on top of the tool, which stays chosen: only what a press on the pages does
//! changes (see [`State::on_doc_drag`]). Links, comments and signatures take no clicks or drags
//! meanwhile, only empty signature fields do (see `annotations`); scrolling, zooming and panning
//! with Space or the middle button work as ever. A bar under the toolbar says what to do. Esc
//! leaves it before it does anything else (but close a menu or dialog over it), also during a
//! drag on the pages; "Sign…" again leaves it too.
//!
//! A document that allows signing only its empty signature fields takes nothing but a click on
//! one, and the bar says so; "Sign…" opens the Signatures tab instead where none shows on a page.
//!
//! The box is the two corners' rectangle on the page it started on, as the reader sees the page,
//! at least [`MIN_BOX`] big. It shows while it's dragged, as it would be on release.

use std::time::Duration;

use pdfcore::{Point, Rect, SignaturePlace};
use rune::drag_out::DRAG_THRESHOLD;
use rune::{Drag, Key, KeyEvent, Phase, Tx};

use crate::read_only::{Action, ONLY_EMPTY_FIELDS_SIGN};
use crate::signature_list::RowId;
use crate::state::State;

/// The least width and height of a visible signature's box, in page points.
const MIN_BOX: [f64; 2] = [72.0, 24.0];

/// What the hint bar says where a signature can go anywhere.
const HINT: &str = "Drag a box for your signature, click an empty signature field, or click anywhere to sign without \
                    a visible one · Esc cancels";

/// How often a held box's drag comes again.
const REPEAT: Duration = Duration::from_millis(16);

/// Placing mode.
#[derive(Default)]
pub(crate) struct Placing {
    /// The press under way that chooses a place on a page; None without one, or with one that
    /// chooses nothing (beside the pages, or anywhere where only empty fields can be signed).
    press: Option<Press>,
    /// The last drag on the pages was canceled, maybe by an Esc still held.
    canceled: bool,
}

/// A press on a page, and the drag it may become.
#[derive(Clone, Copy, Debug)]
struct Press {
    /// The document as it was pressed on ([`crate::state::Doc::id`]): an edit drops the press.
    doc: u64,
    page: usize,
    /// Where it was pressed and where the pointer is, in page points.
    from: Point,
    to: Point,
    /// It moved past the drag threshold: it draws a box.
    dragged: bool,
}

/// The box between corners `from` and `to` on a page of size `size`, kept on the page and at
/// least [`MIN_BOX`] big: a smaller one grows the way it was dragged, or back from the page's
/// edge.
fn page_box(from: Point, to: Point, size: [f32; 2]) -> Rect {
    let span = |from: f64, to: f64, page: f64, min: f64| {
        let (from, to) = (from.clamp(0.0, page), to.clamp(0.0, page));
        let length = (to - from).abs().max(min.min(page));
        let start = if to < from { from - length } else { from }.clamp(0.0, page - length);
        (start, start + length)
    };
    let (x0, x1) = span(from.x, to.x, f64::from(size[0]), MIN_BOX[0]);
    let (y0, y1) = span(from.y, to.y, f64::from(size[1]), MIN_BOX[1]);
    Rect::new(x0, y0, x1, y1)
}

impl State {
    /// Is placing mode on?
    pub(crate) fn is_placing(&self) -> bool {
        self.placing.is_some()
    }

    /// What the hint bar says; None while placing mode is off.
    pub(crate) fn placing_hint(&self) -> Option<String> {
        self.placing.as_ref()?;
        Some(if self.can_sign_in_new_field() {
            HINT.to_string()
        } else {
            format!("{ONLY_EMPTY_FIELDS_SIGN}: click one · Esc cancels")
        })
    }

    /// Why "Sign…" can't sign the open document anywhere; None if it can (or without a
    /// document). Where only empty signature fields can be signed, that's the reason if it has
    /// none.
    pub(crate) fn sign_blocked(&self) -> Option<&'static str> {
        let new_field = self.doc.as_ref()?.block_reason(Action::SignInNewField)?;
        let in_a_field = self.field_signing_blocked().is_none() && !self.signature_list.empty_fields().is_empty();
        (!in_a_field).then_some(new_field)
    }

    /// Can the open document be signed in a new field, so anywhere on its pages?
    fn can_sign_in_new_field(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.block_reason(Action::SignInNewField).is_none())
    }

    /// Is there a place to choose on the pages: anywhere on them, or an empty signature field
    /// with a spot?
    fn has_place_on_pages(&self) -> bool {
        let fields = self.signature_list.empty_fields();
        self.can_sign_in_new_field()
            || (self.doc.is_some()
                && self.field_signing_blocked().is_none()
                && fields.iter().any(|f| f.spot.page.is_some() && f.spot.rect.is_some()))
    }

    /// "Sign…" in the toolbar or the More menu: turns on placing mode, or off if it's on. Where
    /// only empty signature fields can be signed and none shows on a page, opens the Signatures
    /// tab at the first of them instead.
    pub(crate) fn press_sign(&mut self, tx: &mut Tx) {
        if self.doc.is_none() || self.sign_blocked().is_some() {
            return;
        }
        if self.placing.take().is_some() {
            return;
        }
        self.commit_and_close_card(tx);
        if self.has_place_on_pages() {
            self.placing = Some(Placing::default());
            // The keys go to the pages, from a list in the sidebar, say: Space pans.
            tx.blur();
        } else {
            self.open_signatures(tx);
            self.choose_signature_row(RowId::EmptyField(0), tx);
        }
    }

    /// Starts signing at `place`, which ends placing mode. Until the Sign dialog is there, this
    /// only notes where the signature would go.
    pub(crate) fn sign_at(&mut self, place: SignaturePlace) {
        self.placing = None;
        self.signing = Some(place);
    }

    /// A key, before whatever has the focus gets it: Esc leaves placing mode, unless a menu or
    /// dialog over it takes it, and its repeats, if it's held, do nothing more. True if that
    /// used it.
    pub(crate) fn placing_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if e.key == Key::Escape && tx.key_repeat() && self.placing_escaped {
            return true;
        }
        let leaves = e.key == Key::Escape && !self.dialog_open() && !self.overlays.has_menu() && self.is_placing();
        if leaves {
            self.placing = None;
        }
        self.placing_escaped = leaves;
        leaves
    }

    /// Notes that `d`, a drag on the pages, was canceled, if it was, and drops its box. Esc may
    /// have done it, which Rune gives to nothing else: [`State::placing_key_up`] tells.
    pub(crate) fn note_canceled_drag(&mut self, d: &Drag) {
        if let Some(placing) = self.placing.as_mut().filter(|_| d.cancelled()) {
            *placing = Placing { press: None, canceled: true };
        }
    }

    /// A key release: that of the Esc that canceled a drag on the pages leaves placing mode. True
    /// if it did.
    pub(crate) fn placing_key_up(&mut self, e: &KeyEvent) -> bool {
        e.key == Key::Escape && self.placing.take_if(|p| p.canceled).is_some()
    }

    /// The window lost the focus: that canceled the drag, not Esc.
    pub(crate) fn placing_survives_window_switch(&mut self) {
        if let Some(placing) = &mut self.placing {
            placing.canceled = false;
        }
    }

    /// From `poll`: ends placing mode once an edit leaves no place to choose on the pages. While
    /// a dialog or menu shows, which cancels a drag as it opens, the next Esc released is its
    /// own. True when the view must re-run.
    pub(crate) fn poll_placing(&mut self) -> bool {
        let over = self.dialog_open() || self.overlays.has_menu();
        let Some(placing) = &mut self.placing else { return false };
        placing.canceled &= !over;
        if self.has_place_on_pages() {
            return false;
        }
        self.placing = None;
        true
    }

    /// Does a press at doc point (x, y) choose a place: is placing mode on and allows a new
    /// field, and is there a page under the point?
    pub(crate) fn places_at(&self, x: f32, y: f32) -> bool {
        self.is_placing() && self.can_sign_in_new_field() && self.page_under(x, y).is_some()
    }

    /// Is a press under way that chooses a place on a page?
    pub(crate) fn presses_place(&self) -> bool {
        self.placing.as_ref().is_some_and(|p| p.press.is_some())
    }

    /// The page and the box being dragged on it, in page points.
    pub(crate) fn dragged_box(&self) -> Option<(usize, Rect)> {
        let press = self.placing.as_ref()?.press.filter(|p| p.dragged)?;
        Some((press.page, page_box(press.from, press.to, self.page_size(press.page))))
    }

    /// A drag on the document in placing mode (a pan apart): its press chooses the page, its
    /// release the place, with a box if it moved past the drag threshold between. The box's
    /// moves come again as long as it's held, so that it follows the pages as they scroll, zoom
    /// or make room under the resting pointer.
    pub(crate) fn place_drag(&mut self, d: &Drag, tx: &mut Tx) {
        if d.phase == Phase::Down {
            let on = self.page_under(d.x, d.y).filter(|_| self.can_sign_in_new_field());
            let press = on.zip(self.doc.as_ref());
            let press = press.map(|((page, at), doc)| Press { doc: doc.id, page, from: at, to: at, dragged: false });
            self.placing = Some(Placing { press, canceled: false });
            return;
        }
        let Some(before) = self.placing.as_mut().and_then(|p| p.press.take()) else { return };
        // A key can change the document or turn the page during a drag: that drops it.
        let Some(lay) = self.layout().filter(|lay| lay.shown.contains(&before.page)) else { return };
        if self.doc.as_ref().is_none_or(|doc| doc.id != before.doc) {
            return;
        }
        let press = Press {
            to: lay.page_point(before.page, [d.x, d.y], self.zoom),
            dragged: before.dragged || d.dx.hypot(d.dy) >= DRAG_THRESHOLD,
            ..before
        };
        if d.phase == Phase::Up {
            return self.sign_at(if press.dragged {
                let rect = page_box(press.from, press.to, self.page_size(press.page));
                SignaturePlace::Visible { page: press.page, rect }
            } else {
                SignaturePlace::Invisible { page: press.page }
            });
        }
        self.placing = Some(Placing { press: Some(press), canceled: false });
        if press.dragged {
            if tx.drag_repeat() && press.to == before.to {
                tx.live_only();
            }
            tx.drag_repeat_after(REPEAT);
            // As far as the page goes.
            let [x, y, w, h] = lay.rects[press.page];
            self.scroll_towards(d.x.clamp(x, x + w), d.y.clamp(y, y + h), tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_on_a_page_smaller_than_the_least_one_is_the_page() {
        let page = [50.0, 20.0];
        assert_eq!(page_box(Point::new(10.0, 10.0), Point::new(12.0, 8.0), page), Rect::new(0.0, 0.0, 50.0, 20.0));
    }
}
