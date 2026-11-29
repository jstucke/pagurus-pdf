//! Changes to the comments already on a page, for [`Edit::SetText`], [`Edit::SetColour`] and
//! [`Edit::DeleteComment`]: a comment is named by its place in the page's `/Annots` as the edits
//! before it left them, and its annotation is written anew in the update (or in the `/Annots`
//! array, where it's written
//! there).
//!
//! Setting a comment's text writes its `/Contents` (removed for a text of only spaces), its
//! lines a `\r` apart as Acrobat writes them, and sets `/M` to the edit's time; its author
//! (`/T`) stays. Its rich text (`/RC`) goes: Acrobat shows that over `/Contents`, and would keep
//! showing the old text. A group's text is its head's (see `comments`), so the head is the one
//! named, and its members keep theirs.
//!
//! Setting a text mark's colour writes its `/C`, sets `/M`, and draws it anew in that colour (see
//! `mark`), whichever app made it; the text marks grouped with it take the colour too, so the
//! group shows as one.
//!
//! Deleting a comment takes it out of the page's `/Annots` with its replies (and theirs), its
//! group's members and their popups; their objects stay in the earlier revision, unreferenced.
//!
//! [`Edit::DeleteComment`]: crate::Edit::DeleteComment
//! [`Edit::SetText`]: crate::Edit::SetText
//! [`Edit::SetColour`]: crate::Edit::SetColour

use std::collections::BTreeSet;

use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::xref::XRef;

use crate::mark::{self, Colour, LocalTime, OnPage, TextMarkKind};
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

/// Sets the colour of the text mark at place `order` of `annots`, on `page`, to `colour` at
/// `time`, and that of the text marks grouped with it (see [`group_members`]), so the group
/// shows as the one comment it acts as; its other members keep theirs. New appearances are
/// numbered from `next` (see [`change`] and `mark::recolour`).
pub(crate) fn set_colour(
    annots: &mut [Value],
    order: usize,
    colour: Colour,
    time: LocalTime,
    page: OnPage<'_>,
    next: &mut u32,
    update: &mut Update,
) -> Result<bool, Missing> {
    let members = group_members(annots, order, update, page.xref);
    let mut changed = change(annots, order, update, page.xref, |dict, update| {
        mark::recolour(dict, text_mark_kind(dict).ok_or(Missing::TextMark)?, colour, time, page, next, update);
        Ok(())
    })?;
    for member in members {
        changed |= change(annots, member, update, page.xref, |dict, update| {
            if let Some(kind) = text_mark_kind(dict) {
                mark::recolour(dict, kind, colour, time, page, next, update);
            }
            Ok(())
        })?;
    }
    Ok(changed)
}

/// The kind of text mark annotation `dict` is, if it's one.
fn text_mark_kind(dict: &Dict) -> Option<TextMarkKind> {
    match dict.get(b"Subtype") {
        Some(Value::Name(n)) => TextMarkKind::of_subtype(n),
        _ => None,
    }
}

/// The places in `annots` of the annotations grouped with the one at `head` (`/RT /Group`, its
/// `/IRT` leading to it, through other members), as `update` or else `xref` has them. None
/// for one written in the array, which nothing can name.
fn group_members(annots: &[Value], head: usize, update: &Update, xref: &XRef) -> Vec<usize> {
    let Some(&Value::Ref(head_id)) = annots.get(head) else { return Vec::new() };
    // Each annotation written as an object: its place, and the one it's grouped with, if it is.
    let grouped: Vec<(usize, ObjectIdentifier, ObjectIdentifier)> = annots
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let &Value::Ref(id) = v else { return None };
            let dict = writer::current_dict(update, xref, id)?;
            let group = matches!(dict.get(b"RT"), Some(Value::Name(n)) if n == b"Group");
            match dict.get(b"IRT") {
                Some(&Value::Ref(with)) if group => Some((i, id, with)),
                _ => None,
            }
        })
        .collect();
    let mut in_group: BTreeSet<ObjectIdentifier> = BTreeSet::from([head_id]);
    let mut members = BTreeSet::new();
    // Each round takes in those grouped with one taken in; a loop ends when one takes in none.
    loop {
        let found: Vec<_> = grouped
            .iter()
            .filter(|(i, id, with)| !members.contains(i) && *id != head_id && in_group.contains(with))
            .collect();
        if found.is_empty() {
            return members.into_iter().collect();
        }
        for &&(i, id, _) in &found {
            members.insert(i);
            in_group.insert(id);
        }
    }
}

