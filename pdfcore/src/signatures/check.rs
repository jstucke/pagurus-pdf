//! Checking a signature's CMS `SignedData` against the bytes it signed (RFC 5652, ADR 0009):
//! find the one signer and its certificate, compare the message digest, and verify the
//! signature with the certificate's key. Who the signer is, `trust.rs` checks.

use std::time::{SystemTime, UNIX_EPOCH};

use cms::signed_data::{SignedData, SignerIdentifier, SignerInfo};
use der::asn1::{Any, AnyRef, GeneralizedTime, ObjectIdentifier, OctetString, SetOfVec};
use der::{Decode, DecodeValue, Encode, EncodingRules, FixedTag, Header, Reader, SliceReader, Tag, Tagged};
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::{Pkcs1v15Sign, Pss};
use sha1::Sha1;
use sha2::{Sha256, Sha384, Sha512};
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::ext::pkix::SubjectKeyIdentifier;
use x509_cert::name::Name;
use x509_cert::spki::AlgorithmIdentifierOwned;
use x509_cert::time::Time;

use super::{BrokenReason, CantCheckReason, SignatureOutcome, SignerCertificate};
use crate::oids::{
    CONTENT_TYPE, DATA, EC_PUBLIC_KEY, ECDSA_WITH_SHA256, ECDSA_WITH_SHA384, MESSAGE_DIGEST, P256, P384, RSA, SHA1,
    SHA256, SHA384, SHA512, SIGNED_DATA, SIGNING_CERTIFICATE_V2,
};
use crate::text_string::one_line;

const TST_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");
const SIGNING_TIME: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.5");
/// The older `signingCertificate`, with SHA-1.
const SIGNING_CERTIFICATE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.12");
const RSA_PSS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");
const MGF1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.8");
/// `sha1WithRSAEncryption` and the SHA-2 ones: PKCS#1 v1.5 too.
const RSA_WITH: [ObjectIdentifier; 4] = [
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.5"),
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11"),
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.12"),
    ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.13"),
];
/// The digests [`RSA_WITH`] and [`ECDSA_WITH`] name, in their order.
const WITH_DIGESTS: [DigestAlg; 4] = [DigestAlg::Sha1, DigestAlg::Sha256, DigestAlg::Sha384, DigestAlg::Sha512];
/// `ecdsa-with-SHA1` and the SHA-2 ones.
const ECDSA_WITH: [ObjectIdentifier; 4] = [
    ObjectIdentifier::new_unwrap("1.2.840.10045.4.1"),
    ECDSA_WITH_SHA256,
    ECDSA_WITH_SHA384,
    ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.4"),
];

/// What the CMS of a signature holds, as a `/SubFilter` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Content {
    /// Nothing: it signs the byte ranges themselves (`adbe.pkcs7.detached`, `ETSI.CAdES.detached`).
    Detached,
    /// The SHA-1 digest of the byte ranges (`adbe.pkcs7.sha1`).
    Sha1Digest,
    /// A timestamp token whose `TSTInfo` holds the byte ranges' digest (`ETSI.RFC3161`).
    Timestamp,
}

/// What checking a signature's CMS found.
pub(super) struct Checked {
    pub(super) outcome: SignatureOutcome,
    /// The signer's certificate, if it was found.
    pub(super) certificate: Option<SignerCertificate>,
    /// The name the certificate gives its subject: its common name, else its organization.
    pub(super) signer: Option<String>,
    /// The signing time the CMS gives: a timestamp's `genTime`, else the `signingTime` attribute.
    pub(super) time: Option<SystemTime>,
    /// The digest algorithm's name, if it's one we know.
    pub(super) digest: Option<&'static str>,
    /// The key's algorithm and size, if known.
    pub(super) key: Option<String>,
    /// What verifying the signer needs, if the signature is intact.
    pub(super) to_verify: Option<ToVerify>,
}

/// An intact signature's certificates, to verify its signer by.
pub(super) struct ToVerify {
    /// Those it carries, and which of them is its signer's: the one whose key it matches.
    pub(super) certificates: Vec<RawCertificate>,
    signer: usize,
    /// Is it made with a digest or key that's no longer safe?
    pub(super) outdated: bool,
    /// Does what it signed name another certificate than that one as its signer's? Which
    /// certificates it carries isn't signed, and there may be several for a key.
    pub(super) names_another: bool,
}

impl ToVerify {
    /// The signer's certificate.
    pub(super) fn signer(&self) -> &RawCertificate {
        &self.certificates[self.signer]
    }
}

