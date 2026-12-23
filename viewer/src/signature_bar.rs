//! The signature bar (see the glossary: Signature): above a document with at least one
//! signature or document timestamp, pages or form view, below the toolbar. It says the check
//! is under way, then sums it up: if every signature is intact, who signed, that the document is
//! unchanged since (or was changed after the newest), and whether the signers are verified; that
//! one is broken, in the danger look, if any is; else how many can't be checked. Its Signatures
//! button opens the sidebar on the Signatures tab (see `signature_list`); its close button hides
//! it until the document is opened again, a save's check bringing nothing back.
//!
//! It's green only if everything is good: every signer is verified, and nothing follows the newest
//! signature. A document timestamp after that one keeps it from green, as its service isn't
//! verified: whoever changes a document can get one, and so make the change look like part of it.
//! One before it doesn't matter.

use pdfcore::{Signature, SignatureKind, SignatureOutcome};
use rune::Tx;

use crate::sidebar::SidebarTab;
use crate::signature_list::{
    CheckState, LIST, Statement, Symbol, holds_up, in_one_line, is_verified, not_verified, signed_by,
};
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
    /// Every signature is intact, by a verified signer, and nothing follows the newest: green, a
    /// seal with a check mark.
    Good,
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
/// another after it), and whether the signers are verified. A document with only document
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
    let (text, others) = match signed.first() {
        Some(first) => {
            // Other signers, each once: a signer who signed twice is one. One without a name
            // may be anyone, so each counts.
            let mut signers = vec![*first];
            for s in &signed[1..] {
                if !signers.iter().any(|other| is_same_signer(s, other)) {
                    signers.push(s);
                }
            }
            let others = signers.len() - 1;
            let more = match others {
                0 => String::new(),
                1 => " and 1 other".into(),
                n => format!(" and {n} others"),
            };
            (format!("{}{more}", signed_by(first)), others)
        }
        // Only document timestamps: the first's service.
        None => (signatures.first().map_or_else(|| "Timestamped".into(), |first| signed_by(first)), 0),
    };
    let kind = if signed.is_empty() { SignatureKind::DocumentTimestamp } else { SignatureKind::Signature };
    let verified = signed.iter().filter(|s| is_verified(s)).count();
    let all_verified = !signed.is_empty() && verified == signed.len();
    let good = all_verified && signatures.last().is_some_and(|newest| holds_up(newest));
    let check = if good { Symbol::Good } else { Symbol::Check };
    let signers = match (verified, others) {
        _ if signed.is_empty() => not_verified(kind),
        (_, 0) if all_verified => Statement::new("Signer verified", Some(check)),
        _ if all_verified => Statement::new("Signers verified", Some(check)),
        (0, 0) => not_verified(kind),
        (0, _) => Statement::new("Signers not verified", Some(Symbol::Caution)),
        _ => Statement::new("Not all signers verified", Some(Symbol::Caution)),
    };
    let content = if signatures.last().is_some_and(|newest| newest.changed_after) {
        Statement::new(format!("The document was changed after {}", newest_name(signatures)), Some(Symbol::Caution))
    } else {
        Statement::new(format!("Unchanged since {}", newest_name(signatures)), Some(check))
    };
    Bar { text, look: if good { BarLook::Good } else { BarLook::Intact }, statements: vec![content, signers] }
}

/// Are `a` and `b` by the same signer, as far as can be told: of the same name, and with
/// certificates (maybe renewed) that name the same subject and issuer? Never one who's verified and
/// one who isn't, whom that name may not belong to.
fn is_same_signer(a: &Signature, b: &Signature) -> bool {
    let names = |s: &Signature| s.certificate.as_ref().map(|c| (c.subject.clone(), c.issuer.clone()));
    a.signer.is_some() && a.signer == b.signer && names(a) == names(b) && is_verified(a) == is_verified(b)
}

