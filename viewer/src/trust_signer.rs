//! "Trust this certificate…" in the expanded row of a signature (see `signature_list`): trusting
//! its signer's certificate, which the reader has confirmed with them some other way. It's for
//! intact signatures whose signer isn't verified, where that would verify them
//! ([`pdfcore::Signature::to_trust`]), and asks first, as an import in the Settings does (see
//! `settings_dialog`).
//!
//! The certificate is trusted as a signer's (see `trusted`), even if it's a CA's: it verifies the
//! signatures made with it, not those with one it may have issued. The Settings list it, and remove
//! it again.

use pdfcore::TrustedCertificate;
use rune::Tx;

use crate::failure_toast::ToastContent;
use crate::overlays::Modal;
use crate::signature_list::LIST;
use crate::state::State;
use crate::trusted;

impl State {
    /// Asks whether to trust `certificate`, a signer's, after committing any typing: that may ask to
    /// repair the document first. Without a folder for it, says so instead.
    pub(crate) fn ask_to_trust_signer(&mut self, certificate: TrustedCertificate, tx: &mut Tx) {
        let again = certificate.clone();
        if self.typing_asks_to_repair(move |s, tx| s.ask_to_trust_signer(again, tx)) || !self.commit_typing(tx) {
            return;
        }
        if self.settings_file.is_none() {
            return self.show_trust_error("There's no folder for it without a home folder.".into());
        }
        self.overlays.show(Modal::TrustSigner(Box::new(certificate)));
    }

    /// The question's Cancel: nothing changes.
    pub(crate) fn cancel_trust_signer(&mut self) {
        self.overlays.close_trust_signer();
    }

    /// The question's "Trust": trusts the certificate from now on, and checks the document's
    /// signatures again. The list has the keys after it, as the button that asked goes.
    pub(crate) fn confirm_trust_signer(&mut self, tx: &mut Tx) {
        let Some(certificate) = self.overlays.close_trust_signer() else { return };
        let Some(folder) = self.settings_file.as_deref().map(trusted::folder) else { return };
        match trusted::add(&certificate, &folder) {
            Ok(()) => {
                if matches!(&self.failure_toast, Some(t) if matches!(t.content, ToastContent::Trust(_))) {
                    self.failure_toast = None;
                }
            }
            Err(e) => self.show_trust_error(format!("{}: {e}.", certificate.name())),
        }
        tx.focus(LIST, tx.by_keys());
        // Also after a failure: the folder may have changed since the last check.
        self.recheck_signatures();
    }
}
