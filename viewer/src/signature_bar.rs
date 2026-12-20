//! The signature bar (see the glossary: Signature): above a document with at least one
//! signature or document timestamp, pages or form view, below the toolbar. It says the check
//! is under way, then sums it up: if every signature is intact, who signed, that the document is
//! unchanged since (or was changed after the newest), and that the signer isn't verified; that
//! one is broken, in the danger look, if any is; else how many can't be checked. Its Signatures
//! button opens the sidebar on the Signatures tab (see `signature_list`); its close button hides
//! it until the document is opened again, a save's check bringing nothing back.
//!
//! A check mark stands beside "Unchanged since signing" alone, never beside who signed, and
//! nothing is green: an intact signature's signer isn't verified.

use pdfcore::{Signature, SignatureKind, SignatureOutcome};
use rune::Tx;

use crate::sidebar::SidebarTab;
use crate::signature_list::{CheckState, LIST, Statement, Symbol, in_one_line, not_verified, signed_by, unchanged};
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
    /// At least one is broken: the broken icon, in the danger colors.
    Broken,
    /// None is broken, but one can't be checked, or the check failed: a question mark.
    CantCheck,
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bar {
    /// What it says first: who signed, or all there is to say.
    pub(crate) text: String,
    /// How it looks: its icon and colors.
    pub(crate) look: BarLook,
    /// What it says after that, if every signature is intact, each with its symbol.
    pub(crate) statements: Vec<Statement>,
}

impl Bar {
    /// The bar that says only `text`.
    fn saying(text: impl Into<String>, look: BarLook) -> Bar {
        Bar { text: text.into(), look, statements: Vec::new() }
    }

    /// All it says, in one line, as assistive technology reads it.
    pub(crate) fn said(&self) -> String {
        in_one_line(&self.text, &self.statements)
    }
}

/// The bar summing up `signatures`, the open document's, oldest first: one broken makes the
/// whole broken; else the signatures and document timestamps that can't be checked are
/// counted, each kind on its own; else all are intact, and it names the first signer
/// ("Certified by" when the first signature certifies), with how many other signers there are,
/// says whether the document changed after the newest of `signatures` (an earlier one always has
/// another after it), and that the signer isn't verified. A document with only document
/// timestamps names the first timestamp's service. Only where all are intact does it speak of
/// later changes, as only there would it say "Unchanged since signing"; the tab always does.
pub(crate) fn summary(signatures: &[&Signature]) -> Bar {
    if signatures.iter().any(|s| matches!(s.outcome, SignatureOutcome::Broken { .. })) {
        return Bar::saying(BROKEN, BarLook::Broken);
    }
    let unchecked = |kind| {
        let n = signatures.iter().filter(|s| s.kind == kind && matches!(s.outcome, SignatureOutcome::CantCheck { .. }));
        n.count()
    };
    let (signatures_unchecked, timestamps_unchecked) =
        (unchecked(SignatureKind::Signature), unchecked(SignatureKind::DocumentTimestamp));
    if signatures_unchecked + timestamps_unchecked > 0 {
        let of = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
        let which: Vec<String> = [
            of(signatures_unchecked, "signature", "signatures"),
            of(timestamps_unchecked, "document timestamp", "document timestamps"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let signed = signatures.iter().any(|s| s.kind == SignatureKind::Signature);
        let verb = if signed { "Signed" } else { "Timestamped" };
        let text = format!("{verb} · {} can't be checked", which.join(" and "));
        return Bar::saying(text, BarLook::CantCheck);
    }
    let signed: Vec<&Signature> = signatures.iter().copied().filter(|s| s.kind == SignatureKind::Signature).collect();
    let text = match signed.first() {
        Some(first) => {
            // Other signers, each once: a signer who signed twice is one. One without a name
            // may be anyone, so each counts.
            let mut named: Vec<&str> = first.signer.as_deref().into_iter().collect();
            let mut others = 0;
            for s in &signed[1..] {
                match s.signer.as_deref() {
                    Some(signer) if named.contains(&signer) => {}
                    Some(signer) => {
                        named.push(signer);
                        others += 1;
                    }
                    None => others += 1,
                }
            }
            let others = match others {
                0 => String::new(),
                1 => " and 1 other".into(),
                n => format!(" and {n} others"),
            };
            format!("{}{others}", signed_by(first))
        }
        // Only document timestamps: the first's service.
        None => signatures.first().map_or_else(|| "Timestamped".into(), |first| signed_by(first)),
    };
    let kind = if signed.is_empty() { SignatureKind::DocumentTimestamp } else { SignatureKind::Signature };
    let content = if signatures.last().is_some_and(|newest| newest.changed_after) {
        Statement::new(changed_since(kind), Some(Symbol::Caution))
    } else {
        Statement::new(unchanged(kind), Some(Symbol::Check))
    };
    Bar { text, look: BarLook::Intact, statements: vec![content, not_verified(kind)] }
}

/// What the bar says when the document changed after its newest signature, or document timestamp
/// if it has no others.
fn changed_since(kind: SignatureKind) -> &'static str {
    match kind {
        SignatureKind::Signature => "The document was changed after signing",
        SignatureKind::DocumentTimestamp => "The document was changed after timestamping",
    }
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
            CheckState::Checking if list.has_spots() => Some(Bar::saying(CHECKING, BarLook::Checking)),
            CheckState::Failed if list.has_spots() => Some(Bar::saying(FAILED, BarLook::CantCheck)),
            CheckState::Done(rows) if !rows.is_empty() => {
                let signatures: Vec<&Signature> = rows.iter().map(|r| &r.signature).collect();
                Some(summary(&signatures))
            }
            _ => None,
        }
    }

    /// The bar's Signatures button: opens the sidebar on the Signatures tab, the list taking
    /// the keys (the comment card's field gives them up too, so as not to take them back as it
    /// shows again, see `comment_list`).
    pub(crate) fn open_signatures(&mut self, tx: &mut Tx) {
        if self.doc.is_none() {
            return;
        }
        if !self.sidebar_open {
            self.toggle_sidebar(tx);
        }
        self.choose_sidebar_tab(SidebarTab::Signatures, tx);
        self.card_text.focused = false;
        tx.focus(LIST, false);
    }

    /// The bar's close button: hides it until the document is opened again. The keys go back
    /// to the document, not to whatever is next to the button that goes.
    pub(crate) fn close_signature_bar(&mut self, tx: &mut Tx) {
        self.signature_list.close_bar();
        tx.blur();
    }
}

