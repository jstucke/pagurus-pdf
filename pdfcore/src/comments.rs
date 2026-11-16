//! Comments (see the glossary): what people added to a page for readers, such as notes,
//! highlights and drawings, with their replies.
//!
//! Replies are comments that answer another one; the viewer never draws them on the page, and
//! the comment card will list them under the comment they answer. Nor does it draw the
//! document's own popups: every card starts closed, and the viewer places its own. hayro is told
//! to leave both out (ADR 0002).

use hayro::hayro_syntax::object::{Dict, Name};

/// Should `annot` be drawn on the page: it's neither a reply nor a popup?
pub(crate) fn drawn(annot: &Dict<'_>) -> bool {
    !is_reply(annot) && !annot.get::<Name<'_>>(b"Subtype").is_some_and(|s| s.as_ref() == b"Popup")
}

/// Is `annot` a reply: it answers another annotation that exists (`/IRT`), and isn't merely
/// grouped with it (`/RT /Group`)? One whose `/IRT` is null or leads nowhere (the comment it
/// answered was deleted) is an ordinary comment, or nothing would show it.
pub(crate) fn is_reply(annot: &Dict<'_>) -> bool {
    annot.get::<Dict<'_>>(b"IRT").is_some() && !annot.get::<Name<'_>>(b"RT").is_some_and(|rt| rt.as_ref() == b"Group")
}

#[cfg(test)]
mod tests {
    use hayro::hayro_syntax::object::{Dict, ObjectIdentifier};

    use super::drawn;
    use crate::Document;
    use crate::links::tests::pdf_with;

    fn open(name: &str) -> Document {
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name)).unwrap();
        Document::open(std::sync::Arc::new(bytes)).unwrap()
    }

    /// The colour drawn at (x, y) in PDF points (origin bottom-left) on page 1 of the comments
    /// document, rendered at one pixel per point.
    fn colour_at(x: u32, y: u32) -> [u8; 3] {
        let page = open("viewer-test-comments.pdf").render(0, 1.0);
        let i = (((page.height - y) * page.width + x) * 4) as usize;
        [page.rgba[i], page.rgba[i + 1], page.rgba[i + 2]]
    }

    #[test]
    fn a_reply_is_not_drawn_though_it_has_an_appearance() {
        // The reply's icon (blue, at 460..480 x 674..694) would show apart from its note's.
        assert_eq!(colour_at(470, 684), [255, 255, 255], "page colour where the reply sits");
    }

    #[test]
    fn the_comment_a_reply_answers_is_drawn() {
        assert_eq!(colour_at(410, 684), [255, 204, 0], "the note's yellow icon");
    }

    /// Whether each of `annots` (objects 7, 8, ... of a small PDF, after a note at object 7
    /// that they can answer as `7 0 R`) would be drawn.
    fn drawn_of(annots: &[&str]) -> Vec<bool> {
        let mut objects = vec!["<< /Type /Annot /Subtype /Text /Rect [72 700 92 720] /Contents (A note) >>"];
        objects.extend(annots);
        let doc = pdf_with("", &objects, &[] as &[&str], 0);
        (0..annots.len())
            .map(|k| drawn(&doc.pdf.xref().get::<Dict<'_>>(ObjectIdentifier::new(8 + k as u32, 0)).expect("an annotation")))
            .collect()
    }

    #[test]
    fn replies_and_popups_are_not_drawn() {
        let annots = [
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 7 0 R /Contents (A reply) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 7 0 R /RT /R /Contents (A reply, said so) >>",
            "<< /Type /Annot /Subtype /Popup /Rect [0 0 200 100] /Parent 7 0 R /Open true >>",
        ];
        assert_eq!(drawn_of(&annots), [false, false, false]);
    }

    #[test]
    fn comments_that_answer_nothing_or_are_grouped_are_drawn() {
        let annots = [
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /Contents (Answers nothing) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT null /Contents (Answers null) >>",
            "<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /IRT 99 0 R /Contents (Answers a deleted note) >>",
            "<< /Type /Annot /Subtype /Highlight /Rect [0 0 20 20] /IRT 7 0 R /RT /Group >>",
        ];
        assert_eq!(drawn_of(&annots), [true, true, true, true]);
    }
}