/// A certificate with its bytes as written, which its issuer signed and which tell it from any
/// other.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RawCertificate {
    pub(super) parsed: Certificate,
    pub(super) der: Vec<u8>,
    /// The part the issuer signed (`tbsCertificate`).
    pub(super) tbs: Vec<u8>,
}

impl RawCertificate {
    /// The certificate that `bytes` are, all of them, DER or (as some old ones are) BER.
    pub(super) fn read(bytes: &[u8]) -> Option<RawCertificate> {
        let mut reader = SliceReader::new_with_encoding_rules(bytes, EncodingRules::Ber).ok()?;
        let raw = Any::decode(&mut reader).ok()?;
        if reader.is_finished() { RawCertificate::of(&raw) } else { None }
    }

    /// The certificate `raw`, DER or BER.
    fn of(raw: &Any) -> Option<RawCertificate> {
        let der = raw.to_der().ok()?;
        let mut reader = SliceReader::new_with_encoding_rules(&der, EncodingRules::Ber).ok()?;
        let parsed = Certificate::decode(&mut reader).ok()?;
        let tbs = items(raw.value())?.first()?.to_der().ok()?;
        Some(RawCertificate { parsed, der, tbs })
    }
}

impl Checked {
    fn cant(reason: CantCheckReason) -> Checked {
        Checked {
            outcome: SignatureOutcome::CantCheck { reason },
            certificate: None,
            signer: None,
            time: None,
            digest: None,
            key: None,
            to_verify: None,
        }
    }
}

/// Checks the CMS `contents` (zeros may follow it) of a signature over the byte ranges
/// `signed`, holding `content`. Without `signed` it only reads what the CMS says (its outcome is
/// then meaningless).
pub(super) fn check(contents: &[u8], signed: Option<[&[u8]; 2]>, content: Content) -> Checked {
    let Some(Parsed { signed_data, raw_attrs, certificates }) = parse(contents) else {
        return Checked::cant(CantCheckReason::Malformed);
    };
    let [signer_info] = signed_data.signer_infos.0.as_slice() else {
        return Checked::cant(CantCheckReason::NotOneSigner);
    };
    let Some(signer) = signer_certificate(&certificates, &signer_info.sid) else {
        return Checked::cant(CantCheckReason::NoSignerCertificate);
    };
    let cert = &certificates[signer].parsed;
    let digest = DigestAlg::from_oid(signer_info.digest_alg.oid);
    let key = Key::read(cert, &signer_info.signature_algorithm, digest);
    let mut checked = Checked {
        certificate: Some(certificate_details(cert)),
        signer: signer_name(cert),
        // A timestamp's time is its service's; a signature's, its signer's clock.
        time: match content {
            Content::Timestamp => tst_info(&signed_data).ok().map(|i| i.gen_time),
            Content::Detached | Content::Sha1Digest => signing_time(signer_info),
        },
        digest: digest.map(DigestAlg::name),
        key: key.as_ref().ok().map(Key::name),
        ..Checked::cant(CantCheckReason::Malformed)
    };
    let Some(digest) = digest else {
        checked.outcome = cant(CantCheckReason::UnsupportedAlgorithm(signer_info.digest_alg.oid.to_string()));
        return checked;
    };
    let Some(signed) = signed else { return checked };
    let outdated = digest.is_outdated() || content == Content::Sha1Digest || key.as_ref().is_ok_and(Key::is_outdated);
    checked.outcome =
        match key.and_then(|key| verify(&signed_data, signer_info, raw_attrs, signed, content, digest, &key)) {
            Ok(outcome) => outcome,
            Err(reason) => cant(reason),
        };
    if checked.outcome == SignatureOutcome::Intact {
        let names_another = names_another(signer_info, &certificates[signer].der);
        checked.to_verify = Some(ToVerify { certificates, signer, outdated, names_another });
    }
    checked
}

fn cant(reason: CantCheckReason) -> SignatureOutcome {
    SignatureOutcome::CantCheck { reason }
}

fn broken(reason: BrokenReason) -> SignatureOutcome {
    SignatureOutcome::Broken { reason }
}

