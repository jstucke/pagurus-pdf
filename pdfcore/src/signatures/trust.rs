//! Verifying who signed, offline: does the signer's certificate, or one its issuers hold, up to a
//! certificate the reader trusts, vouch for them (ADR 0011)? The certificates a document carries
//! only help to find the way there; none is trusted by itself.
//!
//! What RFC 5280 (6.1) asks of each certificate on the way is checked at the signing time. What
//! isn't known here (name constraints, critical extensions, algorithms) makes a signer not
//! verified rather than being passed over.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::SystemTime;

use der::asn1::{AnyRef, ObjectIdentifier};
use der::{Decode, Encode, Reader, SliceReader, Tag, Tagged};
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage};
use x509_cert::{Certificate, Version};

use super::SignerCertificate;
use super::check::{DigestAlg, Key, RawCertificate, ToVerify, certificate_details, plain, signer_name, system_time};

/// How many certificates may lead from the signer's to a trusted one, both counted.
const MAX_LENGTH: usize = 8;
/// How many certificates' signatures are checked for one signer, at most: a document can carry
/// any number of certificates of the same name.
const MAX_ATTEMPTS: usize = 32;

const BASIC_CONSTRAINTS: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.19");
const KEY_USAGE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.15");
const EXTENDED_KEY_USAGE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.37");
const SUBJECT_ALT_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.17");
/// Which names an issuer may certify. Critical by the standard; not passed over where it isn't
/// marked so either.
const NAME_CONSTRAINTS: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.30");
/// Under which rules it was issued. It limits nothing, as no rules are asked for.
const CERTIFICATE_POLICIES: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.32");

/// The extended key usages that allow signing documents.
const SIGNS_DOCUMENTS: [ObjectIdentifier; 5] = [
    // Any; email protection, which certificates for people usually have; document signing
    // (RFC 9336).
    ObjectIdentifier::new_unwrap("2.5.29.37.0"),
    ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.4"),
    ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.36"),
    // Adobe's and Microsoft's document signing.
    ObjectIdentifier::new_unwrap("1.2.840.113583.1.1.5"),
    ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.10.3.12"),
];

/// What trusting a certificate covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustedKind {
    /// Exactly this certificate, a signer's; not what it may have issued.
    Signer,
    /// Everyone with a certificate issued under this one, such as an organization's root.
    Issuer,
}

/// A certificate the reader trusts, or is asked to.
#[derive(Clone, Debug, PartialEq)]
pub struct TrustedCertificate {
    kind: TrustedKind,
    /// Shared by its copies: a document's can be large, and many signature fields may have the same
    /// signature.
    certificate: Arc<RawCertificate>,
}

/// What a system's store says about trusting a certificate in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreMark {
    Unmarked,
    Trusted,
    Rejected,
}

/// Why a file holds no certificate to trust.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateFileError {
    NoCertificate,
    /// Which one is meant can't be told.
    SeveralCertificates,
}

impl fmt::Display for CertificateFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CertificateFileError::NoCertificate => "it's not a certificate",
            CertificateFileError::SeveralCertificates => "it holds more than one certificate",
        })
    }
}

impl std::error::Error for CertificateFileError {}

impl TrustedCertificate {
    /// The one certificate in `file`, DER or PEM, trusted as `kind` says.
    pub fn read(file: &[u8], kind: TrustedKind) -> Result<TrustedCertificate, CertificateFileError> {
        // First as DER: a name or an extension in it may hold what looks like a PEM file.
        let certificate = match RawCertificate::read(file) {
            Some(certificate) => certificate,
            None => {
                let mut blocks = pem_blocks(file, &PEM);
                let first = blocks.next().ok_or(CertificateFileError::NoCertificate)?;
                if blocks.next().is_some() {
                    return Err(CertificateFileError::SeveralCertificates);
                }
                read_pem(first).ok_or(CertificateFileError::NoCertificate)?
            }
        };
        Ok(TrustedCertificate { kind, certificate: Arc::new(certificate) })
    }

    /// All certificates in `file`, a system's store of them: one as DER or any number as PEM,
    /// OpenSSL's with uses added (`BEGIN TRUSTED CERTIFICATE`) too. Each is to be trusted as what it
    /// is (see [`TrustedCertificate::read_as_its_kind`]) and comes with what the file says about
    /// trusting it. What can't be read is left out.
    pub fn read_store(file: &[u8]) -> Vec<(TrustedCertificate, StoreMark)> {
        let as_its_kind = |c: RawCertificate| TrustedCertificate { kind: own_kind(&c), certificate: Arc::new(c) };
        if let Some(certificate) = RawCertificate::read(file) {
            return vec![(as_its_kind(certificate), StoreMark::Unmarked)];
        }
        let plain = pem_blocks(file, &PEM).filter_map(read_pem).map(|c| (as_its_kind(c), StoreMark::Unmarked));
        let marked =
            pem_blocks(file, &TRUSTED_PEM).filter_map(read_trusted_pem).map(|(c, mark)| (as_its_kind(c), mark));
        plain.chain(marked).collect()
    }

    /// The one certificate in `file`, DER or PEM, to be trusted as what it is: an issuer's if it's a
    /// CA's that may issue certificates, else a signer's.
    pub fn read_as_its_kind(file: &[u8]) -> Result<TrustedCertificate, CertificateFileError> {
        let read = TrustedCertificate::read(file, TrustedKind::Signer)?;
        Ok(TrustedCertificate { kind: own_kind(&read.certificate), ..read })
    }

    pub fn kind(&self) -> TrustedKind {
        self.kind
    }

    /// Whom it names.
    pub fn name(&self) -> String {
        subject_name(&self.certificate.parsed)
    }

    /// Whom it names as its issuer.
    pub fn issuer_name(&self) -> String {
        issuer_display(&self.certificate.parsed)
    }

    /// What it says about itself.
    pub fn details(&self) -> SignerCertificate {
        certificate_details(&self.certificate.parsed)
    }

    /// Its SHA-256 fingerprint, as issuers publish theirs: 32 bytes in hexadecimal (`A9:CC:…`).
    pub fn fingerprint(&self) -> String {
        let hash = DigestAlg::Sha256.hash(&[&self.certificate.der]);
        hash.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
    }

    /// Can it verify a signer while it's valid? Not one with limits we don't know, that isn't
    /// meant for documents, or whose key we don't check or is no longer safe.
    pub fn can_verify(&self) -> bool {
        let cert = &self.certificate.parsed;
        let limits = usable(cert, system_time(cert.tbs_certificate().validity().not_before));
        let may = limits.is_ok_and(|l| match self.kind {
            TrustedKind::Issuer => l.may_issue(0),
            TrustedKind::Signer => l.may_sign(),
        });
        may && Key::is_usable(cert)
    }

    /// Are the two the same certificate, whatever each is trusted for?
    pub fn is_same_certificate(&self, other: &TrustedCertificate) -> bool {
        self.certificate.der == other.certificate.der
    }

    /// Its public key, in DER with its algorithm. A reissued certificate has its predecessor's.
    pub fn key(&self) -> Option<Vec<u8>> {
        self.certificate.parsed.tbs_certificate().subject_public_key_info().to_der().ok()
    }

    /// Its issuer and the number they gave it, each in DER: together they're no other's.
    pub fn issued_as(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let cert = self.certificate.parsed.tbs_certificate();
        Some((cert.issuer().to_der().ok()?, cert.serial_number().to_der().ok()?))
    }

    /// A PEM file of it alone, whatever else the file had that it was read from (a private key).
    pub fn to_pem(&self) -> String {
        der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, &self.certificate.der)
            .expect("a certificate's length fits")
    }
}

/// What `certificate` is: an issuer's if it's a CA's that may issue certificates, else a signer's.
fn own_kind(certificate: &RawCertificate) -> TrustedKind {
    if is_ca(&certificate.parsed) { TrustedKind::Issuer } else { TrustedKind::Signer }
}

/// The first and the last line of a certificate in a PEM file, and of one with OpenSSL's uses.
const PEM: [&[u8]; 2] = [b"-----BEGIN CERTIFICATE-----", b"-----END CERTIFICATE-----"];
const TRUSTED_PEM: [&[u8]; 2] = [b"-----BEGIN TRUSTED CERTIFICATE-----", b"-----END TRUSTED CERTIFICATE-----"];