#[cfg(test)]
mod tests {
    use pdfcore::{BrokenReason, CantCheckReason, SignatureFormat};

    use super::*;

    /// An intact signature by `signer`, with nothing else.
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

    /// An intact document timestamp from `service`.
    fn timestamp(service: &str) -> Signature {
        Signature { kind: SignatureKind::DocumentTimestamp, ..by(service) }
    }

    /// `s`, but it can't be checked.
    fn cant_check(s: Signature) -> Signature {
        Signature { outcome: SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed }, ..s }
    }

    /// The bar summing up `signatures`.
    fn summary(signatures: Vec<Signature>) -> Bar {
        super::summary(&signatures.iter().collect::<Vec<_>>())
    }

    /// The bar of intact signatures naming `who` made them, the newest with nothing after it.
    fn intact(who: &str) -> Bar {
        Bar {
            text: who.into(),
            look: BarLook::Intact,
            statements: vec![
                Statement::new("Unchanged since signing", Some(Symbol::Check)),
                Statement::new("Signer not verified", Some(Symbol::Caution)),
            ],
        }
    }

    /// `s`, with the document changed after it.
    fn changed_after(s: Signature) -> Signature {
        Signature { changed_after: true, ..s }
    }

    #[test]
    fn all_intact_names_the_first_signer_and_counts_the_other_signers() {
        assert_eq!(summary(vec![by("Anna")]), intact("Signed by Anna"));
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), timestamp("TSA")]),
            intact("Signed by Anna and 1 other"),
            "a document timestamp isn't a signer"
        );
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), by("Anna"), by("Cleo"), by("Ben")]),
            intact("Signed by Anna and 2 others"),
            "each signer once"
        );
        let unknown = || Signature { signer: None, ..by("") };
        assert_eq!(
            summary(vec![by("Anna"), unknown(), unknown()]),
            intact("Signed by Anna and 2 others"),
            "signers without a name may be anyone: each counts"
        );
        assert_eq!(summary(vec![unknown(), unknown()]), intact("Signed by an unknown signer and 1 other"));
        assert_eq!(summary(vec![unknown()]), intact("Signed by an unknown signer"));
    }

    #[test]
    fn a_certifying_first_signature_certifies() {
        let certifying = Signature { certifying: true, ..by("Anna") };
        assert_eq!(summary(vec![certifying, by("Ben")]), intact("Certified by Anna and 1 other"));
    }

    #[test]
    fn only_document_timestamps_name_their_service() {
        let timestamped = |first| Bar {
            text: "Timestamped by TSA".into(),
            look: BarLook::Intact,
            statements: vec![first, Statement::new("Service not verified", Some(Symbol::Caution))],
        };
        assert_eq!(
            summary(vec![changed_after(timestamp("TSA")), timestamp("Other TSA")]),
            timestamped(Statement::new("Unchanged since timestamping", Some(Symbol::Check)))
        );
        assert_eq!(
            summary(vec![changed_after(timestamp("TSA"))]),
            timestamped(Statement::new("The document was changed after timestamping", Some(Symbol::Caution)))
        );
    }

    #[test]
    fn a_document_changed_after_its_newest_signature_says_so_in_place_of_unchanged() {
        let changed = Bar {
            statements: vec![
                Statement::new("The document was changed after signing", Some(Symbol::Caution)),
                Statement::new("Signer not verified", Some(Symbol::Caution)),
            ],
            ..intact("Signed by Anna")
        };
        assert_eq!(summary(vec![changed_after(by("Anna"))]), changed);
        assert_eq!(
            summary(vec![changed_after(by("Anna")), changed_after(timestamp("TSA"))]),
            changed,
            "a timestamp can be the newest"
        );
        // Another signature always comes after an earlier one, so that one doesn't count.
        assert_eq!(summary(vec![changed_after(by("Anna")), by("Anna")]), intact("Signed by Anna"));
        assert_eq!(summary(vec![changed_after(by("Anna")), timestamp("TSA")]), intact("Signed by Anna"));
        // Where it can't say "Unchanged since signing" anyway, later changes are left to the tab.
        assert_eq!(summary(vec![changed_after(cant_check(by("Anna")))]).statements, []);
    }

    #[test]
    fn assistive_technology_hears_the_bar_as_one_sentence() {
        assert_eq!(summary(vec![by("Anna")]).said(), "Signed by Anna · unchanged since signing · signer not verified");
        assert_eq!(summary(vec![cant_check(by("Anna"))]).said(), "Signed · 1 signature can't be checked");
    }

    #[test]
    fn one_broken_signature_makes_the_bar_say_so_whatever_the_others_are() {
        let broken = Signature { outcome: SignatureOutcome::Broken { reason: BrokenReason::Changed }, ..by("Ben") };
        assert_eq!(
            summary(vec![by("Anna"), cant_check(by("Cleo")), broken]),
            Bar { text: BROKEN.into(), look: BarLook::Broken, statements: vec![] }
        );
    }

    #[test]
    fn else_signatures_and_document_timestamps_that_cant_be_checked_are_counted_each_as_what_it_is() {
        let bar = |text: &str| Bar { text: text.into(), look: BarLook::CantCheck, statements: vec![] };
        assert_eq!(summary(vec![by("Anna"), cant_check(by("Cleo"))]), bar("Signed · 1 signature can't be checked"));
        assert_eq!(
            summary(vec![cant_check(by("Anna")), timestamp("TSA"), cant_check(by("Cleo"))]),
            bar("Signed · 2 signatures can't be checked")
        );
        assert_eq!(
            summary(vec![by("Anna"), cant_check(timestamp("TSA"))]),
            bar("Signed · 1 document timestamp can't be checked"),
            "a document timestamp isn't a signature"
        );
        assert_eq!(
            summary(vec![cant_check(by("Anna")), cant_check(timestamp("TSA")), cant_check(timestamp("TSA"))]),
            bar("Signed · 1 signature and 2 document timestamps can't be checked")
        );
        assert_eq!(
            summary(vec![cant_check(timestamp("TSA"))]),
            bar("Timestamped · 1 document timestamp can't be checked"),
            "nothing signed"
        );
    }
}
