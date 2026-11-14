//! Tools: what a drag on a page does (see the glossary).

use rune::{Key, KeyEvent, Mods};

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

impl State {
    /// The tool a drag uses now: the Hand tool while Space is held, else the chosen one.
    pub(crate) fn current_tool(&self) -> Tool {
        if self.space_held { Tool::Hand } else { self.tool }
    }
}