/// Where `what` starts in `bytes`.
fn position_of(what: &[u8], bytes: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

/// What's between `lines`, with them, wherever the first is in PEM file `file`; None if the last
/// doesn't follow before the next first one.
fn pem_blocks<'a>(file: &'a [u8], lines: &'static [&'static [u8]; 2]) -> impl Iterator<Item = Option<&'a [u8]>> {
    let [begin, end] = *lines;
    let mut rest = position_of(begin, file).map(|from| &file[from..]);
    std::iter::from_fn(move || {
        let block = rest?;
        let next = position_of(begin, &block[begin.len()..]).map(|at| at + begin.len());
        rest = next.map(|at| &block[at..]);
        let block = &block[..next.unwrap_or(block.len())];
        Some(position_of(end, block).map(|at| &block[..at + end.len()]))
    })
}

/// The bytes that `block`, one of [`pem_blocks`], encodes.
fn decode_pem(block: &[u8]) -> Option<Vec<u8>> {
    let mut der = Vec::new();
    der::pem::Decoder::new_detect_wrap(block).and_then(|mut d| d.decode_to_end(&mut der).map(|_| ())).ok()?;
    Some(der)
}

fn read_pem(block: Option<&[u8]>) -> Option<RawCertificate> {
    RawCertificate::read(&decode_pem(block?)?)
}

/// The certificate in a block with OpenSSL's uses, which follow it, and whether they reject any: one
/// rejected for some use, or with uses that can't be read, counts as rejected.
fn read_trusted_pem(block: Option<&[u8]>) -> Option<(RawCertificate, StoreMark)> {
    let der = decode_pem(block?)?;
    let mut reader = SliceReader::new(&der).ok()?;
    let certificate = RawCertificate::read(reader.tlv_bytes().ok()?)?;
    // SEQUENCE { trusted uses SEQUENCE OPTIONAL, rejected uses [0] OPTIONAL, … }, or nothing.
    let rejects = |mut reader: SliceReader| -> der::Result<bool> {
        if reader.is_finished() {
            return Ok(false);
        }
        let uses = AnyRef::decode(&mut reader)?;
        uses.tag().assert_eq(Tag::Sequence)?;
        reader.finish()?;
        let mut uses = SliceReader::new(uses.value())?;
        while !uses.is_finished() {
            if uses.tlv_bytes()?[0] == 0xa0 {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let mark = if rejects(reader).unwrap_or(true) { StoreMark::Rejected } else { StoreMark::Trusted };
    Some((certificate, mark))
}

/// Whether an intact signature's signer is who their certificate says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verification {
    Verified { through: TrustedThrough },
    NotVerified { reason: NotVerifiedReason },
}

/// Which trusted certificate verifies a signer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustedThrough {
    /// The signer's own.
    Signer,
    /// An issuer's, by its name.
    Issuer(String),
}

/// Why a signer isn't verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotVerifiedReason {
    /// The signature doesn't say when it was signed, so whether the certificates were valid then
    /// can't be told.
    NoSigningTime,
    /// The signature or the signer's key uses an algorithm that's no longer safe.
    Outdated,
    /// The signature names another certificate as its signer's than the one it carries for the key.
    NamesAnotherCertificate,
    /// The signer's certificate can't be used.
    Certificate(CertificateFault),
    /// The signer's certificate is meant for something else.
    NotForSigning,
    /// No way leads to a trusted certificate: this is the last issuer named on the way up.
    IssuerNotTrusted { issuer: String },
    /// The certificate was issued by nobody but itself, and isn't trusted.
    SelfSigned,
    /// The issuer of that name which is trusted, or which the document carries, isn't the one
    /// that issued the certificate.
    OtherIssuer { issuer: String },
    /// An issuer's certificate can't be used.
    Issuer { issuer: String, fault: CertificateFault },
    /// An issuer's certificate doesn't allow it to issue the one below it.
    MayNotIssue { issuer: String },
    /// Too many certificates to check.
    TooMany,
}

/// Why a certificate can't be used, the signer's or an issuer's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateFault {
    /// When the document was signed.
    Expired,
    NotYetValid,
    /// It limits its use in a way we don't know, or can't be read.
    UnknownLimit,
    /// Its key, or the signature on it, uses an algorithm we don't check.
    UnsupportedAlgorithm,
    /// … or one that's no longer safe.
    Outdated,
}

impl fmt::Display for NotVerifiedReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use CertificateFault::*;
        match self {
            NotVerifiedReason::NoSigningTime => f.write_str("Without a signing time, the certificate can't be checked"),
            NotVerifiedReason::Outdated => f.write_str("It's signed with an algorithm that's no longer safe"),
            NotVerifiedReason::NamesAnotherCertificate => {
                f.write_str("The certificate isn't the one the signature was made with")
            }
            NotVerifiedReason::Certificate(fault) => f.write_str(match fault {
                Expired => "The certificate had expired",
                NotYetValid => "The certificate wasn't valid yet",
                UnknownLimit => "The certificate has limits that can't be checked",
                UnsupportedAlgorithm => "The certificate's algorithm isn't supported",
                Outdated => "The certificate's algorithm is no longer safe",
            }),
            NotVerifiedReason::NotForSigning => f.write_str("The certificate isn't meant for signing"),
            NotVerifiedReason::IssuerNotTrusted { issuer } => write!(f, "Issued by {issuer}, which isn't trusted"),
            NotVerifiedReason::SelfSigned => f.write_str("The certificate is self-signed and isn't trusted"),
            NotVerifiedReason::OtherIssuer { issuer } => {
                write!(f, "Names {issuer} as its issuer, but wasn't issued with the certificate of that name")
            }
            NotVerifiedReason::Issuer { issuer, fault } => match fault {
                Expired => write!(f, "The certificate of its issuer, {issuer}, had expired"),
                NotYetValid => write!(f, "The certificate of its issuer, {issuer}, wasn't valid yet"),
                UnknownLimit => write!(f, "The certificate of its issuer, {issuer}, has limits that can't be checked"),
                UnsupportedAlgorithm => write!(f, "The algorithm of its issuer, {issuer}, isn't supported"),
                Outdated => write!(f, "The algorithm of its issuer, {issuer}, is no longer safe"),
            },
            NotVerifiedReason::MayNotIssue { issuer } => {
                write!(f, "Issued by {issuer}, whose certificate doesn't allow that")
            }
            NotVerifiedReason::TooMany => f.write_str("Too many certificates to check"),
        }
    }
}

/// Is the signer of the intact signature `signed`, signed at `time`, verified by one of the
/// `trusted` certificates?
pub(super) fn verify(signed: &ToVerify, time: Option<SystemTime>, trusted: &[TrustedCertificate]) -> Verification {
    match trusted_through(signed, time, trusted) {
        Ok(through) => Verification::Verified { through },
        Err(reason) => Verification::NotVerified { reason },
    }
}

/// The certificate of the signer of `signed`, signed at `time`, as a signer's to trust, if doing so
/// would verify them. It never is one where something else is wrong, such as a certificate that had
/// expired.
pub(super) fn to_trust(signed: &ToVerify, time: Option<SystemTime>) -> Option<TrustedCertificate> {
    signer_limits(signed, time).ok()?;
    Some(TrustedCertificate { kind: TrustedKind::Signer, certificate: Arc::new(signed.signer().clone()) })
}

/// The limits of the certificate of the signer of `signed`, signed at `time`, which may sign
/// documents; an error if the signer can't be verified whatever is trusted.
fn signer_limits(signed: &ToVerify, time: Option<SystemTime>) -> Result<Limits, NotVerifiedReason> {
    let time = time.ok_or(NotVerifiedReason::NoSigningTime)?;
    if signed.outdated {
        return Err(NotVerifiedReason::Outdated);
    }
    if signed.names_another {
        return Err(NotVerifiedReason::NamesAnotherCertificate);
    }
    let limits = usable(&signed.signer().parsed, time).map_err(NotVerifiedReason::Certificate)?;
    if limits.may_sign() { Ok(limits) } else { Err(NotVerifiedReason::NotForSigning) }
}