/// The places in `annots` (a page's `/Annots` as `update`, else `xref`, has them) that deleting
/// the annotation at `order` takes out, in order: it, whatever answers or is grouped with it
/// (`/IRT`) or with one of those, and the popups of them all (named by `/Popup`, or naming one by
/// `/Parent`). Empty if there's no annotation at `order`.
pub(crate) fn deleted_with(annots: &[Value], order: usize, update: &Update, xref: &XRef) -> Vec<usize> {
    let reference = |dict: &Dict, key: &[u8]| match dict.get(key) {
        Some(&Value::Ref(id)) => Some(id),
        _ => None,
    };
    let entries: Vec<Named> = annots
        .iter()
        .map(|v| {
            let (id, dict) = match v {
                &Value::Ref(id) => (Some(id), writer::current_dict(update, xref, id)),
                Value::Dict(d) => (None, Some(d.clone())),
                _ => (None, None),
            };
            let Some(dict) = dict else { return Named { id, ..Named::default() } };
            let is_popup = matches!(dict.get(b"Subtype"), Some(Value::Name(n)) if n == b"Popup");
            Named {
                id,
                annotation: true,
                is_popup,
                irt: reference(&dict, b"IRT"),
                popup: reference(&dict, b"Popup"),
                parent: if is_popup { reference(&dict, b"Parent") } else { None },
            }
        })
        .collect();
    if !entries.get(order).is_some_and(|e| e.annotation) {
        return Vec::new();
    }
    let mut gone = BTreeSet::from([order]);
    // Each round takes in what names one taken in, or what one taken in names as its popup.
    loop {
        let ids: BTreeSet<ObjectIdentifier> = gone.iter().filter_map(|&i| entries[i].id).collect();
        let popups: BTreeSet<ObjectIdentifier> = gone.iter().filter_map(|&i| entries[i].popup).collect();
        let found: Vec<usize> = (0..entries.len())
            .filter(|i| !gone.contains(i))
            .filter(|&i| {
                let Named { id, is_popup, irt, parent, .. } = entries[i];
                (is_popup && id.is_some_and(|id| popups.contains(&id)))
                    || [irt, parent].into_iter().flatten().any(|r| ids.contains(&r))
            })
            .collect();
        if found.is_empty() {
            return gone.into_iter().collect();
        }
        gone.extend(found);
    }
}

/// An entry of a page's `/Annots`, as a delete sees it: its own reference (none for an
/// annotation written in the array), whether it's an annotation (a dictionary) and a popup, and
/// those it names by `/IRT`, `/Popup` and (a popup) `/Parent`.
#[derive(Clone, Copy, Default)]
struct Named {
    id: Option<ObjectIdentifier>,
    annotation: bool,
    is_popup: bool,
    irt: Option<ObjectIdentifier>,
    popup: Option<ObjectIdentifier>,
    parent: Option<ObjectIdentifier>,
}

