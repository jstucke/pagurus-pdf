//! The annotations that react to the pointer (see the glossary): links, comments and the
//! visible spots of checked signatures and empty signature fields. Which one is under a document
//! point, and the gesture a press on one starts, with either tool.
//!
//! Each such annotation has elements over its page (for presses, its tooltip and assistive tech),
//! whose drags come here in doc points. Which annotation a press is on is the hit test's call,
//! not the element's: where annotations overlap, the one the page draws last (latest in its
//! annotation order) takes it, and a press on an element but off its annotation (the corner of a
//! quad at an angle) is the page's. A signature field's spot the page doesn't list (only its field
//! names the page) is under every other annotation.
//!
//! A press on an annotation waits: released before it moves past Rune's drag threshold, it's a
//! click on the annotation (a link is followed, a comment's card opens, a signature's row in the
//! sidebar expands, signing in an empty field starts) and leaves the selection alone; moved
//! further, it becomes the tool's drag (it selects or pans) from where it was pressed. Middle
//! drags pan at once, as anywhere on the page. In placing mode (see `placing`) only empty signature
//! fields react, and a drag from one draws the signature's box.

use rune::drag_out::DRAG_THRESHOLD;
use rune::{Drag, Phase, PointerButton, Tx};

use crate::comments::CommentId;
use crate::links::LinkId;
use crate::signature_list::RowId;
use crate::signature_spots::SpotId;
use crate::state::State;

/// An annotation of the open document that reacts to the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnnotationId {
    Link(LinkId),
    Comment(CommentId),
    SignatureField(SpotId),
}

/// Where a pointer gesture that started on an annotation's element has got to. `element` is the
/// annotation whose element takes the gesture's events, and so has to stay built until it ends;
/// the annotation pressed on (`on`) can be another, on top of it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum AnnotationGesture {
    /// Pressed with the primary button on annotation `on`, and not moved past the drag threshold
    /// yet; `down` is the press, in doc points.
    Pressed { element: AnnotationId, on: AnnotationId, down: Drag },
    /// The tool's drag (or a middle-button pan), started on an annotation.
    Dragging { element: AnnotationId },
    /// Released over the element, which Rune presses next: that press does nothing, as the
    /// release already did what it would.
    Released,
}

impl AnnotationId {
    /// The page it's on.
    pub(crate) fn page(self) -> usize {
        match self {
            AnnotationId::Link(id) => id.page,
            AnnotationId::Comment(id) => id.page,
            AnnotationId::SignatureField(id) => id.page,
        }
    }

    /// Is it an empty signature field's spot?
    fn is_empty_field(self) -> bool {
        matches!(self, AnnotationId::SignatureField(SpotId { row: RowId::EmptyField(_), .. }))
    }
}

impl AnnotationGesture {
    /// The annotation whose element takes the events of a press or drag under way.
    pub(crate) fn element(self) -> Option<AnnotationId> {
        match self {
            AnnotationGesture::Pressed { element, .. } | AnnotationGesture::Dragging { element } => Some(element),
            AnnotationGesture::Released => None,
        }
    }
}

impl State {
    /// Does annotation `id` react to the pointer now? In placing mode (see `placing`) only empty
    /// signature fields do.
    pub(crate) fn reacts(&self, id: AnnotationId) -> bool {
        !self.is_placing() || id.is_empty_field()
    }

    /// The annotation that reacts under doc point (x, y), if any: of several, the one latest in the page's
    /// annotation order, which the page draws on top. A drawing is under it near its stroke (see
    /// [`State::stroke_tolerance`]), and inside only if it's filled.
    pub(crate) fn annotation_at(&self, x: f32, y: f32) -> Option<AnnotationId> {
        let (page, p) = self.hit(x, y)?;
        let slot = self.doc.as_ref()?.pages.get(page)?;
        let links = slot.links.iter().enumerate().filter(|(_, l)| l.contains(p));
        let links = links.map(|(index, l)| (Some(l.order), AnnotationId::Link(LinkId { page, index })));
        let tolerance = self.stroke_tolerance();
        let comments = slot.comments.iter().filter(|c| c.contains(p, tolerance));
        let comments = comments.map(|c| (Some(c.order), AnnotationId::Comment(CommentId { page, order: c.order })));
        let spots = self.per_doc.signature_list.spots_on(page).into_iter().filter(|spot| spot.rect.contains(p));
        let spots = spots.map(|spot| (spot.order, AnnotationId::SignatureField(spot.id)));
        links
            .chain(comments)
            .chain(spots)
            .filter(|(_, id)| self.reacts(*id))
            .max_by_key(|(order, _)| *order)
            .map(|(_, id)| id)
    }

