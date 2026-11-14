//! Panning: a drag that moves the view along with the pointer (see the glossary), and the
//! document's drag handler that picks a pan or a select drag.

use rune::{Drag, Phase, PointerButton, Tx};

use crate::state::State;
use crate::tool::Tool;

impl State {
    /// A drag on the document: a middle-button drag or one with the Hand tool pans, any other
    /// selects. The gesture takes its tool at the press and keeps it until the release, so
    /// Space pressed or released mid-drag only affects the next drag.
    pub(crate) fn on_doc_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        if d.phase == Phase::Down {
            self.pan_from = None;
            if self.current_tool() == Tool::Hand || tx.button() == PointerButton::Middle {
                self.start_pan();
            }
        }
        if self.panning() { self.pan(d, tx) } else { self.on_drag(d, tx) }
    }

    /// Makes the drag now starting a pan, from the current scroll offset.
    pub(crate) fn start_pan(&mut self) {
        self.pan_from = Some(self.scroll.get());
    }

    /// A pan is under way (the closed-hand cursor shows).
    pub(crate) fn panning(&self) -> bool {
        self.pan_from.is_some()
    }

    /// Moves the view by the pointer's travel since the press, clamped to the document's edges.
    /// Never touches the selection.
    pub(crate) fn pan(&mut self, d: &Drag, tx: &mut Tx) {
        let (Some([sx, sy]), Some(lay)) = (self.pan_from, self.layout()) else { return };
        if d.phase == Phase::Up {
            self.pan_from = None;
            return;
        }
        let max = [(lay.size[0] - self.viewport[0]).max(0.0), (lay.size[1] - self.viewport[1]).max(0.0)];
        let (x, y) = ((sx - d.dx).clamp(0.0, max[0]), (sy - d.dy).clamp(0.0, max[1]));
        tx.scroll_to_instant("viewport", x, y);
        self.scroll.set([x, y]);
    }
}