/// The outcome of checking `signer_info` with `key`; an error if the CMS can't be checked.
fn verify(
    signed_data: &SignedData,
    signer_info: &SignerInfo,
    raw_attrs: Option<Vec<u8>>,
    signed: [&[u8]; 2],
    content: Content,
    digest: DigestAlg,
    key: &Key,
) -> Result<SignatureOutcome, CantCheckReason> {
    let encap = &signed_data.encap_content_info;
    // The digest the signer computed: of the byte ranges, or of the content that stands for them.
    let message_digest = match content {
        Content::Detached => digest.hash(&signed),
        Content::Sha1Digest => {
            let econtent = econtent(signed_data).ok_or(CantCheckReason::Malformed)?;
            if encap.econtent_type != DATA {
                return Err(CantCheckReason::Malformed);
            }
            if econtent != DigestAlg::Sha1.hash(&signed) {
                return Ok(broken(BrokenReason::Changed));
            }
            digest.hash(&[&econtent])
        }
        Content::Timestamp => {
            let info = tst_info(signed_data)?;
            let imprint_alg = DigestAlg::from_oid(info.imprint_alg)
                .ok_or_else(|| CantCheckReason::UnsupportedAlgorithm(info.imprint_alg.to_string()))?;
            if imprint_alg.hash(&signed) != info.imprinted {
                return Ok(broken(BrokenReason::Changed));
            }
            digest.hash(&[&econtent(signed_data).ok_or(CantCheckReason::Malformed)?])
        }
    };
    let signature = signer_info.signature.as_bytes();
    let Some(attrs) = &signer_info.signed_attrs else {
        return Ok(if key.verifies(digest, &message_digest, signature) {
            SignatureOutcome::Intact
        } else {
            broken(BrokenReason::SignatureMismatch)
        });
    };
    // Exactly one content type, naming the content, and one message digest (RFC 5652, 5.3).
    let only = |oid| match attrs.iter().filter(|a| a.oid == oid).collect::<Vec<_>>()[..] {
        [a] if a.values.len() == 1 => a.values.get(0),
        _ => None,
    };
    let content_type = only(CONTENT_TYPE).and_then(|t| t.decode_as::<ObjectIdentifier>().ok());
    if content_type != Some(encap.econtent_type) {
        return Err(CantCheckReason::Malformed);
    }
    let claimed = only(MESSAGE_DIGEST)
        .and_then(|d| d.decode_as::<OctetString>().ok().map(|d| d.as_bytes().to_vec()))
        .ok_or(CantCheckReason::Malformed)?;
    if claimed != message_digest {
        return Ok(broken(BrokenReason::Changed));
    }
    // Signers sign the attributes' DER, sorted; some sign them as they wrote them, unsorted.
    let sorted = SetOfVec::try_from(attrs.iter().cloned().collect::<Vec<_>>()).ok().and_then(|a| a.to_der().ok());
    let signs = |attrs: &Vec<u8>| key.verifies(digest, &digest.hash(&[attrs]), signature);
    Ok(if raw_attrs.iter().chain(sorted.iter()).any(signs) {
        SignatureOutcome::Intact
    } else {
        broken(BrokenReason::SignatureMismatch)
    })
}

/// The content `signed_data` carries (its `eContent` octets), if any.
fn econtent(signed_data: &SignedData) -> Option<Vec<u8>> {
    let econtent = signed_data.encap_content_info.econtent.as_ref()?;
    econtent.decode_as::<OctetString>().ok().map(|o| o.as_bytes().to_vec())
}

/// The `TSTInfo` of the timestamp token `signed_data`.
fn tst_info(signed_data: &SignedData) -> Result<TstInfo, CantCheckReason> {
    if signed_data.encap_content_info.econtent_type != TST_INFO {
        return Err(CantCheckReason::Malformed);
    }
    let econtent = econtent(signed_data).ok_or(CantCheckReason::Malformed)?;
    TstInfo::from_der(&econtent).map_err(|_| CantCheckReason::Malformed)
}

/// A CMS `SignedData`, read.
struct Parsed {
    signed_data: SignedData,
    /// Its one signer's signed attributes as written (a SET OF need not be sorted), tagged as a
    /// SET; None if it has none, or more than one signer.
    raw_attrs: Option<Vec<u8>>,
    /// The certificates it carries.
    certificates: Vec<RawCertificate>,
}

