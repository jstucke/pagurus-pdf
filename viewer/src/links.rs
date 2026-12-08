//! Links (see the glossary): where they lead, and the "Open link?" dialog. A click on one
//! follows it, with either tool, while a drag that starts on one is still the tool's drag (see
//! `annotations`, which also finds the link under the pointer).
//!
//! A link to a web address asks first, in the "Open link?" dialog; Ctrl+click opens it at once.

use rune::Tx;

use pdfcore::{Action, Link, WebAddress};

use crate::overlays::Modal;
use crate::state::State;

/// A link of the open document: its page, and its index among that page's links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LinkId {
    pub(crate) page: usize,
    pub(crate) index: usize,
}

impl State {
    /// Link `id`, if the open document has it (and its page's links are read).
    pub(crate) fn link(&self, id: LinkId) -> Option<&Link> {
        self.doc.as_ref()?.pages.get(id.page)?.links.get(id.index)
    }

    /// Does what link `id` does, closing the comment card. A web address asks first, unless
    /// `ask` is false (a Ctrl+click).
    pub(crate) fn follow_link(&mut self, id: LinkId, ask: bool, tx: &mut Tx) {
        let Some(action) = self.link(id).map(|link| link.action.clone()) else { return };
        self.commit_and_close_card(tx);
        match action {
            Action::Jump(dest) => self.jump(dest, tx),
            Action::Open(address) => self.ask_or_open(address, ask),
        }
    }

    /// Asks about `address` in the "Open link?" dialog, or opens it at once if `ask` is false.
    pub(crate) fn ask_or_open(&mut self, address: WebAddress, ask: bool) {
        if ask {
            self.overlays.show(Modal::Link(address));
        } else {
            self.open_address(&address);
        }
    }

    /// The "Open link?" dialog's Open: opens the address it asked about.
    pub(crate) fn open_asked_link(&mut self) {
        if let Some(address) = self.overlays.close_link() {
            self.open_address(&address);
        }
    }

    /// The "Open link?" dialog's Cancel (or Esc, or a click outside it).
    pub(crate) fn cancel_asked_link(&mut self) {
        self.overlays.close_link();
    }
}
