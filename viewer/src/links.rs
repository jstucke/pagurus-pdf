//! Links (see the glossary): a click on one follows it, with either tool, while a drag that
//! starts on one is still the tool's drag (it selects or pans); the pointing hand over them.
//!
//! Each link is an element over its page (for its tooltip and assistive tech), whose drags come
//! here in doc points. A press on a link waits: released before it moves past Rune's drag
//! threshold, it follows the link and leaves the selection alone; moved further, it becomes the
//! tool's drag from where it was pressed.
//!
//! A link to a web address asks first, in the "Open link?" dialog; Ctrl+click opens it at once.

use rune::drag_out::DRAG_THRESHOLD;
use rune::{Drag, Phase, PointerButton, Tx};

use pdfcore::{Action, Link, WebAddress};

use crate::state::State;

/// A link of the open document: its page, and its index among that page's links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LinkId {
    pub(crate) page: usize,
    pub(crate) index: usize,
}

/// Where a pointer gesture that started on a link has got to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LinkGesture {
    /// Pressed with the primary button and not moved past the drag threshold yet; `down` is the
    /// press, in doc points.
    Pressed { id: LinkId, down: Drag },
    /// The tool's drag (or a middle-button pan), started on link `id`.
    Dragging { id: LinkId },
    /// Released over the link's element, which Rune presses next: that press does nothing, as
    /// the release already did what it would.
    Released,
}

impl LinkGesture {
    /// The link a press or drag under way started on.
    pub(crate) fn link(self) -> Option<LinkId> {
        match self {
            LinkGesture::Pressed { id, .. } | LinkGesture::Dragging { id } => Some(id),
            LinkGesture::Released => None,
        }
    }
}

impl State {
    /// Link `id`, if the open document has it (and its page's links are read).
    pub(crate) fn link(&self, id: LinkId) -> Option<&Link> {
        self.doc.as_ref()?.pages.get(id.page)?.links.get(id.index)
    }

    /// The link under doc point (x, y), if any.
    pub(crate) fn link_at(&self, x: f32, y: f32) -> Option<LinkId> {
        let (page, p) = self.hit(x, y)?;
        let index = self.doc.as_ref()?.pages[page].links.iter().position(|l| l.contains(p))?;
        Some(LinkId { page, index })
    }

    /// Is doc point (x, y) on link `id`?
    fn on_link(&self, id: LinkId, x: f32, y: f32) -> bool {
        self.hit(x, y).is_some_and(|(page, p)| page == id.page && self.link(id).is_some_and(|l| l.contains(p)))
    }

    /// Where link `id`'s quad `quad` starts (its bounds' top-left) in the doc element, in doc
    /// points.
    pub(crate) fn link_origin(&self, id: LinkId, quad: usize) -> Option<[f32; 2]> {
        let area = self.link(id)?.quads.get(quad)?.bounds();
        let r = self.layout()?.rects[id.page];
        Some([r[0] + area.x0 as f32 * self.zoom, r[1] + area.y0 as f32 * self.zoom])
    }

    /// Does what link `id` does. A web address asks first, unless `ask` is false (a Ctrl+click).
    fn follow_link(&mut self, id: LinkId, ask: bool, tx: &mut Tx) {
        let Some(link) = self.link(id) else { return };
        match &link.action {
            Action::Jump(dest) => self.jump(*dest, tx),
            Action::Open(address) => self.ask_or_open(address.clone(), ask),
        }
    }

    /// Asks about `address` in the "Open link?" dialog, or opens it at once if `ask` is false.
    pub(crate) fn ask_or_open(&mut self, address: WebAddress, ask: bool) {
        if ask {
            self.asking_to_open = Some(address);
        } else {
            self.open_address(&address);
        }
    }

    /// The "Open link?" dialog's Open: opens the address it asked about.
    pub(crate) fn open_asked_link(&mut self) {
        if let Some(address) = self.asking_to_open.take() {
            self.open_address(&address);
        }
    }

    /// The "Open link?" dialog's Cancel (or Esc, or a click outside it).
    pub(crate) fn cancel_asked_link(&mut self) {
        self.asking_to_open = None;
    }

    /// A drag on link `id`, in doc points; `inside` when the pointer is over the link's element.
    pub(crate) fn on_link_drag(&mut self, id: LinkId, d: &mut Drag, inside: bool, tx: &mut Tx) {
        match (d.phase, self.link_gesture) {
            // On a quad's element but off the quad (one at an angle doesn't fill its bounds):
            // the page's drag.
            (Phase::Down, _) if !self.on_link(id, d.x, d.y) => self.link_gesture = None,
            (Phase::Down, _) => {
                // Middle drags pan at once, as anywhere on the page.
                if tx.button() == PointerButton::Primary {
                    self.link_gesture = Some(LinkGesture::Pressed { id, down: *d });
                    return;
                }
                self.link_gesture = Some(LinkGesture::Dragging { id });
            }
            (Phase::Move, Some(LinkGesture::Pressed { mut down, .. })) => {
                if d.dx.hypot(d.dy) < DRAG_THRESHOLD {
                    return;
                }
                // Moved on: the tool's drag, from the press.
                self.link_gesture = Some(LinkGesture::Dragging { id });
                self.on_doc_drag(&mut down, tx);
            }
            (Phase::Up, gesture) => {
                // Rune presses the element after a release over it, but not after a cancel.
                let released = inside && !d.cancelled();
                self.link_gesture = released.then_some(LinkGesture::Released);
                if let Some(LinkGesture::Pressed { .. }) = gesture {
                    if released {
                        self.follow_link(id, !tx.mods().primary(), tx);
                    }
                    return;
                }
            }
            (Phase::Move, _) => {}
        }
        self.on_doc_drag(d, tx);
    }

    /// A press on link `id`'s element: from assistive tech, which follows it as a plain click
    /// does (a web address asks), or right after a pointer release, which
    /// [`State::on_link_drag`] has handled.
    pub(crate) fn press_link(&mut self, id: LinkId, tx: &mut Tx) {
        if let Some(LinkGesture::Released) = self.link_gesture.take() {
            return;
        }
        self.follow_link(id, true, tx);
    }
}