/// The `SignedData` in `contents` (whatever follows its encoding), DER or BER. Its certificates
/// are read here, with their bytes; one that can't be is passed over. Its revocation data (`crls`)
/// is left out: it's not needed, and `cms` 0.3.0-rc.2 misreads OCSP responses there.
fn parse(contents: &[u8]) -> Option<Parsed> {
    let mut reader = SliceReader::new_with_encoding_rules(contents, EncodingRules::Ber).ok()?;
    // ContentInfo ::= SEQUENCE { contentType, [0] EXPLICIT SignedData }
    let info = items(Any::decode(&mut reader).ok()?.value())?;
    let [content_type, explicit] = &info[..] else { return None };
    if content_type.decode_as::<ObjectIdentifier>().ok()? != SIGNED_DATA {
        return None;
    }
    let [signed_data] = &items(explicit.value())?[..] else { return None };
    let fields: Vec<Any> = items(signed_data.value())?;
    let is_numbered = |f: &Any, n| f.tag().is_context_specific() && f.tag().number().0 == n;
    let kept: Vec<u8> = fields
        .iter()
        .filter(|f| !is_numbered(f, 0) && !is_numbered(f, 1))
        .map(|f| f.to_der().ok())
        .collect::<Option<Vec<_>>>()?
        .concat();
    let rebuilt = Any::new(Tag::Sequence, kept).ok()?.to_der().ok()?;
    let mut reader = SliceReader::new_with_encoding_rules(&rebuilt, EncodingRules::Ber).ok()?;
    let signed_data = SignedData::decode(&mut reader).ok()?;
    // SignedData's last item is signerInfos, a SET of SignerInfo ::= SEQUENCE { version, sid,
    // digestAlgorithm, [0] IMPLICIT signedAttrs OPTIONAL, ... }.
    let raw_attrs = || {
        let [signer_info] = &items(fields.last()?.value())?[..] else { return None };
        let attrs = items(signer_info.value())?.into_iter().nth(3)?;
        let is_attrs = attrs.tag().is_context_specific() && attrs.tag().number().0 == 0;
        is_attrs.then(|| Any::new(Tag::Set, attrs.value().to_vec()).ok()?.to_der().ok())?
    };
    // certificates [0] IMPLICIT: each a Certificate, a SEQUENCE, or of another kind, tagged.
    let raw_certificates = fields.iter().find(|f| is_numbered(f, 0)).and_then(|f| items(f.value())).unwrap_or_default();
    let certificates =
        raw_certificates.iter().filter(|c| c.tag() == Tag::Sequence).filter_map(RawCertificate::of).collect();
    Some(Parsed { raw_attrs: raw_attrs(), certificates, signed_data })
}

/// The time `signer_info`'s `signingTime` attribute gives, if it has one.
fn signing_time(signer_info: &SignerInfo) -> Option<SystemTime> {
    let attrs = signer_info.signed_attrs.as_ref()?;
    let time = attrs.iter().find(|a| a.oid == SIGNING_TIME)?.values.get(0)?;
    time.decode_as::<Time>().ok().map(system_time)
}

/// Do `signer_info`'s signed attributes name a signer's certificate, as PAdES signatures must, but
/// not `certificate`, a DER encoding? One that can't be read is as good as another's.
fn names_another(signer_info: &SignerInfo, certificate: &[u8]) -> bool {
    let attrs = signer_info.signed_attrs.iter().flat_map(|a| a.iter());
    let named = attrs.filter(|a| a.oid == SIGNING_CERTIFICATE || a.oid == SIGNING_CERTIFICATE_V2);
    let default = |oid| if oid == SIGNING_CERTIFICATE { DigestAlg::Sha1 } else { DigestAlg::Sha256 };
    let is_named = |a: &Attribute| {
        a.values.len() == 1 && a.values.get(0).and_then(|v| names(v, default(a.oid), certificate)) == Some(true)
    };
    !named.into_iter().all(is_named)
}

/// Is the first certificate that `value` names, the signer's (RFC 5035), the one with the DER
/// encoding `certificate`? None if it can't be read.
fn names(value: &Any, default: DigestAlg, certificate: &[u8]) -> Option<bool> {
    // SigningCertificate(V2) ::= SEQUENCE { certs SEQUENCE OF ESSCertID(v2), ... }
    let certs = items(value.value())?.into_iter().next()?;
    let first = items(items(certs.value())?.first()?.value())?;
    // ESSCertIDv2 ::= SEQUENCE { hashAlgorithm DEFAULT SHA-256, certHash OCTET STRING, ... }; the
    // older ESSCertID has no algorithm, as it's always SHA-1.
    let (digest, hash) = match &first[..] {
        [algorithm, hash, ..] if algorithm.tag() == Tag::Sequence => {
            (DigestAlg::from_oid(items(algorithm.value())?.first()?.decode_as().ok()?)?, hash)
        }
        [hash, ..] => (default, hash),
        [] => return None,
    };
    Some(hash.tag() == Tag::OctetString && hash.value() == digest.hash(&[certificate]))
}

/// The items of a constructed value's `contents`, DER or BER.
fn items(contents: &[u8]) -> Option<Vec<Any>> {
    let mut reader = SliceReader::new_with_encoding_rules(contents, EncodingRules::Ber).ok()?;
    let mut items = Vec::new();
    while !reader.is_finished() {
        items.push(Any::decode(&mut reader).ok()?);
    }
    Some(items)
}

