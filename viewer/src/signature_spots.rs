//! A signature's spot on its page (see the glossary: Signature, Annotation): the visible widget
//! of a signature or document timestamp reacts as a comment's area does (see `annotations`).
//! Resting on it shows a tooltip with its signer and result; a click opens the sidebar on the
//! Signatures tab with its row expanded (see `signature_list`), the page staying where it is.
//! An invisible signature shows only in the tab.
//!
//! The spots are where the fields are in the document as it is now (see
//! [`crate::signature_list::SignatureList::spot`]), and react once the check is done: until
//! then there's nothing to say about them.
//!
//! Nothing here shows green or a check mark: an intact signature's signer isn't verified.

use pdfcore::{Rect, Signature, SignatureKind};
use rune::Tx;

use crate::signature_list::{CHANGED_AFTER, Row};
use crate::state::State;

/// A signature's spot on its page, as an annotation that reacts to the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SignatureId {
    /// The page the spot is on.
    pub(crate) page: usize,
    /// The signature's row in the signature list.
    pub(crate) row: usize,
}

/// The key of signature `id`'s element over its page.
pub(crate) fn element_key(id: SignatureId) -> String {
    format!("signature-spot{}-{}", id.page, id.row)
}

/// Who made `s`, as its spot names it: "Signed by NAME" ("Certified by" for a certifying
/// signature, "an unknown signer" without a name), or "Timestamped by SERVICE".
pub(crate) fn name(s: &Signature) -> String {
    match s.kind {
        SignatureKind::Signature => {
            let verb = if s.certifying { "Certified" } else { "Signed" };
            format!("{verb} by {}", s.signer.as_deref().unwrap_or("an unknown signer"))
        }
        SignatureKind::DocumentTimestamp => match &s.signer {
            Some(service) => format!("Timestamped by {service}"),
            None => "Timestamped".into(),
        },
    }
}

/// The rows of `row`'s tooltip: its name and result, as its row in the tab says it; then, if
/// the document changed after it, that.
pub(crate) fn tooltip_rows(row: &Row) -> Vec<String> {
    let result = &row.texts.result;
    let mut chars = result.chars();
    let first = chars.next().map(|c| c.to_lowercase().collect::<String>()).unwrap_or_default();
    let name = format!("{} · {first}{}", name(&row.signature), chars.as_str());
    [name].into_iter().chain(changed_after(row)).collect()
}

/// What assistive technology reads after `row`'s spot's name: its result and, if the document
/// changed after it, that, each on a line.
pub(crate) fn description(row: &Row) -> String {
    [row.texts.result.clone()].into_iter().chain(changed_after(row)).collect::<Vec<_>>().join("\n")
}

/// That the document changed after `row`'s signature, if it did.
fn changed_after(row: &Row) -> Option<String> {
    row.signature.changed_after.then(|| CHANGED_AFTER.to_string())
}

impl State {
    /// The checked signatures with a visible spot on `page`, where their fields are now: each
    /// one's row in the list and its spot, in page points.
    pub(crate) fn signature_spots_on(&self, page: usize) -> Vec<(usize, Rect)> {
        let list = &self.signature_list;
        (0..list.rows().len())
            .filter_map(|row| {
                let spot = list.spot(row)?;
                (spot.page == Some(page)).then_some(())?;
                Some((row, spot.rect?))
            })
            .collect()
    }

    /// A click on signature `id`'s spot: opens the sidebar on the Signatures tab with its row
    /// selected, its details showing, and the list taking the keys; the page doesn't move.
    pub(crate) fn open_signature(&mut self, id: SignatureId, tx: &mut Tx) {
        self.open_signatures(tx);
        self.choose_signature(id.row, tx);
    }
}

#[cfg(test)]
mod tests {
    use pdfcore::{BrokenReason, CantCheckReason, SignatureFormat, SignatureOutcome};

    use super::*;
    use crate::signature_list::row_texts;

    /// An intact signature by "Anna", with nothing else.
    fn anna() -> Signature {
        Signature {
            kind: SignatureKind::Signature,
            certifying: false,
            outcome: SignatureOutcome::Intact,
            changed_after: false,
            signer: Some("Anna".into()),
            time: None,
            reason: None,
            location: None,
            contact: None,
            certificate: None,
            format: SignatureFormat { sub_filter: String::new(), digest: None, key: None },
            field: String::new(),
            field_order: 0,
            page: Some(0),
            rect: None,
        }
    }

    /// The tooltip on `signature`'s spot.
    fn tooltip(signature: Signature) -> Vec<String> {
        tooltip_rows(&Row { texts: row_texts(&signature), signature })
    }

    #[test]
    fn the_tooltip_names_who_signed_and_the_result_as_the_tab_says_it() {
        assert_eq!(tooltip(anna()), ["Signed by Anna · unchanged since signing · signer not verified"]);
        assert_eq!(
            tooltip(Signature { certifying: true, signer: None, ..anna() }),
            ["Certified by an unknown signer · unchanged since signing · signer not verified"]
        );
        let broken = |reason| Signature { outcome: SignatureOutcome::Broken { reason }, ..anna() };
        assert_eq!(tooltip(broken(BrokenReason::Changed)), ["Signed by Anna · changed or damaged since signing"]);
        assert_eq!(
            tooltip(broken(BrokenReason::ByteRange)),
            ["Signed by Anna · the signature doesn't cover its whole revision"]
        );
        let cant = Signature { outcome: SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed }, ..anna() };
        assert_eq!(tooltip(cant), ["Signed by Anna · can't be checked: its signature data is damaged"]);
        let timestamp =
            Signature { kind: SignatureKind::DocumentTimestamp, signer: Some("Example TSA".into()), ..anna() };
        assert_eq!(tooltip(timestamp)[0], "Timestamped by Example TSA · unchanged since signing · signer not verified");
    }
}
