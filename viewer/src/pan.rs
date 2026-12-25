//! Panning: a drag that moves the view along with the pointer (see the glossary), and the
//! document's drag handler that picks a pan, a select drag or, in placing mode, a place for the
//! signature (see `placing`).

use rune::{Drag, Phase, PointerButton, Tx};

use crate::selection::DragMode;
use crate::state::State;

impl State {
    /// A drag on the document: a middle-button drag or one with the Hand tool pans, any other
    /// selects; in placing mode, only the middle button and Space pan, and any other drag chooses
    /// a place for the signature (see `placing`). The gesture takes its tool at the press and keeps
    /// it until the release, so Space pressed or released mid-drag only affects the next drag.
    pub(crate) fn on_doc_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        self.note_canceled_drag(d);
        if d.phase == Phase::Down {
            // A press on the document closes the comment card (one on the card stays there).
            self.commit_and_close_card(tx);
            self.per_doc.pan_from = None;
            self.per_doc.drag = DragMode::None;
            if self.hand_drags() || tx.button() == PointerButton::Middle {
                self.start_pan();
            }
        }
        if self.panning() {
            self.pan(d, tx);
        } else if self.per_doc.drag != DragMode::None || (d.phase == Phase::Down && !self.is_placing()) {
            self.on_drag(d, tx);
        } else if self.is_placing() {
            self.place_drag(d, tx);
        }
    }

    /// Makes the drag now starting a pan, from the current scroll offset.
    fn start_pan(&mut self) {
        self.per_doc.pan_from = Some(self.scroll.get());
    }

    /// A pan is under way (the closed-hand cursor shows).
    pub(crate) fn panning(&self) -> bool {
        self.per_doc.pan_from.is_some()
    }

    /// Moves the view by the pointer's travel since the press, clamped to the document's edges.
    /// Never touches the selection.
    fn pan(&mut self, d: &Drag, tx: &mut Tx) {
        let Some([sx, sy]) = self.per_doc.pan_from else { return };
        if d.phase == Phase::Up {
            self.per_doc.pan_from = None;
            return;
        }
        let max = self.max_scroll();
        let (x, y) = ((sx - d.dx).clamp(0.0, max[0]), (sy - d.dy).clamp(0.0, max[1]));
        self.jump_to(x, y, tx);
    }
}