/// Which of `certificates` is the one that `sid` names.
fn signer_certificate(certificates: &[RawCertificate], sid: &SignerIdentifier) -> Option<usize> {
    certificates.iter().position(|c| {
        let tbs = c.parsed.tbs_certificate();
        match sid {
            SignerIdentifier::IssuerAndSerialNumber(id) => {
                tbs.issuer() == &id.issuer && tbs.serial_number() == &id.serial_number
            }
            SignerIdentifier::SubjectKeyIdentifier(id) => {
                matches!(tbs.get_extension::<SubjectKeyIdentifier>(), Ok(Some((_, ski))) if ski == *id)
            }
        }
    })
}

/// `time` as a moment.
pub(super) fn system_time(time: Time) -> SystemTime {
    UNIX_EPOCH + time.to_unix_duration()
}

/// What `cert` says about itself.
pub(crate) fn certificate_details(cert: &Certificate) -> SignerCertificate {
    let tbs = cert.tbs_certificate();
    SignerCertificate {
        subject: plain(&tbs.subject().to_string()),
        issuer: plain(&tbs.issuer().to_string()),
        valid_from: system_time(tbs.validity().not_before),
        valid_to: system_time(tbs.validity().not_after),
        serial_number: tbs.serial_number().as_bytes().iter().map(|b| format!("{b:02X}")).collect(),
    }
}

/// `name`, a certificate's, as it's safe to show among other text: on one line, without the marks
/// that turn the direction of the text around it. Whoever makes a certificate picks its names.
pub(super) fn plain(name: &str) -> String {
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    one_line(&name.replace(['\u{2028}', '\u{2029}'], " ").replace(turns, ""))
}

/// The name `cert` gives its subject: its common name, else its organization.
pub(crate) fn signer_name(cert: &Certificate) -> Option<String> {
    short_name(cert.tbs_certificate().subject())
}

/// The common name in `name`, else its organization.
pub(super) fn short_name(name: &Name) -> Option<String> {
    let name = name.common_name().ok().flatten().or_else(|| name.organization().ok().flatten())?;
    let name = plain(&name.value());
    (!name.is_empty()).then_some(name)
}

/// A digest algorithm we check with (and sign with some of).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DigestAlg {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl DigestAlg {
    fn from_oid(oid: ObjectIdentifier) -> Option<DigestAlg> {
        Some(match oid {
            SHA1 => DigestAlg::Sha1,
            SHA256 => DigestAlg::Sha256,
            SHA384 => DigestAlg::Sha384,
            SHA512 => DigestAlg::Sha512,
            _ => return None,
        })
    }

    /// The digest that signature algorithm `algorithm` names, as a certificate's must.
    pub(super) fn of_signature(algorithm: &AlgorithmIdentifierOwned) -> Option<DigestAlg> {
        if algorithm.oid == RSA_PSS {
            return DigestAlg::from_oid(PssParams::of(algorithm)?.hash);
        }
        let named = |with: [ObjectIdentifier; 4]| with.iter().position(|o| *o == algorithm.oid);
        named(RSA_WITH).or_else(|| named(ECDSA_WITH)).map(|i| WITH_DIGESTS[i])
    }

    /// Can documents (or certificates) of the same digest be made? Then a signature of one is no
    /// proof of who signed the other.
    pub(super) fn is_outdated(self) -> bool {
        self == DigestAlg::Sha1
    }

    pub(crate) fn oid(self) -> ObjectIdentifier {
        match self {
            DigestAlg::Sha1 => SHA1,
            DigestAlg::Sha256 => SHA256,
            DigestAlg::Sha384 => SHA384,
            DigestAlg::Sha512 => SHA512,
        }
    }

    fn name(self) -> &'static str {
        match self {
            DigestAlg::Sha1 => "SHA-1",
            DigestAlg::Sha256 => "SHA-256",
            DigestAlg::Sha384 => "SHA-384",
            DigestAlg::Sha512 => "SHA-512",
        }
    }

    /// The digest of `parts`, one after another.
    pub(crate) fn hash(self, parts: &[&[u8]]) -> Vec<u8> {
        fn of<D: sha2::Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            for p in parts {
                d.update(p);
            }
            d.finalize().to_vec()
        }
        match self {
            DigestAlg::Sha1 => of::<Sha1>(parts),
            DigestAlg::Sha256 => of::<Sha256>(parts),
            DigestAlg::Sha384 => of::<Sha384>(parts),
            DigestAlg::Sha512 => of::<Sha512>(parts),
        }
    }
}