fn trusted_through(
    signed: &ToVerify,
    time: Option<SystemTime>,
    trusted: &[TrustedCertificate],
) -> Result<TrustedThrough, NotVerifiedReason> {
    let signer = signed.signer();
    let limits = signer_limits(signed, time)?;
    let time = time.ok_or(NotVerifiedReason::NoSigningTime)?;
    let is_trusted = |kind| trusted.iter().any(|t| t.kind == kind && t.certificate.der == signer.der);
    if is_trusted(TrustedKind::Signer) {
        return Ok(TrustedThrough::Signer);
    }
    // A trusted issuer that signed itself, rather than with a certificate it issued.
    if is_trusted(TrustedKind::Issuer) {
        let name = subject_name(&signer.parsed);
        if limits.may_issue(0) {
            return Ok(TrustedThrough::Issuer(name));
        }
        if is_self_issued(&signer.parsed) {
            return Err(NotVerifiedReason::MayNotIssue { issuer: name });
        }
    }
    let issuers = trusted.iter().filter(|t| t.kind == TrustedKind::Issuer).map(|t| &*t.certificate).collect();
    Search { time, carried: &signed.certificates, issuers, attempts: 0 }.up_from(&mut vec![signer])
}

/// Looking for a way from a signer's certificate up to a trusted issuer's.
struct Search<'a> {
    time: SystemTime,
    carried: &'a [RawCertificate],
    /// The trusted issuers' certificates.
    issuers: Vec<&'a RawCertificate>,
    /// How many certificates' signatures were checked so far.
    attempts: usize,
}

impl<'a> Search<'a> {
    /// The trusted issuer that the last certificate of `path` leads to, the signer's being its
    /// first; else why there's none, as the way that came closest says.
    fn up_from(&mut self, path: &mut Vec<&'a RawCertificate>) -> Result<TrustedThrough, NotVerifiedReason> {
        let below = path[path.len() - 1];
        let issuer_name = below.parsed.tbs_certificate().issuer();
        let mut closest = if path.len() == 1 && is_self_issued(&below.parsed) {
            NotVerifiedReason::SelfSigned
        } else {
            NotVerifiedReason::IssuerNotTrusted { issuer: issuer_display(&below.parsed) }
        };
        // Another way may be shorter.
        if path.len() >= MAX_LENGTH {
            return Err(NotVerifiedReason::TooMany);
        }
        let trusted = self.issuers.iter().map(|&c| (c, true)).collect::<Vec<_>>();
        let carried = self.carried.iter().map(|c| (c, false));
        for (issuer, is_trusted) in trusted.into_iter().chain(carried) {
            let named = issuer.parsed.tbs_certificate().subject() == issuer_name;
            if !named || path.iter().any(|c| c.der == issuer.der) {
                continue;
            }
            if self.attempts >= MAX_ATTEMPTS {
                return Err(NotVerifiedReason::TooMany);
            }
            self.attempts += 1;
            let found = match self.issued(issuer, path) {
                Ok(()) if is_trusted => return Ok(TrustedThrough::Issuer(subject_name(&issuer.parsed))),
                Ok(()) => {
                    path.push(issuer);
                    let found = self.up_from(path);
                    path.pop();
                    found
                }
                Err(reason) => Err(reason),
            };
            match found {
                Ok(through) => return Ok(through),
                Err(reason) if self.attempts >= MAX_ATTEMPTS && reason == NotVerifiedReason::TooMany => {
                    return Err(reason);
                }
                // As close: the issuer further up is the one to trust.
                Err(reason) if closeness(&reason) >= closeness(&closest) => closest = reason,
                Err(_) => {}
            }
        }
        Err(closest)
    }

    /// Did `issuer`, whose name fits, issue the last certificate of `path`, and may it?
    fn issued(&self, issuer: &RawCertificate, path: &[&RawCertificate]) -> Result<(), NotVerifiedReason> {
        let name = || subject_name(&issuer.parsed);
        let fault = |fault| NotVerifiedReason::Issuer { issuer: name(), fault };
        // Whether it did comes first: what else is wrong with another's certificate says nothing.
        match path[path.len() - 1].is_signed_by(&issuer.parsed) {
            Ok(true) => {}
            Ok(false) => return Err(NotVerifiedReason::OtherIssuer { issuer: name() }),
            Err(f) => return Err(fault(f)),
        }
        let limits = usable(&issuer.parsed, self.time).map_err(fault)?;
        // The issuers between it and the signer; ones that renewed their own certificate don't
        // count (RFC 5280, 4.2.1.9).
        let between = path[1..].iter().filter(|c| !is_self_issued(&c.parsed)).count();
        if limits.may_issue(between) { Ok(()) } else { Err(NotVerifiedReason::MayNotIssue { issuer: name() }) }
    }
}

/// How close to a trusted certificate a way came that ended with `reason`: the closest one's is
/// worth telling.
fn closeness(reason: &NotVerifiedReason) -> u8 {
    match reason {
        NotVerifiedReason::Issuer { .. } | NotVerifiedReason::MayNotIssue { .. } => 3,
        NotVerifiedReason::OtherIssuer { .. } => 2,
        NotVerifiedReason::IssuerNotTrusted { .. } | NotVerifiedReason::TooMany => 1,
        _ => 0,
    }
}

impl RawCertificate {
    /// Is the signature on it `issuer`'s? An error if that can't be relied on or checked.
    fn is_signed_by(&self, issuer: &Certificate) -> Result<bool, CertificateFault> {
        let algorithm = self.parsed.signature_algorithm();
        if self.parsed.tbs_certificate().signature() != algorithm {
            return Ok(false);
        }
        let digest = DigestAlg::of_signature(algorithm).ok_or(CertificateFault::UnsupportedAlgorithm)?;
        if !Key::is_kind_for(issuer, algorithm) {
            return Ok(false);
        }
        let key = Key::read(issuer, algorithm, Some(digest)).map_err(|_| CertificateFault::UnsupportedAlgorithm)?;
        let signature = self.parsed.signature().as_bytes();
        if !signature.is_some_and(|s| key.verifies(digest, &digest.hash(&[&self.tbs]), s)) {
            return Ok(false);
        }
        if digest.is_outdated() || key.is_outdated() { Err(CertificateFault::Outdated) } else { Ok(true) }
    }
}

/// What a certificate says it may be used for.
struct Limits {
    basic_constraints: Option<BasicConstraints>,
    key_usage: Option<KeyUsage>,
    extended_key_usage: Option<ExtendedKeyUsage>,
}

impl Limits {
    /// May it sign documents?
    fn may_sign(&self) -> bool {
        let signs = |u: &KeyUsage| u.digital_signature() || u.non_repudiation();
        self.key_usage.as_ref().is_none_or(signs) && self.for_documents()
    }

    /// May it issue certificates, with `between` other issuers between it and the signer?
    fn may_issue(&self, between: usize) -> bool {
        let basic = self.basic_constraints.as_ref();
        basic.is_some_and(|b| b.ca && b.path_len_constraint.is_none_or(|most| between <= usize::from(most)))
            && self.key_usage.as_ref().is_none_or(KeyUsage::key_cert_sign)
            && self.for_documents()
    }

    /// Do its extended key usages, if it has any, allow signing documents (or issuing
    /// certificates for that)?
    fn for_documents(&self) -> bool {
        self.extended_key_usage.as_ref().is_none_or(|u| u.0.iter().any(|usage| SIGNS_DOCUMENTS.contains(usage)))
    }
}

