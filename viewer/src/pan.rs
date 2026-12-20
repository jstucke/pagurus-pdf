//! Panning: a drag that moves the view along with the pointer (see the glossary), and the
//! document's drag handler that picks a pan or a select drag.

use rune::{Drag, Phase, PointerButton, Tx};

use crate::selection::DragMode;
use crate::state::State;
use crate::tool::Tool;

impl State {
    /// A drag on the document: a middle-button drag or one with the Hand tool pans, any other
    /// selects; in placing mode, only the middle button and Space pan, and any other drag chooses
    /// a place for the signature (see `placing`). The gesture takes its tool at the press and keeps
    /// it until the release, so Space pressed or released mid-drag only affects the next drag.
    pub(crate) fn on_doc_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        self.leave_placing_if_cancelled(d);
        if d.phase == Phase::Down {
            // A press on the document closes the comment card (one on the card stays there).
            self.commit_and_close_card(tx);
            self.pan_from = None;
            self.drag = DragMode::None;
            let hand = if self.is_placing() { self.space_held } else { self.current_tool() == Tool::Hand };
            if hand || tx.button() == PointerButton::Middle {
                self.start_pan();
            }
        }
        if self.panning() {
            self.pan(d, tx);
        } else if self.drag != DragMode::None || (d.phase == Phase::Down && !self.is_placing()) {
            self.on_drag(d, tx);
        } else if self.is_placing() {
            self.place_drag(d, tx);
        }
    }

    /// Makes the drag now starting a pan, from the current scroll offset.
    fn start_pan(&mut self) {
        self.pan_from = Some(self.scroll.get());
    }

    /// A pan is under way (the closed-hand cursor shows).
    pub(crate) fn panning(&self) -> bool {
        self.pan_from.is_some()
    }

    /// Moves the view by the pointer's travel since the press, clamped to the document's edges.
    /// Never touches the selection.
    fn pan(&mut self, d: &Drag, tx: &mut Tx) {
        let Some([sx, sy]) = self.pan_from else { return };
        if d.phase == Phase::Up {
            self.pan_from = None;
            return;
        }
        let max = self.max_scroll();
        let (x, y) = ((sx - d.dx).clamp(0.0, max[0]), (sy - d.dy).clamp(0.0, max[1]));
        self.jump_to(x, y, tx);
    }
}
