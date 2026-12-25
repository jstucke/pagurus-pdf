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
fn is_space(e: &KeyEvent) -> bool {
    matches!(&e.key, Key::Text(t) if t == " ")
}

impl State {
    /// The tool a drag uses now, but in placing mode (see [`State::hand_drags`]): the Hand tool
    /// while Space is held, else the chosen one.
    pub(crate) fn current_tool(&self) -> Tool {
        if self.space_held { Tool::Hand } else { self.tool }
    }

    /// Does a drag with the primary button pan now? With the Hand tool; in placing mode (see
    /// `placing`), which takes the chosen tool's drags, only while Space is held.
    pub(crate) fn hand_drags(&self) -> bool {
        if self.is_placing() { self.space_held } else { self.current_tool() == Tool::Hand }
    }

    /// The tool of the drag under way, which it took at its press and keeps until its release;
    /// with no drag under way, the current tool.
    pub(crate) fn gesture_tool(&self) -> Tool {
        if self.panning() {
            Tool::Hand
        } else if self.per_doc.drag != DragMode::None {
            Tool::Select
        } else {
            self.current_tool()
        }
    }

    /// A key press: plain Space, with no modifier, holds the Hand tool until its release (repeats
    /// keep the hold); it never scrolls. With a modifier (Ctrl+Space switches input methods) it's
    /// left alone. True when handled.
    pub(crate) fn space_down(&mut self, e: &KeyEvent) -> bool {
        if !is_space(e) || e.mods != Mods::default() {
            return false;
        }
        self.space_held = true;
        true
    }

    /// A key release, heard on the window's root: releasing Space ends the hold, whatever
    /// modifiers are down by then.
    pub(crate) fn space_up(&mut self, e: &KeyEvent) -> bool {
        if !is_space(e) || !self.space_held {
            return false;
        }
        self.space_held = false;
        true
    }

    /// The window gained or lost focus. Space's release goes to another window then, so losing
    /// focus ends the hold. A drag under way gets its release from Rune.
    pub(crate) fn window_focus(&mut self, focused: bool) {
        self.space_held &= focused;
        if !focused {
            self.placing_survives_window_switch();
        }
    }
}
