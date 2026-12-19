//! The open document's empty signature fields (see the glossary: Signature field), as the
//! signature list's last rows (see `signature_list`) and as spots on their pages (see
//! `signature_spots`), and starting to sign in one: with "Sign…" in its expanded row, Enter on
//! the row, or a click on its spot. Where the document doesn't allow that (see `read_only`), the
//! button is disabled, the row and the spot's tooltip say why, and Enter and the click do
//! nothing.
//!
//! They're read without a check, as the document opens and after every edit, so they show at
//! once and follow the pages.

use pdfcore::{EmptySignatureField, SignaturePlace, SignatureSpot};
use rune::Tx;

use crate::read_only::Action;
use crate::state::State;

/// What an empty signature field is called, as a row's title and to assistive technology.
pub(crate) const TITLE: &str = "Empty signature field";
/// What a click on one does, where the document allows signing in it.
pub(crate) const CLICK_TO_SIGN: &str = "click to sign";

/// Its field and page, as a row says them under its title: "NAME · page N", without the page
/// if it's on none.
pub(crate) fn place_line(spot: &SignatureSpot) -> String {
    let field = if spot.field.is_empty() { "Field without a name" } else { &spot.field };
    match spot.page {
        Some(page) => format!("{field} · page {}", page + 1),
        None => field.to_string(),
    }
}

/// What assistive technology reads as a row's name: all it says.
pub(crate) fn row_name(spot: &SignatureSpot) -> String {
    format!("{TITLE} · {}", place_line(spot))
}

/// What assistive technology reads as a spot's name: which field it is, its page being known.
pub(crate) fn spot_name(spot: &SignatureSpot) -> String {
    match spot.field.as_str() {
        "" => TITLE.to_string(),
        field => format!("{TITLE} {field}"),
    }
}

/// A spot's tooltip: that a click signs, or why the document doesn't allow it (`blocked`).
pub(crate) fn tooltip(blocked: Option<&str>) -> String {
    blocked.map_or_else(|| format!("{TITLE}: {CLICK_TO_SIGN}"), str::to_string)
}

impl State {
    /// Why the open document's empty signature fields can't be signed in; None if they can (or
    /// without a document).
    pub(crate) fn field_signing_blocked(&self) -> Option<&'static str> {
        self.doc.as_ref()?.block_reason(Action::SignInEmptyField)
    }

    /// Starts signing in the empty signature field at `i`, if the document allows it. Until the
    /// Sign dialog is there, this only notes where the signature would go.
    pub(crate) fn sign_in_field(&mut self, i: usize, _tx: &mut Tx) {
        if self.field_signing_blocked().is_some() {
            return;
        }
        let Some(EmptySignatureField { spot, .. }) = self.signature_list.empty_fields().get(i) else { return };
        self.signing = Some(SignaturePlace::EmptyField { field: spot.field.clone(), field_order: spot.field_order });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_without_a_name_or_page_says_so_or_leaves_it_out() {
        let spot =
            |field: &str, page| SignatureSpot { field: field.into(), field_order: 0, page, rect: None, order: None };
        assert_eq!(row_name(&spot("Buyer", Some(0))), "Empty signature field · Buyer · page 1");
        assert_eq!(row_name(&spot("Buyer", None)), "Empty signature field · Buyer");
        assert_eq!(row_name(&spot("", Some(2))), "Empty signature field · Field without a name · page 3");
        assert_eq!(spot_name(&spot("Buyer", Some(0))), "Empty signature field Buyer");
        assert_eq!(spot_name(&spot("", Some(0))), "Empty signature field");
    }
}