/// The limits of `cert`, which must be valid at `time` and have no limits unknown to us.
fn usable(cert: &Certificate, time: SystemTime) -> Result<Limits, CertificateFault> {
    let tbs = cert.tbs_certificate();
    if time < system_time(tbs.validity().not_before) {
        return Err(CertificateFault::NotYetValid);
    }
    if time > system_time(tbs.validity().not_after) {
        return Err(CertificateFault::Expired);
    }
    let mut limits = Limits { basic_constraints: None, key_usage: None, extended_key_usage: None };
    // Only version 3 has extensions: what an older one says there can't be relied on.
    if tbs.extensions().is_some() && tbs.version() != Version::V3 {
        return Err(CertificateFault::UnknownLimit);
    }
    let mut seen = HashSet::new();
    for extension in tbs.extensions().into_iter().flatten() {
        let id = extension.extn_id;
        // Twice the same: which one counts can't be told.
        if !seen.insert(id) {
            return Err(CertificateFault::UnknownLimit);
        }
        let value = extension.extn_value.as_bytes();
        let unreadable = |_| CertificateFault::UnknownLimit;
        match id {
            BASIC_CONSTRAINTS => limits.basic_constraints = Some(Decode::from_der(value).map_err(unreadable)?),
            KEY_USAGE => limits.key_usage = Some(Decode::from_der(value).map_err(unreadable)?),
            EXTENDED_KEY_USAGE => limits.extended_key_usage = Some(Decode::from_der(value).map_err(unreadable)?),
            SUBJECT_ALT_NAME | CERTIFICATE_POLICIES => {}
            NAME_CONSTRAINTS => return Err(CertificateFault::UnknownLimit),
            _ if extension.critical => return Err(CertificateFault::UnknownLimit),
            _ => {}
        }
    }
    Ok(limits)
}

/// Does `cert` say it's a CA's, and may it issue certificates? Whether it can be used is another
/// question (see [`usable`]).
fn is_ca(cert: &Certificate) -> bool {
    let value = |id| {
        let mut all = cert.tbs_certificate().extensions().into_iter().flatten();
        all.find(|e| e.extn_id == id).map(|e| e.extn_value.as_bytes())
    };
    let basic = value(BASIC_CONSTRAINTS).and_then(|v| BasicConstraints::from_der(v).ok());
    let issues = value(KEY_USAGE).is_none_or(|v| KeyUsage::from_der(v).is_ok_and(|u| u.key_cert_sign()));
    basic.is_some_and(|b| b.ca) && issues
}

/// Does `cert` name its subject as its issuer?
fn is_self_issued(cert: &Certificate) -> bool {
    cert.tbs_certificate().subject() == cert.tbs_certificate().issuer()
}

/// Whom `cert` names, to show: their name, else all it says of them.
pub(super) fn subject_name(cert: &Certificate) -> String {
    signer_name(cert).unwrap_or_else(|| named(&cert.tbs_certificate().subject().to_string()))
}

/// Whom `cert` names as its issuer, to show.
fn issuer_display(cert: &Certificate) -> String {
    let issuer = cert.tbs_certificate().issuer();
    super::check::short_name(issuer).unwrap_or_else(|| named(&issuer.to_string()))
}

