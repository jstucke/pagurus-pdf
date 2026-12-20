//! What shows over the window: at most one modal dialog ("Open link?", a save prompt,
//! "Attach files?", the password dialog, the Sign dialog) and the context menus. Showing a dialog closes the
//! menus and any other dialog, so dialogs never stack; nothing behind one takes keys or dropped
//! files meanwhile (see [`crate::state::State::dialog_open`], which counts a form script's
//! message too: see `form_effects`).

use pdfcore::WebAddress;
use rune::{PointerPress, TextEdit};

use crate::attach::AttachPrompt;
use crate::comments::CommentMenu;
use crate::marks::MarkMenu;
use crate::pages::ThumbMenu;
use crate::password::{PasswordPrompt, password_field};
use crate::save::SavePrompt;
use crate::sign::SignDialog;

/// A modal dialog.
pub(crate) enum Modal {
    /// "Open link?", asking about this web address (see `links`).
    Link(WebAddress),
    /// A save prompt: before overwriting, or about unsaved changes (see `save`).
    Save(SavePrompt),
    /// "Attach files?" (see `attach`).
    Attach(AttachPrompt),
    /// The password dialog (see `password`), with its field: closing the dialog wipes what was
    /// typed.
    Password { prompt: PasswordPrompt, text: Box<TextEdit> },
    /// The Sign dialog (see `sign`): closing it wipes the password typed and the key of the
    /// signing identity opened.
    Sign(Box<SignDialog>),
}

/// The dialog and the menus showing.
pub(crate) struct Overlays {
    modal: Option<Modal>,
    /// The context menu open on a thumbnail (see `pages`).
    pub(crate) thumb_menu: Option<ThumbMenu>,
    /// Where the context menu opened on the selected attached file's row (see
    /// `attached_files`).
    pub(crate) file_menu: Option<PointerPress>,
    /// Where the Mark menu is open (see `marks`).
    pub(crate) mark_menu: Option<MarkMenu>,
    /// Where a comment's menu is open (see `comments`).
    pub(crate) comment_menu: Option<CommentMenu>,
    /// Is the toolbar's More menu open (see `view::toolbar`)?
    pub(crate) more_menu: bool,
    /// Is the sidebar's dropdown open, the switcher where its tabs don't fit (see
    /// `view::sidebar`)?
    pub(crate) sidebar_menu: bool,
    /// What the password fields edit while their dialog is closed; never shown, and wiped each
    /// frame (see [`Overlays::forget_late_typing`]).
    spare: TextEdit,
}

impl Default for Overlays {
    fn default() -> Overlays {
        Overlays {
            modal: None,
            thumb_menu: None,
            file_menu: None,
            mark_menu: None,
            comment_menu: None,
            more_menu: false,
            sidebar_menu: false,
            spare: password_field(),
        }
    }
}

impl Overlays {
    /// The dialog showing.
    pub(crate) fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// Shows `modal` in place of any other dialog, closing the menus.
    pub(crate) fn show(&mut self, modal: Modal) {
        self.dismiss_menus();
        self.modal = Some(modal);
    }

    /// Shows the password dialog asking `prompt`, its field empty and focused (the dialog's
    /// autofocus doesn't move a focus already inside the one it replaces).
    pub(crate) fn show_password(&mut self, prompt: PasswordPrompt) {
        let mut text = password_field();
        text.focused = true;
        self.show(Modal::Password { prompt, text: Box::new(text) });
    }

    /// Is a dialog showing?
    pub(crate) fn has_modal(&self) -> bool {
        self.modal.is_some()
    }

    /// Is a menu open?
    pub(crate) fn has_menu(&self) -> bool {
        self.thumb_menu.is_some()
            || self.file_menu.is_some()
            || self.mark_menu.is_some()
            || self.comment_menu.is_some()
            || self.more_menu
            || self.sidebar_menu
    }

    /// Closes every menu.
    pub(crate) fn dismiss_menus(&mut self) {
        self.thumb_menu = None;
        self.file_menu = None;
        self.mark_menu = None;
        self.comment_menu = None;
        self.more_menu = false;
        self.sidebar_menu = false;
    }

