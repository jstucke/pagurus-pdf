//! A signature field's spot on its page (see the glossary: Signature field, Annotation): where
//! the field of a signature or document timestamp, or an empty one, is drawn, it reacts as a
//! comment's area does (see `annotations`), in the page's annotation order among links and
//! comments. Resting on a signature's shows a tooltip with its signer and result; a click opens
//! the sidebar on the Signatures tab with its row expanded (see `signature_list`), the page
//! staying where it is. A click on an empty field's starts signing in it (see `empty_fields`).
//! An invisible field shows only in the tab.
//!
//! The spots are where the fields are in the document as it is now (see
//! [`SignatureList::spot`]). Signatures' react once the check is done: until then there's
//! nothing to say about them.
//!
//! Nothing here shows green or a check mark: an intact signature's signer isn't verified.

use pdfcore::Rect;
use rune::Tx;

use crate::signature_list::{CHANGED_AFTER, Row, RowId, SignatureList, lowercase_first, signed_by};
use crate::state::State;

/// A signature field's spot on its page, as an annotation that reacts to the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpotId {
    /// The page the spot is on.
    pub(crate) page: usize,
    /// The row of its signature, or of the empty field, in the signature list.
    pub(crate) row: RowId,
}

/// The visible spot of a checked signature or an empty signature field on a page.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageSpot {
    pub(crate) id: SpotId,
    /// Where it is, in page points.
    pub(crate) rect: Rect,
    /// Its place in the page's annotation order (see `pdfcore::SignatureSpot::order`); None,
    /// under every other annotation, if the page doesn't list it.
    pub(crate) order: Option<usize>,
}

/// The key of spot `id`'s element over its page.
pub(crate) fn element_key(id: SpotId) -> String {
    match id.row {
        RowId::Signature(i) => format!("signature-spot{}-{i}", id.page),
        RowId::EmptyField(i) => format!("empty-field-spot{}-{i}", id.page),
    }
}

/// The rows of `row`'s tooltip: who made it and its result, as its row in the tab says it;
/// then, if the document changed after it, that.
pub(crate) fn tooltip_rows(row: &Row) -> Vec<String> {
    let first = format!("{} · {}", signed_by(&row.signature), lowercase_first(&row.texts.result));
    [first].into_iter().chain(changed_after(row)).collect()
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

impl SignatureList {
    /// The checked signatures and empty fields with a visible spot on `page`, where their
    /// fields are now, in the list's order.
    pub(crate) fn spots_on(&self, page: usize) -> Vec<PageSpot> {
        self.row_ids()
            .filter_map(|row| {
                let spot = self.spot(row).filter(|spot| spot.page == Some(page))?;
                Some(PageSpot { id: SpotId { page, row }, rect: spot.rect?, order: spot.order })
            })
            .collect()
    }
}

impl State {
    /// Does a click on spot `id` do anything? Not on an empty field the document doesn't allow
    /// signing in.
    pub(crate) fn spot_takes_clicks(&self, id: SpotId) -> bool {
        match id.row {
            RowId::Signature(_) => true,
            RowId::EmptyField(_) => self.field_signing_blocked().is_none(),
        }
    }

    /// A click on spot `id`, if it takes one: closes the comment card, committing its typing (a
    /// press from assistive technology doesn't take the field's focus first). Then, on a
    /// signature's, opens the sidebar on the Signatures tab with its row selected, its details
    /// showing, and the list taking the keys, the page not moving; on an empty field's, starts
    /// signing in it.
    pub(crate) fn click_spot(&mut self, id: SpotId, tx: &mut Tx) {
        if !self.spot_takes_clicks(id) {
            return;
        }
        self.commit_and_close_card(tx);
        match id.row {
            RowId::Signature(_) => {
                self.open_signatures(tx);
                self.choose_signature_row(id.row, tx);
            }
            RowId::EmptyField(i) => self.sign_in_field(i, tx),
        }
    }
}

#[cfg(test)]
mod tests {
    use pdfcore::{BrokenReason, CantCheckReason, Signature, SignatureKind, SignatureOutcome};

    use super::*;
    use crate::signature_list::row_texts;
    use crate::signature_list::tests::bare as anna;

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
        assert_eq!(
            tooltip(timestamp)[0],
            "Timestamped by Example TSA · unchanged since timestamping · service not verified"
        );
    }
}