fn named(distinguished_name: &str) -> String {
    let name = plain(distinguished_name);
    if name.is_empty() { "someone unnamed".to_string() } else { name }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use der::Encode;
    use der::asn1::Any;
    use x509_cert::ext::pkix::KeyUsages;
    use x509_cert::spki::AlgorithmIdentifierOwned;

    use super::super::test_signing::{
        Cert, CertKey, Cms, Content, DAY, Digest, ROOT, SIGNING_TIME, Signer, pem_file, sign_last, signature_dict,
    };
    use super::super::tests::{FIELD, unsigned};
    use super::super::{Signature, SignatureOutcome};
    use super::*;
    use crate::Document;
    use crate::links::tests::pdf_bytes_with;

    fn trust(kind: TrustedKind, cert: &Certificate) -> TrustedCertificate {
        TrustedCertificate::read(&cert.to_der().unwrap(), kind).expect("a certificate")
    }

    fn issuer(cert: &Cert) -> TrustedCertificate {
        trust(TrustedKind::Issuer, &cert.make())
    }

    /// The signature of a document signed with `cms`, its dictionary having `entries` too.
    fn signed_with(cms: &Cms, entries: &str, trusted: &[TrustedCertificate]) -> Signature {
        let sub_filter = match cms.content {
            Content::Detached => "adbe.pkcs7.detached",
            Content::Sha1Digest => "adbe.pkcs7.sha1",
            Content::Timestamp => "ETSI.RFC3161",
        };
        // With more room for certificates than the fixtures' signatures have.
        let room = format!("/Contents <{}", "0".repeat(32 << 10));
        let mut bytes = unsigned(&signature_dict(sub_filter, entries).replace("/Contents <", &room));
        sign_last(&mut bytes, cms);
        let mut all = Document::open(Arc::new(bytes)).expect("a valid PDF").signatures(trusted);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].outcome, SignatureOutcome::Intact);
        all.remove(0)
    }

    /// Signed with `signer`'s certificate, for the EC signer's key, the signature carrying
    /// `carried` too.
    fn cms(signer: &Cert, carried: &[Cert]) -> Cms {
        Cms {
            certificate: Some(signer.make()),
            carried: carried.iter().map(Cert::make).collect(),
            ..Cms::new(Signer::Ec, Digest::Sha256)
        }
    }

    fn check(cms: &Cms, trusted: &[TrustedCertificate]) -> Result<TrustedThrough, NotVerifiedReason> {
        match signed_with(cms, "", trusted).verification.expect("an intact signature's signer is checked") {
            Verification::Verified { through } => Ok(through),
            Verification::NotVerified { reason } => Err(reason),
        }
    }

    /// The check of a signature with `signer`'s certificate that carries `carried`, with the test
    /// root trusted.
    fn under_root(signer: &Cert, carried: &[Cert]) -> Result<TrustedThrough, NotVerifiedReason> {
        check(&cms(signer, carried), &[issuer(&Cert::root())])
    }

    fn through(name: &str) -> Result<TrustedThrough, NotVerifiedReason> {
        Ok(TrustedThrough::Issuer(name.to_string()))
    }

    fn not_trusted(issuer: &str) -> Result<TrustedThrough, NotVerifiedReason> {
        Err(NotVerifiedReason::IssuerNotTrusted { issuer: issuer.to_string() })
    }

    fn bad_signer(fault: CertificateFault) -> Result<TrustedThrough, NotVerifiedReason> {
        Err(NotVerifiedReason::Certificate(fault))
    }

    fn bad_issuer(issuer: &str, fault: CertificateFault) -> Result<TrustedThrough, NotVerifiedReason> {
        Err(NotVerifiedReason::Issuer { issuer: issuer.to_string(), fault })
    }

    fn may_not_issue(issuer: &str) -> Result<TrustedThrough, NotVerifiedReason> {
        Err(NotVerifiedReason::MayNotIssue { issuer: issuer.to_string() })
    }

    /// A signer's certificate issued by the root itself.
    fn by_root() -> Cert {
        Cert { issuer: "Test Root", issuer_key: ROOT, ..Cert::issued() }
    }

    #[test]
    fn a_signer_issued_under_a_trusted_root_is_verified_through_it() {
        assert_eq!(under_root(&Cert::issued(), &[Cert::intermediate()]), through("Test Root"));
        assert_eq!(under_root(&by_root(), &[]), through("Test Root"), "issued by it directly");
        let all = [Cert::root(), Cert::intermediate()];
        assert_eq!(under_root(&Cert::issued(), &all), through("Test Root"), "with the root carried too");
        // The trusted certificate nearest to the signer is enough, and may come from the reader.
        let trusted = [issuer(&Cert::intermediate())];
        assert_eq!(check(&cms(&Cert::issued(), &[]), &trusted), through("Test Intermediate"));
    }

    #[test]
    fn without_a_trusted_certificate_a_signer_is_not_verified_whatever_the_document_carries() {
        let all = [Cert::root(), Cert::intermediate()];
        assert_eq!(check(&cms(&Cert::issued(), &all), &[]), not_trusted("Test Root"));
        assert_eq!(under_root(&Cert::issued(), &[]), not_trusted("Test Intermediate"), "the intermediate is missing");
        assert_eq!(check(&Cms::new(Signer::Rsa, Digest::Sha256), &[]), Err(NotVerifiedReason::SelfSigned));
    }

    #[test]
    fn a_trusted_signers_certificate_verifies_that_one_only() {
        let own = trust(TrustedKind::Signer, &Signer::Rsa.certificate());
        assert_eq!(check(&Cms::new(Signer::Rsa, Digest::Sha256), &[own]), Ok(TrustedThrough::Signer));
        let issued = trust(TrustedKind::Signer, &Cert::issued().make());
        assert_eq!(check(&cms(&Cert::issued(), &[]), &[issued]), Ok(TrustedThrough::Signer));
        // Not what it issued, though it's a CA's.
        let root = trust(TrustedKind::Signer, &Cert::root().make());
        assert_eq!(check(&cms(&by_root(), &[]), &[root]), not_trusted("Test Root"));
        // Nor does an issuer's verify its own signature if it may issue nothing.
        let ca = cms(&Cert { issuer: "Test Signer Issued", issuer_key: CertKey::Signer(Signer::Ec), ..by_root() }, &[]);
        let own = TrustedCertificate::read(&ca.certificate.as_ref().unwrap().to_der().unwrap(), TrustedKind::Issuer);
        assert_eq!(check(&ca, &[own.unwrap()]), may_not_issue("Test Signer Issued"));
        let key = CertKey::Signer(Signer::Ec);
        let ca = Cert { key, issuer_key: key, key_usage: None, ..Cert::root() };
        assert_eq!(check(&cms(&ca, &[]), &[issuer(&ca)]), through("Test Root"), "a CA's does");
        // Nor another one of the same name and key.
        let renewed = Cert { valid: (SIGNING_TIME - DAY, SIGNING_TIME + DAY), ..Cert::issued() };
        let renewed = trust(TrustedKind::Signer, &renewed.make());
        assert_eq!(check(&cms(&Cert::issued(), &[]), &[renewed]), not_trusted("Test Intermediate"));
    }

    #[test]
    fn a_signature_offers_its_signers_certificate_to_trust_only_where_that_verifies_it() {
        let offered = |cms: &Cms, trusted: &[TrustedCertificate]| signed_with(cms, "", trusted).to_trust;
        let helps = |signer: &Cert| {
            let cms = cms(signer, &[Cert::intermediate()]);
            let certificate = offered(&cms, &[]).expect("a certificate to trust");
            assert!(certificate.is_same_certificate(&trust(TrustedKind::Signer, &signer.make())));
            assert_eq!(certificate.kind(), TrustedKind::Signer);
            assert_eq!(check(&cms, std::slice::from_ref(&certificate)), Ok(TrustedThrough::Signer));
            assert_eq!(offered(&cms, &[certificate]), None, "trusted already");
        };
        helps(&Cert::issued());
        helps(&Cert { valid: (SIGNING_TIME - DAY, SIGNING_TIME), ..by_root() });
        // A CA's own is offered as a signer's, never as an issuer's.
        let key = CertKey::Signer(Signer::Ec);
        let ca = Cert { key, issuer_key: key, key_usage: None, ..Cert::root() };
        helps(&ca);
        // Also where it's trusted as an issuer's already, which verifies nothing of its own.
        let no_ca = Cert { ca: None, ..ca };
        let offer = offered(&cms(&no_ca, &[]), &[issuer(&no_ca)]);
        assert_eq!(offer.map(|c| c.kind()), Some(TrustedKind::Signer));
        // Verified by its issuer.
        assert_eq!(offered(&cms(&by_root(), &[]), &[issuer(&Cert::root())]), None);

        let expired = Cert { valid: (SIGNING_TIME - 2 * DAY, SIGNING_TIME - 1), ..by_root() };
        let not_yet = Cert { valid: (SIGNING_TIME + 1, SIGNING_TIME + DAY), ..by_root() };
        let login = Cert { extended_key_usage: Some("1.3.6.1.5.5.7.3.2"), ..by_root() };
        for signer in [expired, not_yet, login] {
            assert_eq!(offered(&cms(&signer, &[]), &[]), None, "{:?}", check(&cms(&signer, &[]), &[]));
        }
        let another = Cms { names_certificate: Some((Cert::issued().make(), false)), ..cms(&by_root(), &[]) };
        assert_eq!(offered(&another, &[]), None, "names another certificate");
        let untimed = Cms { without_signing_time: true, ..cms(&by_root(), &[]) };
        assert_eq!(offered(&untimed, &[]), None, "without a signing time");
        assert_eq!(offered(&Cms::new(Signer::Rsa, Digest::Sha1), &[]), None, "an outdated digest");
    }

    #[test]
    fn certificates_must_be_valid_when_it_was_signed_not_today() {
        let until = |end| (SIGNING_TIME - 2 * DAY, end);
        let from = |start| (start, SIGNING_TIME + 2 * DAY);
        let signer = |valid| under_root(&Cert { valid, ..by_root() }, &[]);
        // To the second; the tests run later than that, or the clock is wrong.
        assert_eq!(signer(until(SIGNING_TIME)), through("Test Root"), "expired since");
        assert_eq!(signer(until(SIGNING_TIME - 1)), bad_signer(CertificateFault::Expired));
        assert_eq!(signer(from(SIGNING_TIME)), through("Test Root"));
        assert_eq!(signer(from(SIGNING_TIME + 1)), bad_signer(CertificateFault::NotYetValid));
        let between = |valid| under_root(&Cert::issued(), &[Cert { valid, ..Cert::intermediate() }]);
        assert_eq!(between(until(SIGNING_TIME - 1)), bad_issuer("Test Intermediate", CertificateFault::Expired));
        assert_eq!(between(from(SIGNING_TIME + 1)), bad_issuer("Test Intermediate", CertificateFault::NotYetValid));
        let root = issuer(&Cert { valid: until(SIGNING_TIME - 1), ..Cert::root() });
        assert_eq!(check(&cms(&by_root(), &[]), &[root]), bad_issuer("Test Root", CertificateFault::Expired));
        let own = Cert { valid: until(SIGNING_TIME - 1), ..by_root() };
        let trusted = trust(TrustedKind::Signer, &own.make());
        assert_eq!(check(&cms(&own, &[]), &[trusted]), bad_signer(CertificateFault::Expired), "trusted itself");
    }

    #[test]
    fn the_signing_time_is_the_dictionarys_where_the_cms_has_none() {
        let cms = Cms { without_signing_time: true, ..cms(&by_root(), &[]) };
        let root = [issuer(&Cert::root())];
        let verification = |entries| signed_with(&cms, entries, &root).verification.unwrap();
        let reason = NotVerifiedReason::NoSigningTime;
        assert_eq!(verification(""), Verification::NotVerified { reason });
        let verified = Verification::Verified { through: TrustedThrough::Issuer("Test Root".to_string()) };
        assert_eq!(verification(" /M (D:20261214093000Z)"), verified);
        let reason = NotVerifiedReason::Certificate(CertificateFault::NotYetValid);
        assert_eq!(verification(" /M (D:20201214093000Z)"), Verification::NotVerified { reason });
        // In an object of its own (8), it could be changed after signing.
        let sig = signature_dict("adbe.pkcs7.detached", " /M 8 0 R");
        let objects = [sig.as_str(), "(D:20261214093000Z)"];
        let form = "/AcroForm << /Fields [9 0 R] /SigFlags 3 >>";
        let mut bytes = pdf_bytes_with(form, &objects, &[FIELD], 0).to_vec();
        sign_last(&mut bytes, &cms);
        let all = Document::open(Arc::new(bytes)).unwrap().signatures(&root);
        let reason = NotVerifiedReason::NoSigningTime;
        assert_eq!((all.len(), all[0].time), (1, None));
        assert_eq!(all[0].verification, Some(Verification::NotVerified { reason }));
    }

    #[test]
    fn another_certificate_for_the_same_key_doesnt_take_the_signers_place() {
        let login = Cert { extended_key_usage: Some("1.3.6.1.5.5.7.3.2"), ..by_root() };
        let root = [issuer(&Cert::root())];
        for sha1 in [false, true] {
            let naming = |named: &Cert| Cms { names_certificate: Some((named.make(), sha1)), ..cms(&by_root(), &[]) };
            assert_eq!(check(&naming(&by_root()), &root), through("Test Root"));
            assert_eq!(check(&naming(&login), &root), Err(NotVerifiedReason::NamesAnotherCertificate));
        }
    }

    #[test]
    fn a_signers_certificate_must_be_meant_for_signing_documents() {
        let usage = |key_usage| under_root(&Cert { key_usage, ..by_root() }, &[]);
        assert_eq!(usage(None), through("Test Root"));
        assert_eq!(usage(Some(KeyUsages::DigitalSignature)), through("Test Root"));
        assert_eq!(usage(Some(KeyUsages::KeyEncipherment)), Err(NotVerifiedReason::NotForSigning));
        let extended = |usage| under_root(&Cert { extended_key_usage: Some(usage), ..by_root() }, &[]);
        let adobe_and_microsoft = ["1.2.840.113583.1.1.5", "1.3.6.1.4.1.311.10.3.12"];
        for allowed in ["1.3.6.1.5.5.7.3.4", "1.3.6.1.5.5.7.3.36", "2.5.29.37.0"].into_iter().chain(adobe_and_microsoft)
        {
            assert_eq!(extended(allowed), through("Test Root"), "{allowed}");
        }
        // Logging in, and web servers.
        for other in ["1.3.6.1.5.5.7.3.2", "1.3.6.1.5.5.7.3.1"] {
            assert_eq!(extended(other), Err(NotVerifiedReason::NotForSigning), "{other}");
        }
        let login = Cert { extended_key_usage: Some("1.3.6.1.5.5.7.3.2"), ..by_root() };
        let trusted = trust(TrustedKind::Signer, &login.make());
        assert_eq!(check(&cms(&login, &[]), &[trusted]), Err(NotVerifiedReason::NotForSigning), "trusted itself");
    }

    #[test]
    fn an_issuer_must_be_allowed_to_issue_certificates() {
        let between = |cert: Cert| under_root(&Cert::issued(), &[cert]);
        for (why, ca) in [("not a CA", Some((false, None))), ("doesn't say", None)] {
            assert_eq!(between(Cert { ca, ..Cert::intermediate() }), may_not_issue("Test Intermediate"), "{why}");
        }
        let key_usage = Some(KeyUsages::DigitalSignature);
        assert_eq!(between(Cert { key_usage, ..Cert::intermediate() }), may_not_issue("Test Intermediate"));
        let extended_key_usage = Some("1.3.6.1.5.5.7.3.1");
        let for_servers = Cert { extended_key_usage, ..Cert::intermediate() };
        assert_eq!(between(for_servers), may_not_issue("Test Intermediate"));
        let root = issuer(&Cert { ca: None, ..Cert::root() });
        assert_eq!(check(&cms(&by_root(), &[]), &[root]), may_not_issue("Test Root"), "a trusted one too");
    }

    #[test]
    fn an_issuer_may_limit_how_many_issuers_come_below_it() {
        let limited = |most| [issuer(&Cert { ca: Some((true, Some(most))), ..Cert::root() })];
        let signed = cms(&Cert::issued(), &[Cert::intermediate()]);
        assert_eq!(check(&signed, &limited(1)), through("Test Root"));
        assert_eq!(check(&signed, &limited(0)), may_not_issue("Test Root"));
        assert_eq!(check(&cms(&by_root(), &[]), &limited(0)), through("Test Root"), "the signer isn't counted");
        // Nor is the root's next certificate, for a new key, issued with the old one.
        let key = CertKey::Number(3);
        let next = Cert { key, ..Cert::root() };
        let signed = cms(&Cert { issuer_key: key, ..by_root() }, &[next]);
        assert_eq!(check(&signed, &limited(0)), through("Test Root"));
    }

    #[test]
    fn a_forged_issuer_of_the_trusted_ones_name_verifies_nobody() {
        let forged = Cert { key: CertKey::Number(9), issuer_key: CertKey::Number(9), ..Cert::root() };
        let signer = Cert { issuer_key: CertKey::Number(9), ..by_root() };
        let other = Err(NotVerifiedReason::OtherIssuer { issuer: "Test Root".to_string() });
        assert_eq!(under_root(&signer, &[]), other);
        assert_eq!(under_root(&signer, std::slice::from_ref(&forged)), other, "with the forged one carried");
        // Nor one that says it was signed with another kind of key, or an outdated digest.
        for (issuer_key, digest) in [(CertKey::Signer(Signer::Rsa), Digest::Sha256), (CertKey::Number(9), Digest::Sha1)]
        {
            assert_eq!(under_root(&Cert { issuer_key, digest, ..by_root() }, &[]), other, "{digest:?}");
        }
        // It doesn't stand in the way of the right one.
        assert_eq!(under_root(&by_root(), &[forged]), through("Test Root"));
        let forged = Cert { key: CertKey::Number(9), issuer_key: CertKey::Number(9), ..Cert::intermediate() };
        assert_eq!(under_root(&Cert::issued(), &[forged, Cert::intermediate()]), through("Test Root"));
    }

    #[test]
    fn a_certificate_changed_after_it_was_issued_verifies_nobody() {
        let mut der = by_root().make().to_der().unwrap();
        let name = b"Test Signer Issued";
        let at = der.windows(name.len()).position(|w| w == name).unwrap();
        der[at..at + name.len()].copy_from_slice(b"Test Signer Forged");
        let changed = Certificate::from_der(&der).unwrap();
        let cms = Cms { certificate: Some(changed), ..Cms::new(Signer::Ec, Digest::Sha256) };
        let other = Err(NotVerifiedReason::OtherIssuer { issuer: "Test Root".to_string() });
        assert_eq!(check(&cms, &[issuer(&Cert::root())]), other);
        // The algorithm after the signed part, which names it too, with parameters added.
        let parts = Vec::<Any>::from_der(&by_root().make().to_der().unwrap()).unwrap();
        let algorithm = AlgorithmIdentifierOwned::from_der(&parts[1].to_der().unwrap()).unwrap();
        let algorithm = AlgorithmIdentifierOwned { parameters: Some(Any::null()), ..algorithm };
        let parts = vec![parts[0].clone(), Any::encode_from(&algorithm).unwrap(), parts[2].clone()];
        let changed = Certificate::from_der(&parts.to_der().unwrap()).unwrap();
        let cms = Cms { certificate: Some(changed), ..Cms::new(Signer::Ec, Digest::Sha256) };
        assert_eq!(check(&cms, &[issuer(&Cert::root())]), other);
    }

    #[test]
    fn limits_we_dont_know_are_not_passed_over() {
        let limit = |oid, critical| Cert { extension: Some((oid, critical)), ..by_root() };
        let unknown = bad_signer(CertificateFault::UnknownLimit);
        assert_eq!(under_root(&limit("1.3.6.1.4.1.99999.2", true), &[]), unknown);
        assert_eq!(under_root(&limit("1.3.6.1.4.1.99999.2", false), &[]), through("Test Root"));
        let old = Cert { version_2: true, ..Cert::intermediate() };
        let expected = bad_issuer("Test Intermediate", CertificateFault::UnknownLimit);
        assert_eq!(under_root(&Cert::issued(), &[old]), expected, "a version without extensions");
        // Policies limit nothing; a second key usage leaves open which one counts.
        assert_eq!(under_root(&limit("2.5.29.32", true), &[]), through("Test Root"));
        assert_eq!(under_root(&limit("2.5.29.15", true), &[]), unknown);
        let twice = Cert { extension: Some(("2.5.29.19", true)), ..Cert::intermediate() };
        let expected = bad_issuer("Test Intermediate", CertificateFault::UnknownLimit);
        assert_eq!(under_root(&Cert::issued(), &[twice]), expected, "basic constraints twice");
        let unreadable = |oid| Cert { extension: Some((oid, false)), key_usage: None, ca: None, ..by_root() };
        assert_eq!(under_root(&unreadable("2.5.29.15"), &[]), unknown, "a key usage that isn't one");
        assert_eq!(under_root(&unreadable("2.5.29.37"), &[]), Err(NotVerifiedReason::NotForSigning), "no usage");
        assert_eq!(under_root(&limit("2.5.29.17", true), &[]), through("Test Root"), "another name of the signer");
        let limited = issuer(&Cert { extension: Some(("2.5.29.30", true)), ..Cert::root() });
        let expected = bad_issuer("Test Root", CertificateFault::UnknownLimit);
        assert_eq!(check(&cms(&by_root(), &[]), &[limited]), expected, "a trusted one's");
        // Name constraints, also where they aren't marked critical.
        for critical in [true, false] {
            let limited = Cert { extension: Some(("2.5.29.30", critical)), ..Cert::intermediate() };
            let expected = bad_issuer("Test Intermediate", CertificateFault::UnknownLimit);
            assert_eq!(under_root(&Cert::issued(), &[limited]), expected);
        }
    }

    #[test]
    fn algorithms_no_longer_safe_prove_nothing() {
        let root = [issuer(&Cert::root())];
        let sha1 = Cms { digest: Digest::Sha1, ..cms(&by_root(), &[]) };
        assert_eq!(check(&sha1, &root), Err(NotVerifiedReason::Outdated));
        let sha1 = Cms { content: Content::Sha1Digest, ..cms(&by_root(), &[]) };
        assert_eq!(check(&sha1, &root), Err(NotVerifiedReason::Outdated));
        let issued = Cert { digest: Digest::Sha1, ..by_root() };
        assert_eq!(under_root(&issued, &[]), bad_issuer("Test Root", CertificateFault::Outdated));
        // An RSA key of 1024 bits, the signer's and their issuer's.
        let short = trust(TrustedKind::Signer, &Signer::ShortRsa.certificate());
        assert_eq!(check(&Cms::new(Signer::ShortRsa, Digest::Sha256), &[short]), Err(NotVerifiedReason::Outdated));
        let key = CertKey::Signer(Signer::ShortRsa);
        let short = issuer(&Cert { key, issuer_key: key, ..Cert::root() });
        let issued = cms(&Cert { issuer_key: key, ..by_root() }, &[]);
        assert_eq!(check(&issued, &[short]), bad_issuer("Test Root", CertificateFault::Outdated));
        for digest in [Digest::Sha384, Digest::Sha512] {
            assert_eq!(under_root(&Cert { digest, ..by_root() }, &[]), through("Test Root"), "{digest:?}");
        }
    }

    #[test]
    fn issuers_may_have_rsa_and_p384_keys() {
        for signer in [Signer::Rsa, Signer::Tsa] {
            let key = CertKey::Signer(signer);
            let root = issuer(&Cert { key, issuer_key: key, ..Cert::root() });
            let issued = Cert { issuer_key: key, ..by_root() };
            assert_eq!(check(&cms(&issued, &[]), &[root]), through("Test Root"), "{signer:?}");
        }
        // One for RSA-PSS with one digest alone signs with no other.
        let key = CertKey::PssOnly(Digest::Sha512);
        let root = [issuer(&Cert { key, issuer_key: key, digest: Digest::Sha512, ..Cert::root() })];
        let issued = |digest| cms(&Cert { issuer_key: key, digest, ..by_root() }, &[]);
        assert_eq!(check(&issued(Digest::Sha512), &root), through("Test Root"));
        let unsupported = bad_issuer("Test Root", CertificateFault::UnsupportedAlgorithm);
        assert_eq!(check(&issued(Digest::Sha256), &root), unsupported);
    }

    #[test]
    fn a_way_up_is_followed_eight_certificates_far_and_no_circles() {
        const NAMES: [&str; 8] = ["CA 0", "CA 1", "CA 2", "CA 3", "CA 4", "CA 5", "CA 6", "CA 7"];
        let key = |i: usize| CertKey::Number(i as u8 + 10);
        let ca = |i: usize, by: usize| Cert {
            subject: NAMES[i],
            issuer: NAMES[by],
            key: key(i),
            issuer_key: key(by),
            ..Cert::root()
        };
        // The signer's, then CA `count - 1` down to CA 0, the trusted one.
        let way = |count: usize| {
            let signer = Cert { issuer: NAMES[count - 1], issuer_key: key(count - 1), ..Cert::issued() };
            let carried: Vec<Cert> = (1..count).map(|i| ca(i, i - 1)).collect();
            check(&cms(&signer, &carried), &[issuer(&ca(0, 0))])
        };
        assert_eq!(way(7), through("CA 0"));
        assert_eq!(way(8), Err(NotVerifiedReason::TooMany));
        // A way that's too long doesn't keep it from the short one: CA 7 was issued by the root too.
        let signer = Cert { issuer: NAMES[7], issuer_key: key(7), ..Cert::issued() };
        let mut carried: Vec<Cert> = (1..8).map(|i| ca(i, i - 1)).collect();
        carried.push(Cert { issuer: "Test Root", issuer_key: ROOT, ..ca(7, 0) });
        let untrusted_end = [issuer(&Cert::root())];
        let signed = cms(&signer, &carried);
        assert_eq!(check(&signed, &untrusted_end), through("Test Root"));
        let signer = Cert { issuer: NAMES[1], issuer_key: key(1), ..Cert::issued() };
        assert_eq!(under_root(&signer, &[ca(1, 2), ca(2, 1)]), not_trusted("CA 1"));
    }

    #[test]
    fn only_so_many_certificates_of_the_same_name_are_tried() {
        let same_name = |count: u8| -> Vec<Cert> {
            (0..count).map(|i| Cert { key: CertKey::Number(100 + i), ..Cert::intermediate() }).collect()
        };
        assert_eq!(
            under_root(&Cert::issued(), &same_name(32)),
            Err(NotVerifiedReason::OtherIssuer { issuer: "Test Intermediate".to_string() })
        );
        assert_eq!(under_root(&Cert::issued(), &same_name(33)), Err(NotVerifiedReason::TooMany));
    }

    #[test]
    fn timestamp_services_and_broken_signatures_are_not_verified() {
        let service = trust(TrustedKind::Signer, &Signer::Tsa.certificate());
        let stamp = Cms { content: Content::Timestamp, ..Cms::new(Signer::Tsa, Digest::Sha256) };
        assert_eq!(signed_with(&stamp, "", &[service]).verification, None);
        let broken = include_bytes!("../../../fixtures/viewer-test-signed-broken.pdf").to_vec();
        let trusted = [Signer::Rsa, Signer::Ec].map(|s| trust(TrustedKind::Signer, &s.certificate()));
        let all = Document::open(Arc::new(broken)).unwrap().signatures(&trusted);
        let broken: Vec<_> = all.iter().filter(|s| s.outcome != SignatureOutcome::Intact).collect();
        assert!(!broken.is_empty() && broken.iter().all(|s| s.verification.is_none()));
    }

    #[test]
    fn a_verified_signer_without_a_name_is_never_called_what_the_signature_claims() {
        let cert = Cert { subject: "", ..by_root() };
        let signer = |trusted: &[TrustedCertificate]| signed_with(&cms(&cert, &[]), " /Name (Ada)", trusted).signer;
        assert_eq!(signer(&[]).as_deref(), Some("Ada"));
        assert_eq!(signer(&[issuer(&Cert::root())]).as_deref(), Some("OU=Nameless"));
    }

    #[test]
    fn a_trusted_certificates_file_is_der_or_pem_and_holds_just_one() {
        let root = Cert::root().make();
        let (der, pem) = (root.to_der().unwrap(), pem_file(&root));
        let read = |file: &[u8]| TrustedCertificate::read(file, TrustedKind::Issuer).map(|c| c.certificate.der.clone());
        assert_eq!(read(&der), Ok(der.clone()));
        // As OpenSSL and Windows write it: text before it, CR LF, longer lines.
        let one_line: String = pem.lines().filter(|l| !l.starts_with('-')).collect();
        let wide = format!("-----BEGIN CERTIFICATE-----\n{one_line}\n-----END CERTIFICATE-----\n");
        for file in [pem.clone(), format!("Subject: Test Root\n{pem}"), pem.replace('\n', "\r\n"), wide] {
            assert_eq!(read(file.as_bytes()), Ok(der.clone()), "{file}");
        }
        let marked = Cert { subject: "-----BEGIN CERTIFICATE-----", ..Cert::root() }.make().to_der().unwrap();
        assert_eq!(read(&marked), Ok(marked.clone()), "DER, whatever is in it");
        let several = read(format!("{pem}{pem}").as_bytes());
        assert_eq!(several, Err(CertificateFileError::SeveralCertificates));
        let followed = [&der[..], b"x"].concat();
        for file in [&b""[..], b"hello", &der[..der.len() - 1], &followed, &pem.as_bytes()[..pem.len() / 2]] {
            assert_eq!(read(file), Err(CertificateFileError::NoCertificate));
        }
        assert_eq!(issuer(&Cert::root()).name(), "Test Root");
        assert_eq!(issuer(&Cert::root()).kind(), TrustedKind::Issuer);
    }

    #[test]
    fn all_certificates_of_a_systems_store_are_read_each_as_what_it_is() {
        let (root, signer) = (Cert::root().make(), Cert::issued().make());
        let unmarked = |kind, cert| (trust(kind, cert), StoreMark::Unmarked);
        let both = [unmarked(TrustedKind::Issuer, &root), unmarked(TrustedKind::Signer, &signer)];
        let pem = pem_file(&root) + &pem_file(&signer);
        assert_eq!(TrustedCertificate::read_store(&root.to_der().unwrap()), both[..1]);
        assert_eq!(TrustedCertificate::read_store(pem.as_bytes()), both);
        // One cut off or broken doesn't take the next one along.
        let cut = &pem_file(&root)[..200];
        let broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        assert_eq!(TrustedCertificate::read_store(format!("{cut}\n{broken}{pem}").as_bytes()), both);
        assert!(TrustedCertificate::read_store(b"hello").is_empty());
    }

    #[test]
    fn openssls_certificates_with_uses_are_read_with_what_they_say() {
        let root = Cert::root().make();
        // clientAuth trusted; serverAuth rejected; a name alone; nothing; cut off.
        let client = [0x30, 0x0a, 0x06, 8, 0x2b, 6, 1, 5, 5, 7, 3, 2];
        let server = [0xa0, 0x0a, 0x06, 8, 0x2b, 6, 1, 5, 5, 7, 3, 1];
        let uses = |parts: &[u8]| [&[0x30, parts.len() as u8][..], parts].concat();
        for (uses, mark) in [
            (uses(&client), StoreMark::Trusted),
            (uses(&server), StoreMark::Rejected),
            (uses(&[client, server].concat()), StoreMark::Rejected),
            (uses(&[0x0c, 1, b'A']), StoreMark::Trusted),
            (Vec::new(), StoreMark::Trusted),
            (vec![0x30, 9, 1], StoreMark::Rejected),
            // Not a sequence; one of the rejected uses alone; something after it.
            (vec![5, 0], StoreMark::Rejected),
            (server.to_vec(), StoreMark::Rejected),
            (vec![0x30, 0, 0xff], StoreMark::Rejected),
        ] {
            let der = [root.to_der().unwrap(), uses].concat();
            let pem = der::pem::encode_string("TRUSTED CERTIFICATE", der::pem::LineEnding::LF, &der).unwrap();
            assert_eq!(TrustedCertificate::read_store(pem.as_bytes()), [(trust(TrustedKind::Issuer, &root), mark)]);
        }
    }

    #[test]
    fn a_reissued_certificate_has_the_same_key_but_another_number() {
        let old = Cert { valid: (SIGNING_TIME - 2 * DAY, SIGNING_TIME - DAY), ..Cert::root() };
        let (root, old, other) = (issuer(&Cert::root()), issuer(&old), issuer(&Cert::intermediate()));
        assert!(root.key().is_some() && root.key() == old.key() && !root.is_same_certificate(&old));
        assert_ne!(root.key(), other.key());
        let cert = Cert::root().make();
        let cert = cert.tbs_certificate();
        let number = (cert.issuer().to_der().unwrap(), cert.serial_number().to_der().unwrap());
        assert_eq!(root.issued_as(), Some(number));
        assert_ne!(root.issued_as(), other.issued_as());
    }

    #[test]
    fn a_trusted_certificate_tells_what_to_compare_and_is_written_without_its_key() {
        let root = include_bytes!("../../../fixtures/test-root.pem");
        let signer = include_bytes!("../../../fixtures/test-signer-ec.pem");
        let root = TrustedCertificate::read_as_its_kind(root).unwrap();
        // As `openssl x509 -fingerprint -sha256` has it.
        assert_eq!(
            root.fingerprint(),
            "A9:CC:F3:00:E8:4B:9F:C6:33:63:E1:FF:5E:C9:E0:CE:BC:21:09:AF:E0:1F:D7:1C:05:78:23:84:CE:35:9A:60"
        );
        assert_eq!((root.kind(), root.issuer_name()), (TrustedKind::Issuer, "Test Root".to_string()));
        assert_eq!(root.details().subject, "CN=Test Root,O=Pagurus PDF tests");
        // The file has the private key too.
        assert!(signer.windows(11).any(|w| w == b"PRIVATE KEY"));
        let signer = TrustedCertificate::read_as_its_kind(signer).unwrap();
        assert_eq!(signer.kind(), TrustedKind::Signer);
        let pem = signer.to_pem();
        assert!(!pem.contains("PRIVATE"), "{pem}");
        let again = TrustedCertificate::read(pem.as_bytes(), TrustedKind::Signer).unwrap();
        assert!(again.is_same_certificate(&signer) && !again.is_same_certificate(&root));
    }

    #[test]
    fn a_certificate_with_other_uses_or_limits_we_dont_know_can_verify_nobody() {
        let can =
            |cert: Cert| TrustedCertificate::read_as_its_kind(&cert.make().to_der().unwrap()).unwrap().can_verify();
        let old = (SIGNING_TIME - 2 * DAY, SIGNING_TIME - DAY);
        for cert in [Cert::root(), Cert::intermediate(), Cert::issued(), Cert { valid: old, ..Cert::root() }] {
            assert!(can(cert));
        }
        let for_servers = Some("1.3.6.1.5.5.7.3.1");
        assert!(!can(Cert { extended_key_usage: for_servers, ..Cert::root() }));
        assert!(!can(Cert { extended_key_usage: for_servers, ..Cert::issued() }));
        assert!(!can(Cert { extension: Some(("2.5.29.30", true)), ..Cert::root() }), "name constraints");
        assert!(!can(Cert { key_usage: Some(KeyUsages::KeyEncipherment), ..Cert::issued() }));
    }

    #[test]
    fn a_certificate_whose_key_we_dont_check_or_is_no_longer_safe_can_verify_nobody() {
        let can = |der: &[u8]| TrustedCertificate::read_as_its_kind(der).unwrap().can_verify();
        for (key, usable) in [
            (CertKey::Signer(Signer::Rsa), true),
            (CertKey::Signer(Signer::ShortRsa), false),
            (CertKey::PssOnly(Digest::Sha256), true),
            (CertKey::PssOnly(Digest::Sha1), false),
        ] {
            for cert in [Cert::root(), Cert::issued()] {
                assert_eq!(can(&Cert { key, ..cert }.make().to_der().unwrap()), usable, "{key:?}");
            }
        }
        // P-192 in place of P-256.
        let mut der = Cert::root().make().to_der().unwrap();
        let p256 = [0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7];
        let at = der.windows(p256.len()).position(|w| w == p256).unwrap();
        der[at + 7] = 1;
        assert!(!can(&der));
    }

    #[test]
    fn only_a_ca_that_may_issue_certificates_is_read_as_an_issuers() {
        let kind = |cert: Cert| {
            TrustedCertificate::read_as_its_kind(&cert.make().to_der().unwrap()).map(|c| c.kind()).unwrap()
        };
        assert_eq!(kind(Cert::root()), TrustedKind::Issuer);
        assert_eq!(kind(Cert::intermediate()), TrustedKind::Issuer);
        // Its dates and what we can't check matter only once it's used.
        let old = Cert { valid: (SIGNING_TIME - 2 * DAY, SIGNING_TIME - DAY), ..Cert::root() };
        assert_eq!(kind(old), TrustedKind::Issuer);
        assert_eq!(kind(Cert { extension: Some(("2.5.29.30", true)), ..Cert::root() }), TrustedKind::Issuer);
        assert_eq!(kind(Cert::issued()), TrustedKind::Signer);
        for ca in [None, Some((false, None))] {
            assert_eq!(kind(Cert { ca, ..Cert::root() }), TrustedKind::Signer, "{ca:?}");
        }
        let key_usage = Some(KeyUsages::DigitalSignature);
        assert_eq!(kind(Cert { key_usage, ..Cert::root() }), TrustedKind::Signer);
    }
}
