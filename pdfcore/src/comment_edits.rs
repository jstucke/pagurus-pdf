//! Changes to the comments already on a page, for [`Edit::SetText`] and [`Edit::SetColour`]: a
//! comment is named by its
//! place in the page's `/Annots` as the edits before it left them, and its annotation is written
//! anew in the update (or in the `/Annots` array, where it's written there).
//!
//! Setting a comment's text writes its `/Contents` (removed for a text of only spaces), its
//! lines a `\r` apart as Acrobat writes them, and sets `/M` to the edit's time; its author
//! (`/T`) stays. Its rich text (`/RC`) goes: Acrobat shows that over `/Contents`, and would keep
//! showing the old text. A group's text is its head's (see `comments`), so the head is the one
//! named, and its members keep theirs.
//!
//! Setting a text mark's colour writes its `/C`, sets `/M`, and draws it anew in that colour (see
//! `mark`), whichever app made it.
//!
//! [`Edit::SetText`]: crate::Edit::SetText
//! [`Edit::SetColour`]: crate::Edit::SetColour

use hayro::hayro_syntax::xref::XRef;

use crate::mark::{self, Colour, LocalTime, TextMarkKind};
use crate::pdf_date::pdf_date;
use crate::text_string::text_bytes;
use crate::writer::{self, Dict, Obj, Update, Value};

/// Sets the text of the annotation at place `order` of `annots` (a page's `/Annots` as the
/// update so far leaves them) to `text` at `time` (see [`change`]).
pub(crate) fn set_text(
    annots: &mut [Value],
    order: usize,
    text: &str,
    time: LocalTime,
    update: &mut Update,
    xref: &XRef,
) -> Result<bool, Missing> {
    change(annots, order, update, xref, |dict, _| {
        write_text(dict, text, time);
        Ok(())
    })
}

/// Sets the colour of the text mark at place `order` of `annots` to `colour` at `time`, its new
/// appearance numbered from `next` (see [`change`]).
pub(crate) fn set_colour(
    annots: &mut [Value],
    order: usize,
    colour: Colour,
    time: LocalTime,
    next: &mut u32,
    update: &mut Update,
    xref: &XRef,
) -> Result<bool, Missing> {
    change(annots, order, update, xref, |dict, update| {
        let kind = match dict.get(b"Subtype") {
            Some(Value::Name(n)) => TextMarkKind::of_subtype(n),
            _ => None,
        };
        mark::recolour(dict, kind.ok_or(Missing::TextMark)?, colour, time, next, update);
        Ok(())
    })
}

/// What a change to a comment didn't find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
    /// No annotation at the place named.
    Comment,
    /// One that isn't a text mark, where a change needs one.
    TextMark,
}

/// Changes the annotation at place `order` of `annots` by `f`, writing it into `update` or
/// into `annots` itself: whether `annots` changed, so that the page is to be written anew.
fn change(
    annots: &mut [Value],
    order: usize,
    update: &mut Update,
    xref: &XRef,
    f: impl FnOnce(&mut Dict, &mut Update) -> Result<(), Missing>,
) -> Result<bool, Missing> {
    match annots.get_mut(order).ok_or(Missing::Comment)? {
        &mut Value::Ref(id) => {
            let mut dict = writer::current_dict(update, xref, id).ok_or(Missing::Comment)?;
            f(&mut dict, update)?;
            update.set(id, Obj::Value(Value::Dict(dict)));
            Ok(false)
        }
        Value::Dict(dict) => {
            f(dict, update)?;
            Ok(true)
        }
        _ => Err(Missing::Comment),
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

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use hayro::hayro_syntax::object::{Array, Dict as HayroDict, Stream};

    use super::*;
    use crate::links::tests::pdf_bytes_with;
    use crate::{Document, Edit, apply_edits};

    const RED: Colour = Colour { r: 235, g: 50, b: 50 };

    /// The content stream of the appearance of the first annotation of page 1 of `doc`.
    fn appearance(doc: &Document) -> String {
        let annot = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap().iter::<HayroDict<'_>>().next();
        let ap = annot.unwrap().get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        String::from_utf8(ap.decoded().unwrap().to_vec()).unwrap()
    }

    /// Page 1's only annotation, `entries`, recoloured red: the document after it.
    fn recoloured(entries: &str) -> Document {
        let base = pdf_bytes_with("", &[], &[entries], 0);
        let time = LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 };
        Document::open(apply_edits(&base, &[Edit::SetColour { page: 0, order: 0, colour: RED, time }]).unwrap())
            .unwrap()
    }

    #[test]
    fn a_mark_without_quads_that_fit_is_drawn_over_its_rect() {
        // Its rect, as a quad from top-left: 100 600 to 300 620, as written either way round.
        let fill = "0.922 0.196 0.196 rg\n100 620 m 300 620 l 300 600 l 100 600 l h\nf\n";
        for entries in [
            "/Subtype /Highlight /Rect [100 600 300 620]",
            "/Subtype /Highlight /Rect [300 620 100 600] /QuadPoints [0 0 1 1]",
            "/Subtype /Highlight /Rect [100 600 300 620] /QuadPoints [0 0 10 0 0 -10 10 -10]",
        ] {
            let doc = recoloured(entries);
            assert_eq!(appearance(&doc), format!("/GS0 gs {fill}"), "{entries}");
            assert_eq!(doc.comments(0)[0].colour, Some(RED), "{entries}");
        }
    }

    #[test]
    fn a_mark_with_quads_is_drawn_over_them_in_its_own_kind() {
        let doc = recoloured(
            "/Subtype /StrikeOut /Rect [100 600 300 640] /QuadPoints [100 640 300 640 100 620 300 620] \
             /AP << /N 99 0 R /D 98 0 R >>",
        );
        // A line through the middle of the quad, 0.07 of its 20 points thick.
        assert_eq!(appearance(&doc), "0.922 0.196 0.196 RG 1 j\n1.4 w 100 630 m 300 630 l S\n");
    }
}
