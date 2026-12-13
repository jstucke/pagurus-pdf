//! The signature bar (see the glossary: Signature): above a document with at least one
//! signature or document timestamp, pages or form view, below the toolbar. It says the check
//! is under way, then sums it up: who signed, if every signature is intact; that one is broken,
//! in the warning look, if any is; else how many can't be checked. Its Signatures button opens
//! the sidebar on the Signatures tab (see `signature_list`); its close button hides it until
//! the document is opened again, a save's check bringing nothing back.
//!
//! Nothing here shows green or a check mark: an intact signature's signer isn't verified.

use pdfcore::{Signature, SignatureKind, SignatureOutcome};
use rune::Tx;

use crate::sidebar::SidebarTab;
use crate::signature_list::{CheckState, LIST};
use crate::state::State;

/// What the bar says while the check is under way.
pub(crate) const CHECKING: &str = "Checking signatures…";
/// What it says when any signature is broken.
pub(crate) const BROKEN: &str = "At least one signature is broken: the document was changed or damaged after signing";
/// What it says when the check itself failed.
pub(crate) const FAILED: &str = "The signatures couldn't be checked";

/// How the bar looks, besides what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarLook {
    /// The check is under way: no icon.
    Checking,
    /// Every signature is intact: a seal, in the text's color.
    Intact,
    /// At least one is broken: the warning icon and color.
    Broken,
    /// None is broken, but one can't be checked, or the check failed: a question mark.
    CantCheck,
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bar {
    pub(crate) text: String,
    pub(crate) look: BarLook,
}

/// The bar summing up `signatures`, the open document's, oldest first: one broken makes the
/// whole broken; else one that can't be checked is counted; else all are intact, and it names
/// the first signer ("Certified by" when the first signature certifies), with how many other
/// signers there are. A document with only document timestamps names the first timestamp's
/// service.
pub(crate) fn summary(signatures: &[&Signature]) -> Bar {
    let count = |f: fn(&SignatureOutcome) -> bool| signatures.iter().filter(|s| f(&s.outcome)).count();
    if count(|o| matches!(o, SignatureOutcome::Broken { .. })) > 0 {
        return Bar { text: BROKEN.into(), look: BarLook::Broken };
    }
    let unchecked = count(|o| matches!(o, SignatureOutcome::CantCheck { .. }));
    if unchecked > 0 {
        let what = if unchecked == 1 { "signature" } else { "signatures" };
        return Bar { text: format!("Signed · {unchecked} {what} can't be checked"), look: BarLook::CantCheck };
    }
    let signed: Vec<&Signature> = signatures.iter().copied().filter(|s| s.kind == SignatureKind::Signature).collect();
    let text = match signed.first() {
        Some(first) => {
            let verb = if first.certifying { "Certified" } else { "Signed" };
            let name = first.signer.as_deref().unwrap_or("an unknown signer");
            // Other signers, each once: a signer who signed twice is one.
            let mut others: Vec<Option<&str>> = Vec::new();
            for s in &signed[1..] {
                let signer = s.signer.as_deref();
                if signer != first.signer.as_deref() && !others.contains(&signer) {
                    others.push(signer);
                }
            }
            let others = match others.len() {
                0 => String::new(),
                1 => " and 1 other".into(),
                n => format!(" and {n} others"),
            };
            format!("{verb} by {name}{others} · unchanged since signing · signer not verified")
        }
        None => {
            let service = signatures.first().and_then(|s| s.signer.as_deref());
            let by = service.map(|s| format!(" by {s}")).unwrap_or_default();
            format!("Timestamped{by} · unchanged since timestamping · service not verified")
        }
    };
    Bar { text, look: BarLook::Intact }
}

impl State {
    /// The bar above the document, if it shows: the document has a signature or document
    /// timestamp (as found without a check, until the check says), and the reader didn't
    /// close it since opening it.
    pub(crate) fn signature_bar(&self) -> Option<Bar> {
        let list = &self.signature_list;
        if self.doc.is_none() || list.bar_closed() {
            return None;
        }
        match list.checked() {
            CheckState::Checking if list.has_spots() => Some(Bar { text: CHECKING.into(), look: BarLook::Checking }),
            CheckState::Failed if list.has_spots() => Some(Bar { text: FAILED.into(), look: BarLook::CantCheck }),
            CheckState::Done(rows) if !rows.is_empty() => {
                let signatures: Vec<&Signature> = rows.iter().map(|r| &r.signature).collect();
                Some(summary(&signatures))
            }
            _ => None,
        }
    }