    /// Closes every menu and the dialog.
    pub(crate) fn dismiss_all(&mut self) {
        self.dismiss_menus();
        self.modal = None;
    }

    /// Closes "Open link?", if it shows; returns the address it asked about.
    pub(crate) fn close_link(&mut self) -> Option<WebAddress> {
        match self.modal.take_if(|m| matches!(m, Modal::Link(_)))? {
            Modal::Link(address) => Some(address),
            _ => None,
        }
    }

    /// Closes the save prompt, if it shows; returns it.
    pub(crate) fn close_save(&mut self) -> Option<SavePrompt> {
        match self.modal.take_if(|m| matches!(m, Modal::Save(_)))? {
            Modal::Save(prompt) => Some(prompt),
            _ => None,
        }
    }

    /// Closes "Attach files?", if it shows; returns it.
    pub(crate) fn close_attach(&mut self) -> Option<AttachPrompt> {
        match self.modal.take_if(|m| matches!(m, Modal::Attach(_)))? {
            Modal::Attach(prompt) => Some(prompt),
            _ => None,
        }
    }

    /// Closes the password dialog, if it shows, wiping what was typed.
    pub(crate) fn close_password(&mut self) {
        self.modal.take_if(|m| matches!(m, Modal::Password { .. }));
    }

    /// The password dialog, if it shows, and its field.
    pub(crate) fn password(&self) -> Option<(&PasswordPrompt, &TextEdit)> {
        match &self.modal {
            Some(Modal::Password { prompt, text }) => Some((prompt, &**text)),
            _ => None,
        }
    }

    /// [`Overlays::password`], to change.
    pub(crate) fn password_mut(&mut self) -> Option<(&mut PasswordPrompt, &mut TextEdit)> {
        match &mut self.modal {
            Some(Modal::Password { prompt, text }) => Some((prompt, &mut **text)),
            _ => None,
        }
    }

    /// Closes the Sign dialog, if it shows; returns it.
    pub(crate) fn close_sign(&mut self) -> Option<Box<SignDialog>> {
        match self.modal.take_if(|m| matches!(m, Modal::Sign(_)))? {
            Modal::Sign(dialog) => Some(dialog),
            _ => None,
        }
    }

    /// The Sign dialog, if it shows.
    pub(crate) fn sign(&self) -> Option<&SignDialog> {
        match &self.modal {
            Some(Modal::Sign(dialog)) => Some(dialog),
            _ => None,
        }
    }

    /// [`Overlays::sign`], to change.
    pub(crate) fn sign_mut(&mut self) -> Option<&mut SignDialog> {
        match &mut self.modal {
            Some(Modal::Sign(dialog)) => Some(dialog),
            _ => None,
        }
    }

    /// What the Sign dialog's password field edits: its own, or once its file is open or the
    /// dialog closed (an edit arriving late) the one nothing reads.
    pub(crate) fn sign_password_mut(&mut self) -> &mut TextEdit {
        match &mut self.modal {
            Some(Modal::Sign(dialog)) => dialog.password_mut().unwrap_or(&mut self.spare),
            _ => &mut self.spare,
        }
    }

    /// What the password field edits: its dialog's field, or while that's closed (an edit
    /// arriving late) an empty one nothing reads.
    pub(crate) fn password_text_mut(&mut self) -> &mut TextEdit {
        match &mut self.modal {
            Some(Modal::Password { text, .. }) => text,
            _ => &mut self.spare,
        }
    }

    /// Wipes what reached a password field after its dialog closed (a key or a paste of the
    /// same frame); `poll` calls it each frame, so nothing typed outlives it.
    pub(crate) fn forget_late_typing(&mut self) {
        if !self.spare.text.is_empty() {
            self.spare = password_field();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_that_arrives_after_the_password_dialog_closed_is_forgotten() {
        let mut overlays = Overlays::default();
        overlays.password_text_mut().text = "hunter2".into();
        overlays.forget_late_typing();
        assert_eq!(overlays.spare.text, "");
        overlays.sign_password_mut().text = "hunter2".into();
        overlays.forget_late_typing();
        assert_eq!(overlays.spare.text, "");
    }
}
