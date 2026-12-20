//! Signing. A [`SigningIdentity`] is what a signature is made with: a certificate and the private
//! key that goes with it (see "Signing identity" in the glossary); [`p12::open`] reads one from a
//! .p12 file. Whatever signs a document knows only the interface, not where the key is kept or
//! what unlocked it, so that a smart card can be another one.
//!
//! [`sign`] signs a document with one, appending one incremental update (`document.rs`) with a
//! signature as PAdES has it, its CMS made in `cms.rs` and what it looks like on its page in
//! `appearance.rs`. Which signatures a document allows is in `allowed.rs`.

mod allowed;
mod appearance;
mod ber;
mod cms;
mod document;
pub mod p12;

use std::fmt;

use der::Decode;
use x509_cert::Certificate;

use crate::signatures::{self, SignerCertificate};

pub(crate) use allowed::may_sign;
pub use allowed::{CantSign, MaySign};
pub use document::{SignError, SignaturePlace, SigningDetails, save_and_sign, sign};

/// A certificate and the private key that signs with it.
pub trait SigningIdentity {
    /// Its certificates as DER: the signer's own first, then those the identity carries along
    /// (its issuers', usually).
    fn certificates(&self) -> &[Vec<u8>];

    /// How it signs.
    fn algorithm(&self) -> SigningAlgorithm;

    /// The signature of `bytes` (the bytes themselves, not their digest) by
    /// [`SigningIdentity::algorithm`]: RSA's as long as the key, ECDSA's in DER.
    fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SigningError>;
}

/// Who signs with a signing identity, as its own certificate says (nothing of it is verified).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentitySigner {
    /// Their name, as the check of a signature made with it gives it ([`crate::Signature::signer`]).
    pub name: Option<String>,
    pub certificate: SignerCertificate,
}

/// Who signs with `identity`; None if its certificate can't be read.
pub fn identity_signer(identity: &dyn SigningIdentity) -> Option<IdentitySigner> {
    let certificate = Certificate::from_der(identity.certificates().first()?).ok()?;
    let name = signatures::signer_name(&certificate);
    Some(IdentitySigner { name, certificate: signatures::certificate_details(&certificate) })
}

/// A signature algorithm with its digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningAlgorithm {
    /// RSA, PKCS#1 v1.5, with SHA-256.
    RsaSha256,
    /// ECDSA on P-256 with SHA-256.
    EcdsaP256Sha256,
    /// ECDSA on P-384 with SHA-384.
    EcdsaP384Sha384,
}

/// Why an identity couldn't sign, as its key (or what holds it) says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningError(pub String);

impl fmt::Display for SigningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Couldn't sign: {}", self.0)
    }
}

impl std::error::Error for SigningError {}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    #[test]
    fn who_signs_with_an_identity_is_what_its_certificate_says() {
        let file = std::fs::read(format!("{}/../fixtures/test-signer-rsa.p12", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let signer = identity_signer(&p12::open(&file, "test").unwrap()).unwrap();
        assert_eq!(signer.name.as_deref(), Some("Test Signer RSA"));
        // As `openssl x509 -dates` gives them: 13 Dec 2026 and 10 Dec 2036, 11:29:39 UTC.
        let dates = (signer.certificate.valid_from, signer.certificate.valid_to);
        let at = |secs| UNIX_EPOCH + Duration::from_secs(secs);
        assert_eq!(dates, (at(1_797_161_379), at(2_112_521_379)));
        assert_eq!(signer.certificate.subject, "CN=Test Signer RSA,O=Pagurus PDF tests");
        assert_eq!(signer.certificate.issuer, signer.certificate.subject, "self-signed");
    }
}