/// Deletes the annotation at place `order` of `annots` and what goes with it (see
/// [`deleted_with`]) from `annots`. Their objects stay, unreferenced from the page; a new one
/// that nothing else names isn't written (see `writer`).
pub(crate) fn delete(annots: &mut Vec<Value>, order: usize, update: &Update, xref: &XRef) -> Result<(), Missing> {
    let gone = deleted_with(annots, order, update, xref);
    if gone.is_empty() {
        return Err(Missing::Comment);
    }
    let mut i = 0;
    annots.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    Ok(())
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
    use crate::{Document, Edit, Point, TextMark, apply_edits};

    const RED: Colour = Colour { r: 235, g: 50, b: 50 };

    /// The content stream of the appearance of the first annotation of page 1 of `doc`.
    fn appearance(doc: &Document) -> String {
        let annot = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap().iter::<HayroDict<'_>>().next();
        let ap = annot.unwrap().get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        String::from_utf8(ap.decoded().unwrap().to_vec()).unwrap()
    }

    /// Page 1's only annotation, `entries`, recoloured red: the document after it.
    fn recoloured(entries: &str) -> Document {
        recoloured_with(&[], entries)
    }

    /// [`recoloured`] in a document with `objects` (7 0 R on) before the annotation.
    fn recoloured_with(objects: &[&str], entries: &str) -> Document {
        recoloured_on(objects, entries, 0)
    }

    /// [`recoloured_with`] on pages turned by `rotate` degrees.
    fn recoloured_on(objects: &[&str], entries: &str, rotate: u32) -> Document {
        let base = pdf_bytes_with("", objects, &[entries], rotate);
        Document::open(apply_edits(&base, &[red()]).unwrap()).unwrap()
    }

    /// Page 1's first annotation recoloured red.
    fn red() -> Edit {
        recolour(RED)
    }

    /// Page 1's first annotation recoloured `colour`.
    fn recolour(colour: Colour) -> Edit {
        Edit::SetColour { page: 0, order: 0, colour, time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 } }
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

    /// The `/Rect` of the first annotation of page 1 of `doc`, and its appearance's `/BBox`.
    fn rects(doc: &Document) -> (Vec<f64>, Vec<f64>) {
        let annot = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap().iter::<HayroDict<'_>>().next();
        let annot = annot.unwrap();
        let ap = annot.get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        let nums = |a: Array<'_>| a.iter::<f64>().collect::<Vec<_>>();
        (nums(annot.get::<Array<'_>>(b"Rect").unwrap()), nums(ap.dict().get::<Array<'_>>(b"BBox").unwrap()))
    }

    #[test]
    fn a_tight_rect_grows_to_take_in_the_lines_stroke() {
        // Another app's squiggly underline whose rect is just its quad.
        let doc =
            recoloured("/Subtype /Squiggly /Rect [100 620 300 640] /QuadPoints [100 640 300 640 100 620 300 620]");
        let (rect, bbox) = rects(&doc);
        // A squiggle 0.05 of 20 points thick: 0.5 past the quad all round.
        assert_eq!(rect, [99.5, 619.5, 300.5, 640.5]);
        assert_eq!(bbox, rect, "the appearance over the same area, unscaled");
    }

    #[test]
    fn a_rect_and_quads_written_as_objects_of_their_own_are_read() {
        let doc = recoloured_with(
            &["[100 600 300 640]", "[100 640 300 640 100 620 300 620]"],
            "/Subtype /StrikeOut /Rect 7 0 R /QuadPoints 8 0 R",
        );
        assert_eq!(appearance(&doc), "0.922 0.196 0.196 RG 1 j\n1.4 w 100 630 m 300 630 l S\n", "over the quad");
    }

    #[test]
    fn quads_in_any_order_apps_write_are_drawn_along_their_words() {
        // The quad 100..300 x 620..640, its words reading left to right.
        let [tl, tr, bl, br] = ["100 640", "300 640", "100 620", "300 620"];
        for (order, quad) in [
            ("Acrobat's", [tl, tr, bl, br]),
            ("Acrobat's, bottom edge first", [bl, br, tl, tr]),
            ("the standard's, anticlockwise from the bottom-left", [bl, br, tr, tl]),
            ("clockwise from the top-left", [tl, tr, br, bl]),
            ("anticlockwise from the top-left", [tl, bl, br, tr]),
        ] {
            let doc =
                recoloured(&format!("/Subtype /Underline /Rect [99 619 301 641] /QuadPoints [{}]", quad.join(" ")));
            // Under the words, a tenth of the way up from their bottom edge.
            assert_eq!(appearance(&doc), "0.922 0.196 0.196 RG 1 j\n1.4 w 100 622 m 300 622 l S\n", "{order}");
        }
    }

    #[test]
    fn on_a_page_turned_sideways_a_rect_alone_is_drawn_along_the_words_as_they_show() {
        // Turned a quarter clockwise, the page shows the PDF's +y to the right and +x down: the
        // words read up the rect, their bottom edge at x 120.
        let doc = recoloured_on(&[], "/Subtype /Underline /Rect [100 600 120 800]", 90);
        assert_eq!(appearance(&doc), "0.922 0.196 0.196 RG 1 j\n1.4 w 118 600 m 118 800 l S\n");
    }

    #[test]
    fn a_mark_recoloured_again_and_again_keeps_one_appearance() {
        let base = pdf_bytes_with("", &[], &["/Subtype /Highlight /Rect [100 600 300 620]"], 0);
        let forms = |edits: &[Edit]| {
            let out = apply_edits(&base, edits).unwrap();
            String::from_utf8_lossy(&out[base.len()..]).matches("/Subtype /Form").count()
        };
        assert_eq!(forms(&[red()]), 1);
        assert_eq!(forms(&[red(), recolour(Colour { r: 80, g: 170, b: 255 }), red()]), 1);
        // One made in the same update too.
        let quad =
            [Point::new(100.0, 700.0), Point::new(200.0, 700.0), Point::new(100.0, 690.0), Point::new(200.0, 690.0)];
        let mark = Edit::AddTextMark(TextMark {
            kind: TextMarkKind::Highlight,
            colour: RED,
            author: None,
            time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
            pages: vec![(0, vec![quad])],
        });
        let mark_recoloured = Edit::SetColour {
            page: 0,
            order: 1,
            colour: Colour { r: 80, g: 170, b: 255 },
            time: LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 },
        };
        assert_eq!(forms(&[mark, mark_recoloured]), 1, "the new mark's, written over");
    }

    #[test]
    fn a_mark_with_nothing_to_draw_over_keeps_its_appearance() {
        let doc = recoloured_with(
            &["<< /Length 0 >>\nstream\nendstream"],
            "/Subtype /Highlight /Rect [100 600 300 600.2] /AP << /N 7 0 R >>",
        );
        let annot = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap().iter::<HayroDict<'_>>().next();
        let ap = annot.unwrap().get::<HayroDict<'_>>(b"AP").unwrap();
        assert_eq!(ap.get_ref(b"N").map(|r| r.obj_number), Some(7));
        assert_eq!(doc.comments(0)[0].colour, Some(RED), "though its colour is set");
    }

    /// The `/C` of each annotation of page 1 of `doc`, in order.
    fn colours(doc: &Document) -> Vec<Vec<f64>> {
        let annots = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap();
        annots
            .iter::<HayroDict<'_>>()
            .map(|a| a.get::<Array<'_>>(b"C").map_or_else(Vec::new, |c| c.iter::<f64>().collect()))
            .collect()
    }

    #[test]
    fn a_groups_text_marks_take_its_heads_colour_its_other_members_and_replies_keep_theirs() {
        let yellow = "/C [1 0.9 0]";
        let rect = |y: u32| {
            format!("/Rect [100 {y} 300 {}] /QuadPoints [100 {} 300 {} 100 {y} 300 {y}]", y + 20, y + 20, y + 20)
        };
        // Objects 7 to 11: the head, a highlight grouped with it, one grouped with that, a note
        // grouped with the head, and a highlight that only answers it.
        let annots = [
            format!("/Subtype /Highlight {} {yellow}", rect(600)),
            format!("/Subtype /Highlight {} {yellow} /IRT 7 0 R /RT /Group", rect(500)),
            format!("/Subtype /Underline {} {yellow} /IRT 8 0 R /RT /Group", rect(400)),
            format!("/Subtype /Text /Rect [20 20 40 40] {yellow} /IRT 7 0 R /RT /Group"),
            format!("/Subtype /Highlight {} {yellow} /IRT 7 0 R", rect(300)),
        ];
        let base = pdf_bytes_with("", &[], &annots, 0);
        let doc = Document::open(apply_edits(&base, &[red()]).unwrap()).unwrap();
        let (red, yellow) = (vec![0.922, 0.196, 0.196], vec![1.0, 0.9, 0.0]);
        assert_eq!(colours(&doc), [red.clone(), red.clone(), red, yellow.clone(), yellow]);
        // The members are drawn anew in it, each in its own kind.
        let member = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap().iter::<HayroDict<'_>>().nth(2);
        let ap = member.unwrap().get::<HayroDict<'_>>(b"AP").unwrap().get::<Stream<'_>>(b"N").unwrap();
        let content = String::from_utf8(ap.decoded().unwrap().to_vec()).unwrap();
        assert!(content.starts_with("0.922 0.196 0.196 RG") && content.contains("100 402 m 300 402 l S"), "{content}");
    }

    #[test]
    fn a_deleted_note_takes_its_popup_its_replies_their_popups_and_replies_to_them() {
        // Objects 7 to 12: the note, a reply, the note's popup, a reply to the reply, a note that
        // stays, and the reply's popup.
        let annots = [
            "/Subtype /Text /Rect [20 20 40 40] /Popup 9 0 R",
            "/Subtype /Text /Rect [20 20 40 40] /IRT 7 0 R /Popup 12 0 R",
            "/Subtype /Popup /Rect [40 40 200 100] /Parent 7 0 R",
            "/Subtype /Text /Rect [20 20 40 40] /IRT 8 0 R",
            "/Subtype /Text /Rect [60 20 80 40]",
            "/Subtype /Popup /Rect [40 40 200 100] /Parent 8 0 R",
        ];
        let base = pdf_bytes_with("", &[], &annots, 0);
        let doc = Document::open(apply_edits(&base, &[Edit::DeleteComment { page: 0, order: 0 }]).unwrap()).unwrap();
        let left = doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").unwrap();
        let left: Vec<_> = left.raw_iter().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(doc.comments(0).len(), 1);
        assert_eq!(doc.comments(0)[0].area.part_bounds()[0].x0, 60.0, "the note that stays");
    }
}