/// A signer's or an issuer's key and how it signs.
pub(super) enum Key {
    /// RSA, PKCS#1 v1.5.
    Rsa(rsa::PublicKey),
    /// RSA-PSS with MGF1 over the message's digest and a salt this long.
    RsaPss(rsa::PublicKey, usize),
    P256(p256::ecdsa::VerifyingKey),
    P384(p384::ecdsa::VerifyingKey),
}

impl Key {
    /// The key of `cert` as it signs with `algorithm`, with digest `digest`; why it can't be
    /// checked if it can't. A signature algorithm that names a digest must name that one.
    pub(super) fn read(
        cert: &Certificate,
        algorithm: &AlgorithmIdentifierOwned,
        digest: Option<DigestAlg>,
    ) -> Result<Key, CantCheckReason> {
        let spki = cert.tbs_certificate().subject_public_key_info();
        let key_bytes = spki.subject_public_key.raw_bytes();
        let unsupported = || CantCheckReason::UnsupportedAlgorithm(algorithm.oid.to_string());
        if spki.algorithm.oid == RSA || spki.algorithm.oid == RSA_PSS {
            let key = rsa::PublicKey::from_pkcs1_der(key_bytes).map_err(|_| CantCheckReason::Malformed)?;
            if algorithm.oid == RSA_PSS {
                let params = PssParams::of(algorithm).ok_or(CantCheckReason::Malformed)?;
                // A key for RSA-PSS alone may say with what (RFC 4055, 3.1): that digest, and at least
                // that much salt.
                let allowed = spki.algorithm.oid == RSA
                    || spki.algorithm.parameters.is_none()
                    || PssParams::of(&spki.algorithm).is_some_and(|key| {
                        (key.hash, key.mgf, key.mgf_hash) == (params.hash, params.mgf, params.mgf_hash)
                            && params.salt_len >= key.salt_len
                    });
                let same_hash = DigestAlg::from_oid(params.hash) == digest
                    && params.mgf == MGF1
                    && DigestAlg::from_oid(params.mgf_hash) == digest;
                return if same_hash && allowed { Ok(Key::RsaPss(key, params.salt_len)) } else { Err(unsupported()) };
            }
            if spki.algorithm.oid == RSA_PSS {
                return Err(unsupported());
            }
            return match RSA_WITH.iter().position(|o| *o == algorithm.oid) {
                _ if algorithm.oid == RSA => Ok(Key::Rsa(key)),
                Some(i) if Some(WITH_DIGESTS[i]) == digest => Ok(Key::Rsa(key)),
                Some(_) => Err(CantCheckReason::Malformed),
                None => Err(unsupported()),
            };
        }
        if spki.algorithm.oid == EC_PUBLIC_KEY {
            match ECDSA_WITH.iter().position(|o| *o == algorithm.oid) {
                _ if algorithm.oid == EC_PUBLIC_KEY => {}
                Some(i) if Some(WITH_DIGESTS[i]) == digest => {}
                Some(_) => return Err(CantCheckReason::Malformed),
                None => return Err(unsupported()),
            }
            let curve = spki.algorithm.parameters.as_ref().and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
            return match curve {
                Some(P256) => p256::ecdsa::VerifyingKey::from_sec1_bytes(key_bytes)
                    .map(Key::P256)
                    .map_err(|_| CantCheckReason::Malformed),
                Some(P384) => p384::ecdsa::VerifyingKey::from_sec1_bytes(key_bytes)
                    .map(Key::P384)
                    .map_err(|_| CantCheckReason::Malformed),
                Some(other) => Err(CantCheckReason::UnsupportedAlgorithm(other.to_string())),
                None => Err(CantCheckReason::Malformed),
            };
        }
        Err(CantCheckReason::UnsupportedAlgorithm(spki.algorithm.oid.to_string()))
    }

    /// Is there a signature by `cert`'s key that we check and that's safe to go by?
    pub(super) fn is_usable(cert: &Certificate) -> bool {
        let spki = cert.tbs_certificate().subject_public_key_info();
        let own = &spki.algorithm;
        if own.oid == RSA_PSS && own.parameters.is_none() {
            // For RSA-PSS alone, with any digest.
            let key = rsa::PublicKey::from_pkcs1_der(spki.subject_public_key.raw_bytes());
            return key.is_ok_and(|key| !Key::Rsa(key).is_outdated());
        }
        let digest = DigestAlg::of_signature(own);
        // The digest is one only where the key names it.
        (own.oid != RSA_PSS || digest.is_some_and(|d| !d.is_outdated()))
            && Key::read(cert, own, digest).is_ok_and(|key| !key.is_outdated())
    }