    /// The bar's Signatures button: opens the sidebar on the Signatures tab, the list taking
    /// the keys.
    pub(crate) fn open_signatures(&mut self, tx: &mut Tx) {
        if self.doc.is_none() {
            return;
        }
        if !self.sidebar_open {
            self.toggle_sidebar(tx);
        }
        self.choose_sidebar_tab(SidebarTab::Signatures, tx);
        tx.focus(LIST, false);
    }

    /// The bar's close button: hides it until the document is opened again.
    pub(crate) fn close_signature_bar(&mut self) {
        self.signature_list.close_bar();
    }
}

#[cfg(test)]
mod tests {
    use pdfcore::{BrokenReason, CantCheckReason, SignatureFormat};

    use super::*;

    fn by(signer: &str) -> Signature {
        Signature {
            kind: SignatureKind::Signature,
            certifying: false,
            outcome: SignatureOutcome::Intact,
            changed_after: false,
            signer: Some(signer.into()),
            time: None,
            reason: None,
            location: None,
            contact: None,
            certificate: None,
            format: SignatureFormat { sub_filter: String::new(), digest: None, key: None },
            field: String::new(),
            field_order: 0,
            page: None,
            rect: None,
        }
    }

    fn timestamp(service: &str) -> Signature {
        Signature { kind: SignatureKind::DocumentTimestamp, ..by(service) }
    }

    /// The bar summing up `signatures`.
    fn summary(signatures: Vec<Signature>) -> Bar {
        super::summary(&signatures.iter().collect::<Vec<_>>())
    }

    fn intact(text: &str) -> Bar {
        Bar { text: text.into(), look: BarLook::Intact }
    }

    #[test]
    fn all_intact_names_the_first_signer_and_counts_the_other_signers() {
        assert_eq!(summary(vec![by("Anna")]), intact("Signed by Anna · unchanged since signing · signer not verified"));
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), timestamp("TSA")]),
            intact("Signed by Anna and 1 other · unchanged since signing · signer not verified"),
            "a document timestamp isn't a signer"
        );
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), by("Anna"), by("Cleo"), by("Ben")]),
            intact("Signed by Anna and 2 others · unchanged since signing · signer not verified"),
            "each signer once"
        );
        let unknown = Signature { signer: None, ..by("") };
        assert_eq!(
            summary(vec![unknown]),
            intact("Signed by an unknown signer · unchanged since signing · signer not verified")
        );
    }

    #[test]
    fn a_certifying_first_signature_certifies() {
        let certifying = Signature { certifying: true, ..by("Anna") };
        assert_eq!(
            summary(vec![certifying, by("Ben")]),
            intact("Certified by Anna and 1 other · unchanged since signing · signer not verified")
        );
    }

    #[test]
    fn only_document_timestamps_name_their_service() {
        assert_eq!(
            summary(vec![timestamp("TSA"), timestamp("Other TSA")]),
            intact("Timestamped by TSA · unchanged since timestamping · service not verified")
        );
    }

    #[test]
    fn one_broken_signature_makes_the_bar_a_warning_whatever_the_others_are() {
        let broken = Signature { outcome: SignatureOutcome::Broken { reason: BrokenReason::Changed }, ..by("Ben") };
        let unchecked =
            Signature { outcome: SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed }, ..by("Cleo") };
        assert_eq!(summary(vec![by("Anna"), unchecked, broken]), Bar { text: BROKEN.into(), look: BarLook::Broken });
    }

    #[test]
    fn else_signatures_that_cant_be_checked_are_counted() {
        let unchecked =
            || Signature { outcome: SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed }, ..by("Cleo") };
        let bar = |text: &str| Bar { text: text.into(), look: BarLook::CantCheck };
        assert_eq!(summary(vec![by("Anna"), unchecked()]), bar("Signed · 1 signature can't be checked"));
        assert_eq!(
            summary(vec![unchecked(), timestamp("TSA"), unchecked()]),
            bar("Signed · 2 signatures can't be checked")
        );
    }
}
