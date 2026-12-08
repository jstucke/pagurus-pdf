//! What a form's scripts ask of the viewer once they've run (see `form`): their messages, each in
//! a dialog in turn, then Add file… and a new email (`app.execMenuItem("AddFileAttachment")`,
//! `event.target.mailDoc`), each once no dialog shows. The email waits for the Add file… asked
//! with it too, so the copy it attaches has the file.

use std::collections::VecDeque;

use rune::Tx;
use xfa::{Mail, Message, Request};

use crate::state::State;

/// What the viewer does next for the form's scripts (see [`FormEffects::next_action`]).
#[derive(Debug, PartialEq)]
pub(crate) enum FormAction {
    /// Show the Add file dialog.
    AddFile,
    /// Open a new email with a copy of the form.
    Mail(Mail),
}

/// The open document's form's script requests, waiting their turn.
#[derive(Default)]
pub(crate) struct FormEffects {
    /// The messages the scripts showed, the first in a dialog.
    messages: VecDeque<Message>,
    /// Add file… was asked for and hasn't shown yet.
    add_file: bool,
    /// The document (its `opened_id`) whose Add file dialog shows, as a script asked for it.
    adding_file_for: Option<u64>,
    /// The email asked for: the first, until it's sent (one email per press).
    mail: Option<Mail>,
}

impl FormEffects {
    /// Queues `messages` and `requests`, in order, after those still waiting.
    pub(crate) fn enqueue(&mut self, messages: Vec<Message>, requests: Vec<Request>) {
        self.messages.extend(messages);
        for request in requests {
            match request {
                Request::AddFileAttachment => self.add_file = true,
                Request::MailDoc(mail) => {
                    self.mail.get_or_insert(mail);
                }
            }
        }
    }

    /// The message whose dialog shows.
    pub(crate) fn current_message(&self) -> Option<&Message> {
        self.messages.front()
    }

    /// Closes the message showing; the next one, if any, shows.
    pub(crate) fn dismiss_message(&mut self) {
        self.messages.pop_front();
    }

    /// Does a message's dialog show?
    pub(crate) fn shows_message(&self) -> bool {
        !self.messages.is_empty()
    }

    /// What to do next for document `opened_id`, the open one; nothing while a dialog shows
    /// (`other_dialog_open`, or a message).
    pub(crate) fn next_action(&mut self, opened_id: u64, other_dialog_open: bool) -> Option<FormAction> {
        // One Add file dialog at a time: the system shows no second one.
        if other_dialog_open || self.shows_message() || self.adding_file_for.is_some() {
            return None;
        }
        if self.add_file {
            self.add_file = false;
            self.adding_file_for = Some(opened_id);
            return Some(FormAction::AddFile);
        }
        self.mail.take().map(FormAction::Mail)
    }

    /// Document `opened_id`'s Add file dialog answered (or didn't show): the email can go. An
    /// answer for a document since closed changes nothing.
    pub(crate) fn finish_add_file(&mut self, opened_id: u64) {
        if self.adding_file_for == Some(opened_id) {
            self.adding_file_for = None;
        }
    }

    /// Drops everything waiting: another document opened.
    pub(crate) fn reset(&mut self) {
        *self = FormEffects::default();
    }
}