    /// Is `cert`'s key of the kind that signs with `algorithm`, RSA or ECDSA?
    pub(super) fn is_kind_for(cert: &Certificate, algorithm: &AlgorithmIdentifierOwned) -> bool {
        let key = cert.tbs_certificate().subject_public_key_info().algorithm.oid;
        if ECDSA_WITH.contains(&algorithm.oid) { key == EC_PUBLIC_KEY } else { key == RSA || key == RSA_PSS }
    }

    /// Its algorithm and size: "RSA 2048", "RSA-PSS 2048", "ECDSA P-256".
    fn name(&self) -> String {
        match self {
            Key::Rsa(k) => format!("RSA {}", rsa_bits(k)),
            Key::RsaPss(k, _) => format!("RSA-PSS {}", rsa_bits(k)),
            Key::P256(_) => "ECDSA P-256".to_string(),
            Key::P384(_) => "ECDSA P-384".to_string(),
        }
    }

    /// Is it too short to be safe? RSA keys of less than 2048 bits are.
    pub(super) fn is_outdated(&self) -> bool {
        match self {
            Key::Rsa(k) | Key::RsaPss(k, _) => rsa_bits(k) < 2048,
            Key::P256(_) | Key::P384(_) => false,
        }
    }

    /// Does `signature` sign the `digest` digest `hashed` with this key?
    pub(super) fn verifies(&self, digest: DigestAlg, hashed: &[u8], signature: &[u8]) -> bool {
        match self {
            Key::Rsa(k) => {
                let scheme = match digest {
                    DigestAlg::Sha1 => Pkcs1v15Sign::new::<Sha1>(),
                    DigestAlg::Sha256 => Pkcs1v15Sign::new::<Sha256>(),
                    DigestAlg::Sha384 => Pkcs1v15Sign::new::<Sha384>(),
                    DigestAlg::Sha512 => Pkcs1v15Sign::new::<Sha512>(),
                };
                k.verify(scheme, hashed, signature).is_ok()
            }
            Key::RsaPss(k, salt) => match digest {
                DigestAlg::Sha1 => k.verify(Pss::<Sha1>::new_with_salt(*salt), hashed, signature),
                DigestAlg::Sha256 => k.verify(Pss::<Sha256>::new_with_salt(*salt), hashed, signature),
                DigestAlg::Sha384 => k.verify(Pss::<Sha384>::new_with_salt(*salt), hashed, signature),
                DigestAlg::Sha512 => k.verify(Pss::<Sha512>::new_with_salt(*salt), hashed, signature),
            }
            .is_ok(),
            Key::P256(k) => {
                p256::ecdsa::Signature::from_der(signature).is_ok_and(|s| k.verify_prehash(hashed, &s).is_ok())
            }
            Key::P384(k) => {
                p384::ecdsa::Signature::from_der(signature).is_ok_and(|s| k.verify_prehash(hashed, &s).is_ok())
            }
        }
    }
}

/// The size of `key` in bits.
fn rsa_bits(key: &rsa::PublicKey) -> u32 {
    rsa::traits::PublicKeyParts::n(key).bit_width_vartime()
}

/// RSASSA-PSS parameters (RFC 8017, A.2.3).
struct PssParams {
    hash: ObjectIdentifier,
    /// The mask generation function and the hash it uses.
    mgf: ObjectIdentifier,
    mgf_hash: ObjectIdentifier,
    salt_len: usize,
}

impl PssParams {
    fn of(algorithm: &AlgorithmIdentifierOwned) -> Option<PssParams> {
        PssParams::read(&algorithm.parameters.as_ref()?.to_der().ok()?)
    }

    /// `RSASSA-PSS-params ::= SEQUENCE { [0] hashAlgorithm DEFAULT sha1, [1] maskGenAlgorithm
    /// DEFAULT mgf1SHA1, [2] saltLength DEFAULT 20, [3] trailerField DEFAULT 1 }`, each
    /// explicitly tagged.
    fn read(der: &[u8]) -> Option<PssParams> {
        let mut params = PssParams { hash: SHA1, mgf: MGF1, mgf_hash: SHA1, salt_len: 20 };
        let sequence = AnyRef::from_der(der).ok()?;
        if sequence.tag() != Tag::Sequence {
            return None;
        }
        for item in items(sequence.value())? {
            if !item.tag().is_context_specific() {
                return None;
            }
            match item.tag().number().0 {
                0 => params.hash = AlgorithmIdentifierOwned::from_der(item.value()).ok()?.oid,
                1 => {
                    let mgf = AlgorithmIdentifierOwned::from_der(item.value()).ok()?;
                    params.mgf = mgf.oid;
                    params.mgf_hash = mgf.parameters?.decode_as::<AlgorithmIdentifierOwned>().ok()?.oid;
                }
                2 => params.salt_len = usize::try_from(u32::from_der(item.value()).ok()?).ok()?,
                // trailerField: only 1 (0xBC) is defined.
                3 if u8::from_der(item.value()).ok()? == 1 => {}
                _ => return None,
            }
        }
        Some(params)
    }
}