    /// Does a click on annotation `id` do anything? If not it isn't shown as one to click, and
    /// the page takes the click.
    pub(crate) fn takes_clicks(&self, id: AnnotationId) -> bool {
        match id {
            AnnotationId::Link(_) | AnnotationId::Comment(_) => true,
            AnnotationId::SignatureField(spot) => self.spot_takes_clicks(spot),
        }
    }

    /// A drag on an element of annotation `element`, in doc points; `inside` when the pointer is
    /// over that element.
    pub(crate) fn on_annotation_drag(&mut self, element: AnnotationId, d: &mut Drag, inside: bool, tx: &mut Tx) {
        match (d.phase, self.per_doc.annotation_gesture) {
            (Phase::Down, _) => {
                let Some(on) = self.annotation_at(d.x, d.y).filter(|&on| self.takes_clicks(on)) else {
                    // On the element but off any annotation, or on one a click does nothing on:
                    // the page's click or drag.
                    self.per_doc.annotation_gesture = None;
                    return self.on_doc_drag(d, tx);
                };
                if tx.button() == PointerButton::Primary {
                    self.per_doc.annotation_gesture = Some(AnnotationGesture::Pressed { element, on, down: *d });
                    return;
                }
                self.per_doc.annotation_gesture = Some(AnnotationGesture::Dragging { element });
            }
            (Phase::Move, Some(AnnotationGesture::Pressed { mut down, .. })) => {
                if d.dx.hypot(d.dy) < DRAG_THRESHOLD {
                    return;
                }
                // Moved on: the tool's drag, from the press.
                self.per_doc.annotation_gesture = Some(AnnotationGesture::Dragging { element });
                self.on_doc_drag(&mut down, tx);
            }
            (Phase::Up, gesture) => {
                // Rune presses the element after a release over it, but not after a cancel.
                let released = inside && !d.cancelled();
                self.note_canceled_drag(d);
                self.per_doc.annotation_gesture = released.then_some(AnnotationGesture::Released);
                if let Some(AnnotationGesture::Pressed { on, .. }) = gesture {
                    if released {
                        self.activate(on, !tx.mods().primary(), tx);
                    }
                    return;
                }
            }
            (Phase::Move, _) => {}
        }
        self.on_doc_drag(d, tx);
    }

    /// Drops a [`AnnotationGesture::Released`] left after a frame's presses: Rune presses no
    /// element after a drag, and assistive technology's next press would be taken for that one.
    pub(crate) fn clear_released_annotation_gesture(&mut self) {
        if matches!(self.per_doc.annotation_gesture, Some(AnnotationGesture::Released)) {
            self.per_doc.annotation_gesture = None;
        }
    }

    /// A press on an element of annotation `id`: from assistive tech, which activates it as a
    /// plain click does (a web address asks), or right after a pointer release, which
    /// [`State::on_annotation_drag`] has handled.
    pub(crate) fn press_annotation(&mut self, id: AnnotationId, tx: &mut Tx) {
        if let Some(AnnotationGesture::Released) = self.per_doc.annotation_gesture.take() {
            return;
        }
        self.activate(id, true, tx);
    }

    /// Does what a click on annotation `id` does. `ask` is false for a Ctrl+click, which opens a
    /// link's web address without asking first.
    fn activate(&mut self, id: AnnotationId, ask: bool, tx: &mut Tx) {
        match id {
            AnnotationId::Link(link) => self.follow_link(link, ask, tx),
            AnnotationId::Comment(comment) => self.open_card(comment, tx),
            AnnotationId::SignatureField(spot) => self.click_spot(spot, tx),
        }
    }
}