#[cfg(test)]
mod delete_tests {
    use hayro::hayro_syntax::object::Array;

    use crate::links::tests::pdf_bytes_with;
    use crate::{Document, Edit, EditError, apply_edits};

    /// Page 1's annotations `annots` (7 0 R on), the one at place 0 deleted: how many are left.
    fn left_after_deleting_the_first(annots: &[&str]) -> Result<usize, EditError> {
        let base = pdf_bytes_with("", &[], annots, 0);
        let out = apply_edits(&base, &[Edit::DeleteComment { page: 0, order: 0 }])?;
        let doc = Document::open(out).unwrap();
        Ok(doc.pdf.pages()[0].raw().get::<Array<'_>>(b"Annots").map_or(0, |a| a.raw_iter().count()))
    }

    #[test]
    fn a_popup_that_isnt_one_stays() {
        // The first note names the second as its popup, as a damaged file might.
        let left = left_after_deleting_the_first(&[
            "/Subtype /Text /Rect [20 20 40 40] /Popup 8 0 R",
            "/Subtype /Text /Rect [60 20 80 40]",
        ]);
        assert_eq!(left, Ok(1));
    }

    #[test]
    fn a_place_that_holds_no_annotation_is_no_comment_to_delete() {
        for entry in ["null", "missing"] {
            let left = left_after_deleting_the_first(&[entry, "/Subtype /Text /Rect [60 20 80 40]"]);
            assert_eq!(left, Err(EditError::NoSuchComment { page: 0, order: 0 }), "{entry}");
        }
    }
}