impl State {
    /// Does what the form's scripts asked for, in turn, until a dialog shows or nothing is left
    /// (an Add file… where files can't change shows a toast, and the email goes on at once);
    /// returns whether it did anything.
    pub(crate) fn poll_form_effects(&mut self, tx: &mut Tx) -> bool {
        let Some(opened) = self.doc.as_ref().map(|d| d.opened_id) else { return false };
        let mut did = false;
        while let Some(action) = self.form_effects.next_action(opened, self.dialog_open()) {
            match action {
                FormAction::AddFile => {
                    if !self.ask_add_file_for_form(tx) {
                        self.form_effects.finish_add_file(opened);
                    }
                }
                FormAction::Mail(mail) => self.mail_form(mail, tx),
            }
            did = true;
        }
        did
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message of `text`, without a title.
    fn message(text: &str) -> Message {
        Message { title: String::new(), text: text.into() }
    }

    /// A request to mail the form with `subject`.
    fn mail(subject: &str) -> Request {
        Request::MailDoc(Mail { subject: subject.into(), ..Default::default() })
    }

    #[test]
    fn messages_show_one_at_a_time_then_add_file_then_the_email() {
        let mut fx = FormEffects::default();
        fx.enqueue(vec![message("one"), message("two")], vec![mail("Trip"), Request::AddFileAttachment]);
        assert_eq!(fx.current_message().map(|m| m.text.as_str()), Some("one"));
        assert_eq!(fx.next_action(1, false), None, "not over a message");
        fx.dismiss_message();
        assert_eq!(fx.current_message().map(|m| m.text.as_str()), Some("two"));
        fx.dismiss_message();
        assert!(!fx.shows_message());
        assert_eq!(fx.next_action(1, false), Some(FormAction::AddFile), "Add file… first, wherever it was asked");
        assert_eq!(fx.next_action(1, false), None, "the email waits for the file");
        fx.finish_add_file(1);
        assert_eq!(
            fx.next_action(1, false),
            Some(FormAction::Mail(Mail { subject: "Trip".into(), ..Default::default() }))
        );
        assert_eq!(fx.next_action(1, false), None, "asked once");
    }

    #[test]
    fn the_email_waits_for_another_dialog_such_as_attach_files_for_a_big_file() {
        let mut fx = FormEffects::default();
        fx.enqueue(Vec::new(), vec![Request::AddFileAttachment, mail("Trip")]);
        assert_eq!(fx.next_action(1, true), None, "not over another dialog");
        assert_eq!(fx.next_action(1, false), Some(FormAction::AddFile));
        // The file chosen is over 50 MB: "Attach files?" asks as the dialog answers.
        fx.finish_add_file(1);
        assert_eq!(fx.next_action(1, true), None, "the email waits for the reader's answer");
        assert!(matches!(fx.next_action(1, false), Some(FormAction::Mail(_))));
    }

    #[test]
    fn an_add_file_answer_for_a_document_since_closed_changes_nothing() {
        let mut fx = FormEffects::default();
        fx.enqueue(Vec::new(), vec![Request::AddFileAttachment]);
        assert_eq!(fx.next_action(1, false), Some(FormAction::AddFile));
        // Document 2 opens while document 1's dialog shows; its script asks again.
        fx.reset();
        fx.enqueue(Vec::new(), vec![Request::AddFileAttachment, mail("Trip")]);
        assert_eq!(fx.next_action(2, false), Some(FormAction::AddFile));
        fx.finish_add_file(1);
        assert_eq!(fx.next_action(2, false), None, "document 2's dialog still shows");
        fx.finish_add_file(2);
        assert!(matches!(fx.next_action(2, false), Some(FormAction::Mail(_))));
    }

    #[test]
    fn a_reset_drops_everything_waiting() {
        let mut fx = FormEffects::default();
        fx.enqueue(vec![message("one")], vec![Request::AddFileAttachment, mail("Trip")]);
        fx.reset();
        assert!(fx.current_message().is_none());
        assert_eq!(fx.next_action(1, false), None);
    }

    #[test]
    fn add_file_asked_again_while_its_dialog_shows_waits_for_that_dialog() {
        let mut fx = FormEffects::default();
        fx.enqueue(Vec::new(), vec![Request::AddFileAttachment]);
        assert_eq!(fx.next_action(1, false), Some(FormAction::AddFile));
        // Another press asks again, with an email, while the first dialog shows.
        fx.enqueue(Vec::new(), vec![Request::AddFileAttachment, mail("Trip")]);
        assert_eq!(fx.next_action(1, false), None, "one Add file dialog at a time");
        fx.finish_add_file(1);
        assert_eq!(fx.next_action(1, false), Some(FormAction::AddFile), "then the second");
        assert_eq!(fx.next_action(1, false), None, "the email waits for it");
        fx.finish_add_file(1);
        assert!(matches!(fx.next_action(1, false), Some(FormAction::Mail(_))));
    }
}
