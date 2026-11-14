//! Tools: what a drag on a page does (see the glossary).

use rune::{Key, KeyEvent, Mods};

use crate::selection::DragMode;
use crate::state::State;

/// The Hand tool pans; the Select tool selects text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    Hand,
    #[default]
    Select,
}

impl Tool {
    /// The tool a key chooses: plain H or V, with no modifier.
    pub(crate) fn for_key(e: &KeyEvent) -> Option<Tool> {
        let Key::Text(t) = &e.key else { return None };
        if e.mods != Mods::default() {
            return None;
        }
        match t.as_str() {
            "h" => Some(Tool::Hand),
            "v" => Some(Tool::Select),
            _ => None,
        }
    }
}

/// Space, the key that makes the Hand tool current while it's held.
pub(crate) fn is_space(e: &KeyEvent) -> bool {
    matches!(&e.key, Key::Text(t) if t == " ")
}

impl State {
    /// The tool a drag uses now: the Hand tool while Space is held, else the chosen one.
    pub(crate) fn current_tool(&self) -> Tool {
        if self.space_held { Tool::Hand } else { self.tool }
    }

    /// The tool of the drag under way, which it took at its press and keeps until its release;
    /// with no drag under way, the current tool.
    pub(crate) fn gesture_tool(&self) -> Tool {
        if self.panning() {
            Tool::Hand
        } else if self.drag != DragMode::None {
            Tool::Select
        } else {
            self.current_tool()
        }
    }

    /// A key release, heard on the window's root: releasing Space ends the hold.
    pub(crate) fn on_key_up(&mut self, e: &KeyEvent) -> bool {
        if !is_space(e) || !self.space_held {
            return false;
        }
        self.space_held = false;
        true
    }
}