/// The moment GeneralizedTime `value` names: `YYYYMMDDHHMMSS`, maybe a fraction of a second
/// (RFC 3161 allows one), then `Z`.
fn generalized_time(value: &[u8]) -> Option<SystemTime> {
    let s = std::str::from_utf8(value).ok()?.strip_suffix('Z')?;
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    if whole.len() != 14 || !whole.bytes().all(|b| b.is_ascii_digit()) || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let time = GeneralizedTime::from_der(
        &AnyRef::new(Tag::GeneralizedTime, format!("{whole}Z").as_bytes()).ok()?.to_der().ok()?,
    )
    .ok()?;
    Some(UNIX_EPOCH + time.to_unix_duration())
}

/// What we read of a timestamp token's `TSTInfo` (RFC 3161): the digest it stamps and when.
struct TstInfo {
    imprint_alg: ObjectIdentifier,
    imprinted: Vec<u8>,
    gen_time: SystemTime,
}

impl FixedTag for TstInfo {
    const TAG: Tag = Tag::Sequence;
}

impl<'a> DecodeValue<'a> for TstInfo {
    type Error = der::Error;

    /// `TSTInfo ::= SEQUENCE { version, policy, messageImprint, serialNumber, genTime, ... }`,
    /// `MessageImprint ::= SEQUENCE { hashAlgorithm, hashedMessage OCTET STRING }`; what follows
    /// `genTime` is skipped.
    fn decode_value<R: Reader<'a>>(reader: &mut R, _header: Header) -> der::Result<Self> {
        let _version: u8 = reader.decode()?;
        let _policy: ObjectIdentifier = reader.decode()?;
        let (imprint_alg, imprinted) = reader.sequence(|r| {
            let alg: AlgorithmIdentifierOwned = r.decode()?;
            let hashed: OctetString = r.decode()?;
            Ok::<_, der::Error>((alg.oid, hashed.as_bytes().to_vec()))
        })?;
        let _serial: der::asn1::Int = reader.decode()?;
        let gen_time: AnyRef<'a> = reader.decode()?;
        if gen_time.tag() != Tag::GeneralizedTime {
            return Err(der::Tag::GeneralizedTime.value_error().into());
        }
        let gen_time = generalized_time(gen_time.value()).ok_or_else(|| Tag::GeneralizedTime.value_error())?;
        while !reader.is_finished() {
            let _: AnyRef<'a> = reader.decode()?;
        }
        Ok(TstInfo { imprint_alg, imprinted, gen_time })
    }
}

#[cfg(test)]
mod tests {
    use der::{Decode, Encode};

    use super::super::test_signing::Signer;
    use super::*;

    /// The RSA signer's certificate, its subject and issuer (both "Test Signer RSA") renamed
    /// `name`, which takes as many bytes.
    fn named(name: &str) -> Certificate {
        let (old, new) = (b"Test Signer RSA", name.as_bytes());
        assert_eq!(new.len(), old.len());
        let mut der = Signer::Rsa.certificate().to_der().unwrap();
        while let Some(at) = der.windows(old.len()).position(|w| w == old) {
            der[at..at + old.len()].copy_from_slice(new);
        }
        Certificate::from_der(&der).unwrap()
    }

    #[test]
    fn a_certificates_names_are_on_one_line_and_turn_no_text_around() {
        let cert = named("A\n\u{2028}\u{202e}B\0\u{2066}de");
        assert_eq!(signer_name(&cert).as_deref(), Some("A  B de"));
        let details = certificate_details(&cert);
        for name in [details.subject, details.issuer] {
            assert!(!name.contains(['\n', '\0', '\u{2028}', '\u{202e}', '\u{2066}']), "{name:?}");
        }
        let blank = named("\0\n\u{202e}\u{202d}\u{202c}\u{2069}\t");
        assert_eq!(signer_name(&blank), None, "a name with nothing to see is none");
    }
}