/// What the bar calls the newest of `signatures`, since which the document is unchanged or not:
/// with several "the last signature", as it may well have changed after an earlier one.
fn newest_name(signatures: &[&Signature]) -> &'static str {
    let timestamp = signatures.last().is_some_and(|s| s.kind == SignatureKind::DocumentTimestamp);
    match (signatures.len() > 1, timestamp) {
        (false, false) => "signing",
        (false, true) => "timestamping",
        (true, false) => "the last signature",
        (true, true) => "the last timestamp",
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
    use pdfcore::{
        BrokenReason, CantCheckReason, NotVerifiedReason, SignatureFormat, SignerCertificate, TrustedThrough,
        Verification,
    };

    use super::*;

    /// An intact signature by `signer`, with nothing else.
    fn by(signer: &str) -> Signature {
        Signature {
            kind: SignatureKind::Signature,
            certifying: false,
            outcome: SignatureOutcome::Intact,
            changed_after: false,
            signer: Some(signer.into()),
            verification: Some(Verification::NotVerified { reason: NotVerifiedReason::SelfSigned }),
            to_trust: None,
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
        Signature { kind: SignatureKind::DocumentTimestamp, verification: None, ..by(service) }
    }

    /// An intact signature by `signer`, whom a trusted certificate verifies.
    fn verified(signer: &str) -> Signature {
        Signature { verification: Some(Verification::Verified { through: TrustedThrough::Signer }), ..by(signer) }
    }

    /// `s`, but it can't be checked.
    fn cant_check(s: Signature) -> Signature {
        Signature { outcome: SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed }, ..s }
    }

    /// The bar summing up `signatures`.
    fn summary(signatures: Vec<Signature>) -> Bar {
        super::summary(&signatures.iter().collect::<Vec<_>>())
    }

    /// The bar saying `who` made the signatures, all intact, then `content` and `signers`.
    fn intact(who: &str, content: (&str, Symbol), signers: (&str, Symbol)) -> Bar {
        let statement = |(text, symbol): (&str, Symbol)| Statement::new(text, Some(symbol));
        Bar { text: who.into(), look: BarLook::Intact, statements: vec![statement(content), statement(signers)] }
    }

    const SINCE_SIGNING: (&str, Symbol) = ("Unchanged since signing", Symbol::Check);
    const SINCE_LAST: (&str, Symbol) = ("Unchanged since the last signature", Symbol::Check);
    const SINCE_TIMESTAMP: (&str, Symbol) = ("Unchanged since the last timestamp", Symbol::Check);
    const NOT_VERIFIED: (&str, Symbol) = ("Signer not verified", Symbol::Caution);
    const NONE_VERIFIED: (&str, Symbol) = ("Signers not verified", Symbol::Caution);

    /// `s`, with the document changed after it.
    fn changed_after(s: Signature) -> Signature {
        Signature { changed_after: true, ..s }
    }

    #[test]
    fn all_intact_names_the_first_signer_and_counts_the_other_signers() {
        assert_eq!(summary(vec![by("Anna")]), intact("Signed by Anna", SINCE_SIGNING, NOT_VERIFIED));
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), timestamp("TSA")]),
            intact("Signed by Anna and 1 other", SINCE_TIMESTAMP, NONE_VERIFIED),
            "a document timestamp isn't a signer"
        );
        assert_eq!(
            summary(vec![by("Anna"), by("Ben"), by("Anna"), by("Cleo"), by("Ben")]),
            intact("Signed by Anna and 2 others", SINCE_LAST, NONE_VERIFIED),
            "each signer once"
        );
        let unknown = || Signature { signer: None, ..by("") };
        assert_eq!(
            summary(vec![by("Anna"), unknown(), unknown()]),
            intact("Signed by Anna and 2 others", SINCE_LAST, NONE_VERIFIED),
            "signers without a name may be anyone: each counts"
        );
        assert_eq!(
            summary(vec![unknown(), unknown()]),
            intact("Signed by an unknown signer and 1 other", SINCE_LAST, NONE_VERIFIED)
        );
        assert_eq!(summary(vec![unknown()]), intact("Signed by an unknown signer", SINCE_SIGNING, NOT_VERIFIED));
    }

    #[test]
    fn signers_of_the_same_name_are_told_apart_by_their_certificates() {
        let with = |organization: &str, serial_number: &str| {
            let certificate = SignerCertificate {
                subject: format!("CN=Anna,O={organization}"),
                issuer: "CN=Example CA".into(),
                valid_from: std::time::UNIX_EPOCH,
                valid_to: std::time::UNIX_EPOCH,
                serial_number: serial_number.into(),
            };
            Signature { certificate: Some(certificate), ..verified("Anna") }
        };
        let text = |second| summary(vec![changed_after(with("Example", "01")), second]).text;
        assert_eq!(text(with("Example", "02")), "Signed by Anna", "renewed");
        assert_eq!(text(with("Other", "01")), "Signed by Anna and 1 other");
    }

    #[test]
    fn a_certifying_first_signature_certifies() {
        let certifying = Signature { certifying: true, ..by("Anna") };
        assert_eq!(
            summary(vec![certifying, by("Ben")]),
            intact("Certified by Anna and 1 other", SINCE_LAST, NONE_VERIFIED)
        );
    }

    #[test]
    fn only_document_timestamps_name_their_service() {
        let timestamped = |content| intact("Timestamped by TSA", content, ("Service not verified", Symbol::Caution));
        assert_eq!(summary(vec![timestamp("TSA")]), timestamped(("Unchanged since timestamping", Symbol::Check)));
        assert_eq!(summary(vec![changed_after(timestamp("TSA")), timestamp("Other")]), timestamped(SINCE_TIMESTAMP));
        assert_eq!(
            summary(vec![changed_after(timestamp("TSA"))]),
            timestamped(("The document was changed after timestamping", Symbol::Caution))
        );
    }

    #[test]
    fn with_several_it_says_the_document_is_unchanged_since_the_last_or_changed_after_it() {
        let content = |signatures| {
            let bar = summary(signatures);
            (bar.statements[0].text.clone(), bar.statements[0].symbol.unwrap())
        };
        let says = |(text, symbol): (&str, Symbol)| (text.to_string(), symbol);
        let anna = || changed_after(by("Anna"));
        // Another one always comes after an earlier one, so that one's later changes don't count.
        assert_eq!(content(vec![anna(), by("Anna")]), says(SINCE_LAST));
        assert_eq!(content(vec![anna(), timestamp("TSA")]), says(SINCE_TIMESTAMP));
        assert_eq!(content(vec![changed_after(timestamp("TSA")), by("Anna")]), says(SINCE_LAST));
        let changed = |after: &str| (format!("The document was changed after {after}"), Symbol::Caution);
        assert_eq!(content(vec![anna()]), changed("signing"));
        assert_eq!(content(vec![anna(), changed_after(by("Ben"))]), changed("the last signature"));
        assert_eq!(content(vec![anna(), changed_after(timestamp("TSA"))]), changed("the last timestamp"));
        // Where it can't say that it's unchanged anyway, later changes are left to the tab.
        assert_eq!(summary(vec![changed_after(cant_check(by("Anna")))]).statements, []);
    }

    /// The look of the bar over `signatures`, and what it says of the signers.
    fn signers(signatures: Vec<Signature>) -> (BarLook, String, Symbol) {
        let bar = summary(signatures);
        let Statement { text, symbol } = bar.statements[1].clone();
        (bar.look, text, symbol.unwrap())
    }

    #[test]
    fn its_green_if_every_signer_is_verified_and_nothing_follows_the_newest_signature() {
        let good = |text: &str| (BarLook::Good, text.to_string(), Symbol::Good);
        assert_eq!(signers(vec![verified("Anna")]), good("Signer verified"));
        let bar = summary(vec![verified("Anna")]);
        assert_eq!(bar.statements[0], Statement::new("Unchanged since signing", Some(Symbol::Good)));
        let anna = || changed_after(verified("Anna"));
        assert_eq!(signers(vec![anna(), verified("Ben")]), good("Signers verified"));
        assert_eq!(signers(vec![anna(), verified("Anna")]), good("Signer verified"), "one who signed twice");
        // A timestamp before the newest signature, which signed it too, doesn't matter.
        assert_eq!(signers(vec![changed_after(timestamp("TSA")), verified("Anna")]), good("Signer verified"));
    }

    #[test]
    fn its_not_green_with_a_signer_not_verified_or_anything_after_the_newest_signature() {
        let not = |text: &str, symbol| (BarLook::Intact, text.to_string(), symbol);
        let anna = || changed_after(verified("Anna"));
        assert_eq!(signers(vec![anna()]), not("Signer verified", Symbol::Check));
        // Anyone can change the document after Anna and have a service timestamp the result.
        let timestamped = summary(vec![anna(), timestamp("TSA")]);
        assert_eq!(timestamped, intact("Signed by Anna", SINCE_TIMESTAMP, ("Signer verified", Symbol::Check)));
        for mixed in [vec![anna(), by("Ben")], vec![changed_after(by("Ben")), verified("Anna")]] {
            assert_eq!(signers(mixed), not("Not all signers verified", Symbol::Caution));
        }
        // Someone else who calls themselves Anna.
        let claims = ("Not all signers verified", Symbol::Caution);
        assert_eq!(summary(vec![anna(), by("Anna")]), intact("Signed by Anna and 1 other", SINCE_LAST, claims));
        let broken = Signature { outcome: SignatureOutcome::Broken { reason: BrokenReason::Changed }, ..by("Ben") };
        assert_eq!(summary(vec![anna(), broken]).look, BarLook::Broken);
        assert_eq!(summary(vec![anna(), cant_check(by("Ben"))]).look, BarLook::CantCheck);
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
