//! Changes to the comments already on a page, for [`Edit::SetText`]: a comment is named by its
//! place in the page's `/Annots` as the edits before it left them, and its annotation is written
//! anew in the update (or in the `/Annots` array, where it's written there).
//!
//! Setting a comment's text writes its `/Contents` (removed for a text of only spaces), its
//! lines a `\r` apart as Acrobat writes them, and sets `/M` to the edit's time; its author
//! (`/T`) stays. Its rich text (`/RC`) goes: Acrobat shows that over `/Contents`, and would keep
//! showing the old text. A group's text is its head's (see `comments`), so the head is the one
//! named, and its members keep theirs.
//!
//! [`Edit::SetText`]: crate::Edit::SetText

use hayro::hayro_syntax::xref::XRef;

use crate::mark::LocalTime;
use crate::pdf_date::pdf_date;
use crate::text_string::text_bytes;
use crate::writer::{self, Dict, Obj, Update, Value};

/// Sets the text of the annotation at place `order` of `annots` (a page's `/Annots` as the
/// update so far leaves them) to `text` at `time`, writing it into `update` or into `annots`
/// itself: whether `annots` changed, so that the page is to be written anew; None if there's
/// no annotation there.
pub(crate) fn set_text(
    annots: &mut [Value],
    order: usize,
    text: &str,
    time: LocalTime,
    update: &mut Update,
    xref: &XRef,
) -> Option<bool> {
    match annots.get_mut(order)? {
        &mut Value::Ref(id) => {
            let mut dict = writer::current_dict(update, xref, id)?;
            write_text(&mut dict, text, time);
            update.set(id, Obj::Value(Value::Dict(dict)));
            Some(false)
        }
        Value::Dict(dict) => {
            write_text(dict, text, time);
            Some(true)
        }
        _ => None,
    }
}

/// Writes `text` at `time` into annotation `dict` (see the module's doc).
fn write_text(dict: &mut Dict, text: &str, time: LocalTime) {
    let text = text.trim();
    if text.is_empty() {
        dict.remove(b"Contents");
    } else {
        dict.set(b"Contents", Value::String(text_bytes(&text.replace("\r\n", "\r").replace('\n', "\r"))));
    }
    dict.remove(b"RC");
    if let Some(date) = pdf_date(time.time, time.utc_offset_minutes) {
        dict.set(b"M", Value::String(date.into_bytes()));
    }
}
