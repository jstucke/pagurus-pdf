//! TEST ONLY: signing PDFs with the throwaway keys in `fixtures/test-signer-*.pem`, for the
//! signatures module's tests and the fixtures (`examples/make_fixture.rs` includes this file, so
//! it uses no `crate::` paths). Its output is stable: RSA PKCS#1 v1.5 and ECDSA (RFC 6979) are
//! deterministic, RSA-PSS takes its salt from a fixed sequence, and signing times are given.

// The fixtures use some of it, the tests the rest.
#![allow(dead_code)]

use std::convert::Infallible;
use std::str::FromStr;
use std::time::Duration;

use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{
    CertificateSet, EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos,
};
use der::asn1::{Any, BitString, GeneralizedTime, ObjectIdentifier, OctetString, SetOfVec, UtcTime};
use der::{Decode, Encode, Tag, TagNumber};
use p256::ecdsa::signature::hazmat::PrehashSigner;
use rsa::pkcs8::DecodePrivateKey;
use rsa::{Pkcs1v15Sign, Pss};
use sha1::Sha1;
use sha2::{Digest as _, Sha256, Sha384, Sha512};
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::ext::Extension;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectKeyIdentifier};
use x509_cert::name::Name;
use x509_cert::spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};

/// The room a signature's `/Contents` takes, in hex digits.
pub const CONTENTS_HEX_DIGITS: usize = 8192;

/// A signature dictionary's `/ByteRange` before signing; [`sign_last`] fills it in.
pub const BYTE_RANGE_PLACEHOLDER: &str = "/ByteRange [0 ********** ********** **********]";

/// A signature dictionary of sub-filter `sub_filter` with `entries` added, ready for
/// [`sign_last`]: its `/ByteRange` and `/Contents` are placeholders.
pub fn signature_dict(sub_filter: &str, entries: &str) -> String {
    let zeros = "0".repeat(CONTENTS_HEX_DIGITS);
    format!(
        "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /{sub_filter} {BYTE_RANGE_PLACEHOLDER} /Contents <{zeros}>{entries} >>"
    )
}

/// Signs the last signature dictionary in `pdf` (the last [`BYTE_RANGE_PLACEHOLDER`]) with
/// `cms`: fills in its byte range, the whole file but its `/Contents`, and puts the CMS
/// `cms` makes of those bytes in its `/Contents`.
pub fn sign_last(pdf: &mut [u8], cms: &Cms) {
    sign_last_with(pdf, |signed| cms.build(signed));
}

/// [`sign_last`], with the CMS `make` makes of the bytes signed.
pub fn sign_last_with(pdf: &mut [u8], make: impl FnOnce(&[u8]) -> Vec<u8>) {
    sign_last_with_gap(pdf, 0, make);
}

/// [`sign_last_with`], but with the byte range's gap starting `wider` bytes before the
/// `/Contents` hex string: a byte range no checker should accept, signed over the bytes it names.
pub fn sign_last_with_gap(pdf: &mut [u8], wider: usize, make: impl FnOnce(&[u8]) -> Vec<u8>) {
    let placeholder = BYTE_RANGE_PLACEHOLDER.as_bytes();
    let at = pdf.windows(placeholder.len()).rposition(|w| w == placeholder).expect("a byte range to fill in");
    let key = b"/Contents <";
    let from = at + pdf[at..].windows(key.len()).position(|w| w == key).expect("its /Contents") + key.len() - 1;
    let to = from + pdf[from..].iter().position(|&b| b == b'>').expect("the end of its /Contents") + 1;
    let gap = from - wider;
    let range = format!("/ByteRange [0 {gap:010} {to:010} {:010}]", pdf.len() - to);
    pdf[at..at + range.len()].copy_from_slice(range.as_bytes());
    let signed = [&pdf[..gap], &pdf[to..]].concat();
    let hex: String = make(&signed).iter().map(|b| format!("{b:02X}")).collect();
    assert!(hex.len() <= to - from - 2, "the CMS fits its /Contents");
    pdf[from + 1..from + 1 + hex.len()].copy_from_slice(hex.as_bytes());
}

/// The `/Contents` of an `adbe.x509.rsa_sha1` signature of `signed` by the RSA signer: the
/// PKCS#1 v1.5 SHA-1 signature as a DER OCTET STRING (the certificate goes in `/Cert`).
pub fn x509_rsa_sha1(signed: &[u8]) -> Vec<u8> {
    let Key::Rsa(key) = Signer::Rsa.key() else { unreachable!("the RSA signer's key is RSA") };
    let sig = key.sign_with_rng(&mut FixedRng(7), Pkcs1v15Sign::new::<Sha1>(), &Sha1::digest(signed)).unwrap();
    octets(sig).to_der().unwrap()
}

/// One of the test signers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signer {
    /// "Test Signer RSA", RSA 2048.
    Rsa,
    /// "Test Signer Short", RSA 1024: too short to be safe.
    ShortRsa,
    /// "Test Signer EC", ECDSA P-256.
    Ec,
    /// "Test Timestamp Service", ECDSA P-384.
    Tsa,
}

impl Signer {
    fn pem(self) -> &'static str {
        match self {
            Signer::Rsa => include_str!("../../../fixtures/test-signer-rsa.pem"),
            Signer::ShortRsa => include_str!("../../../fixtures/test-signer-rsa-short.pem"),
            Signer::Ec => include_str!("../../../fixtures/test-signer-ec.pem"),
            Signer::Tsa => include_str!("../../../fixtures/test-signer-tsa.pem"),
        }
    }

    /// Its certificate.
    pub fn certificate(self) -> Certificate {
        Certificate::from_der(&pem_block(self.pem(), "CERTIFICATE")).expect("a test certificate")
    }

    /// Its private key, as PKCS #8.
    pub fn key_der(self) -> Vec<u8> {
        pem_block(self.pem(), "PRIVATE KEY")
    }

    fn key(self) -> Key {
        let der = self.key_der();
        match self {
            Signer::Rsa | Signer::ShortRsa => Key::Rsa(rsa::PrivateKey::from_pkcs8_der(&der).expect("an RSA key")),
            Signer::Ec => Key::P256(p256::ecdsa::SigningKey::from_pkcs8_der(&der).expect("a P-256 key")),
            Signer::Tsa => Key::P384(p384::ecdsa::SigningKey::from_pkcs8_der(&der).expect("a P-384 key")),
        }
    }
}

/// The DER of `pem`'s block labeled `label`.
fn pem_block(pem: &str, label: &str) -> Vec<u8> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let from = pem.find(&begin).expect("the block");
    let to = pem[from..].find(&end).expect("its end") + from + end.len();
    der::pem::decode_vec(&pem.as_bytes()[from..to]).expect("a PEM block").1
}

enum Key {
    Rsa(rsa::PrivateKey),
    P256(p256::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
}

/// A digest algorithm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digest {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Digest {
    fn oid(self) -> ObjectIdentifier {
        ObjectIdentifier::new_unwrap(match self {
            Digest::Sha1 => "1.3.14.3.2.26",
            Digest::Sha256 => "2.16.840.1.101.3.4.2.1",
            Digest::Sha384 => "2.16.840.1.101.3.4.2.2",
            Digest::Sha512 => "2.16.840.1.101.3.4.2.3",
        })
    }

    fn algorithm(self) -> AlgorithmIdentifierOwned {
        AlgorithmIdentifierOwned { oid: self.oid(), parameters: None }
    }

    pub fn hash(self, data: &[u8]) -> Vec<u8> {
        match self {
            Digest::Sha1 => Sha1::digest(data).to_vec(),
            Digest::Sha256 => Sha256::digest(data).to_vec(),
            Digest::Sha384 => Sha384::digest(data).to_vec(),
            Digest::Sha512 => Sha512::digest(data).to_vec(),
        }
    }
}

/// What the CMS holds, as a `/SubFilter` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// Nothing (`adbe.pkcs7.detached`).
    Detached,
    /// The SHA-1 digest of the bytes signed (`adbe.pkcs7.sha1`).
    Sha1Digest,
    /// A timestamp token's `TSTInfo` stamping the bytes' digest (`ETSI.RFC3161`).
    Timestamp,
}

/// A CMS `SignedData` to make.
#[derive(Clone, Debug)]
pub struct Cms {
    pub signer: Signer,
    pub digest: Digest,
    /// RSA-PSS rather than PKCS#1 v1.5 (RSA only).
    pub pss: bool,
    pub content: Content,
    /// With signed attributes (content type, message digest, signing time), as signers write
    /// them; else the signature signs the content's digest itself.
    pub signed_attrs: bool,
    /// The signing time (or a timestamp's `genTime`), in seconds since 1970.
    pub time: u64,
    /// Name the signer by its subject key identifier rather than issuer and serial number.
    pub by_key_id: bool,
    /// Carry the signer's certificate.
    pub with_certificate: bool,
    /// Name a second signer: the same one again, by its subject key identifier.
    pub two_signers: bool,
    /// Leave the content type out of the signed attributes.
    pub without_content_type: bool,
    /// Write the signed attributes unsorted (in reverse DER order), and sign them as written.
    pub unsorted_attrs: bool,
    /// Write a timestamp's `genTime` with a fraction of a second (`…SS.25Z`).
    pub fractional_gen_time: bool,
    /// Carry an OCSP response in `crls` (an `OtherRevocationInfoFormat`, RFC 5940).
    pub ocsp_in_crls: bool,
    /// The certificate it signs with rather than the signer's own, for the signer's key.
    pub certificate: Option<Certificate>,
    /// Certificates it carries besides the signer's.
    pub carried: Vec<Certificate>,
    /// Leave the signing time out of the signed attributes.
    pub without_signing_time: bool,
    /// Name this certificate as the signer's in the signed attributes, by its SHA-256 digest, or
    /// (true) the older way by its SHA-1 digest.
    pub names_certificate: Option<(Certificate, bool)>,
}

/// 2026-12-14 09:30:00 UTC.
pub const SIGNING_TIME: u64 = 1_797_240_600;

impl Cms {
    /// A detached signature by `signer` with signed attributes, signed at [`SIGNING_TIME`].
    pub fn new(signer: Signer, digest: Digest) -> Cms {
        Cms {
            signer,
            digest,
            pss: false,
            content: Content::Detached,
            signed_attrs: true,
            time: SIGNING_TIME,
            by_key_id: false,
            with_certificate: true,
            two_signers: false,
            without_content_type: false,
            unsorted_attrs: false,
            fractional_gen_time: false,
            ocsp_in_crls: false,
            certificate: None,
            carried: Vec::new(),
            without_signing_time: false,
            names_certificate: None,
        }
    }

    /// The DER of the `ContentInfo` signing `signed`.
    pub fn build(&self, signed: &[u8]) -> Vec<u8> {
        let data = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
        let tst_info = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.1.4");
        let (econtent_type, econtent) = match self.content {
            Content::Detached => (data, None),
            Content::Sha1Digest => (data, Some(Digest::Sha1.hash(signed))),
            Content::Timestamp => (tst_info, Some(self.tst_info(signed))),
        };
        let message = econtent.as_deref().unwrap_or(signed);
        let cert = self.certificate.clone().unwrap_or_else(|| self.signer.certificate());
        let mut attrs =
            vec![attribute("1.2.840.113549.1.9.4", Any::encode_from(&octets(self.digest.hash(message))).unwrap())];
        if !self.without_content_type {
            attrs.push(attribute("1.2.840.113549.1.9.3", Any::encode_from(&econtent_type).unwrap()));
        }
        if self.content != Content::Timestamp && !self.without_signing_time {
            let time = UtcTime::from_unix_duration(Duration::from_secs(self.time)).unwrap();
            attrs.push(attribute("1.2.840.113549.1.9.5", Any::encode_from(&time).unwrap()));
        }
        if let Some((named, sha1)) = &self.names_certificate {
            // SigningCertificate(V2) { certs { ESSCertID(v2) { certHash } } }
            let (oid, digest) = match sha1 {
                true => ("1.2.840.113549.1.9.16.2.12", Digest::Sha1),
                false => ("1.2.840.113549.1.9.16.2.47", Digest::Sha256),
            };
            let hash = octets(digest.hash(&named.to_der().unwrap())).to_der().unwrap();
            let value = sequence(&[sequence(&[sequence(&[hash])])]);
            attrs.push(attribute(oid, Any::from_der(&value).unwrap()));
        }
        let attrs: SetOfVec<Attribute> = SetOfVec::try_from(attrs).unwrap();
        // The attributes' content sorted (as the CMS gets encoded) and as written.
        let sorted: Vec<u8> = attrs.iter().flat_map(|a| a.to_der().unwrap()).collect();
        let written: Vec<u8> = if self.unsorted_attrs {
            attrs.iter().collect::<Vec<_>>().iter().rev().flat_map(|a| a.to_der().unwrap()).collect()
        } else {
            sorted.clone()
        };
        let to_sign = if self.signed_attrs {
            Any::new(Tag::Set, written.clone()).unwrap().to_der().unwrap()
        } else {
            message.to_vec()
        };
        let (signature_algorithm, signature) = self.sign(&self.digest.hash(&to_sign));
        let sid = if self.by_key_id {
            let (_, ski) = cert.tbs_certificate().get_extension::<SubjectKeyIdentifier>().unwrap().expect("a key id");
            SignerIdentifier::SubjectKeyIdentifier(ski)
        } else {
            SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: cert.tbs_certificate().issuer().clone(),
                serial_number: cert.tbs_certificate().serial_number().clone(),
            })
        };
        let mut signer_infos = Vec::new();
        if self.two_signers {
            let (_, ski) = cert.tbs_certificate().get_extension::<SubjectKeyIdentifier>().unwrap().expect("a key id");
            signer_infos.push(SignerInfo {
                version: CmsVersion::V3,
                sid: SignerIdentifier::SubjectKeyIdentifier(ski),
                digest_alg: self.digest.algorithm(),
                signed_attrs: self.signed_attrs.then(|| attrs.clone()),
                signature_algorithm: signature_algorithm.clone(),
                signature: octets(signature.clone()),
                unsigned_attrs: None,
            });
        }
        signer_infos.push(SignerInfo {
            version: if self.by_key_id { CmsVersion::V3 } else { CmsVersion::V1 },
            sid,
            digest_alg: self.digest.algorithm(),
            signed_attrs: self.signed_attrs.then_some(attrs),
            signature_algorithm,
            signature: octets(signature),
            unsigned_attrs: None,
        });
        let carried = [cert].into_iter().chain(self.carried.iter().cloned()).map(CertificateChoices::Certificate);
        let certificates =
            self.with_certificate.then(|| CertificateSet(SetOfVec::try_from(carried.collect::<Vec<_>>()).unwrap()));
        let signed_data = SignedData {
            version: if self.by_key_id || self.content == Content::Timestamp { CmsVersion::V3 } else { CmsVersion::V1 },
            digest_algorithms: SetOfVec::try_from(vec![self.digest.algorithm()]).unwrap(),
            encap_content_info: EncapsulatedContentInfo {
                econtent_type,
                econtent: econtent.map(|c| Any::encode_from(&octets(c)).unwrap()),
            },
            certificates,
            crls: None,
            signer_infos: SignerInfos(SetOfVec::try_from(signer_infos).unwrap()),
        };
        let mut signed_data = signed_data.to_der().unwrap();
        if self.ocsp_in_crls {
            // crls [1] { [1] IMPLICIT OtherRevocationInfoFormat { id-ri-ocsp-response, OCSPResponse } },
            // before signerInfos; the response a stand-in (`successful`, no body).
            let mut fields = tlvs(&signed_data[header_len(&signed_data)..]);
            let response = sequence(&[Any::new(Tag::Enumerated, vec![0]).unwrap().to_der().unwrap()]);
            let other = [ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.16.2").to_der().unwrap(), response].concat();
            let other = Any::new(Tag::ContextSpecific { constructed: true, number: TagNumber(1) }, other).unwrap();
            let crls = explicit(1, &other.to_der().unwrap());
            let last = fields.pop().unwrap();
            fields.extend([crls, last]);
            signed_data = sequence(&fields);
        }
        let mut der = ContentInfo {
            content_type: ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2"),
            content: Any::from_der(&signed_data).unwrap(),
        }
        .to_der()
        .unwrap();
        if self.signed_attrs && written != sorted {
            let at = der.windows(sorted.len()).position(|w| w == sorted).expect("the sorted attributes");
            der[at..at + written.len()].copy_from_slice(&written);
        }
        der
    }

    /// The DER of a `TSTInfo` stamping the digest of `signed` at `self.time`.
    fn tst_info(&self, signed: &[u8]) -> Vec<u8> {
        let imprint =
            sequence(&[self.digest.algorithm().to_der().unwrap(), octets(self.digest.hash(signed)).to_der().unwrap()]);
        let gen_time = GeneralizedTime::from_unix_duration(Duration::from_secs(self.time)).unwrap().to_der().unwrap();
        let gen_time = if self.fractional_gen_time {
            let whole = std::str::from_utf8(&gen_time[2..]).unwrap().strip_suffix('Z').unwrap();
            Any::new(Tag::GeneralizedTime, format!("{whole}.25Z").into_bytes()).unwrap().to_der().unwrap()
        } else {
            gen_time
        };
        sequence(&[
            1u8.to_der().unwrap(),
            ObjectIdentifier::new_unwrap("1.3.6.1.4.1.99999.1").to_der().unwrap(),
            imprint,
            42u8.to_der().unwrap(),
            gen_time,
        ])
    }

    /// The signature algorithm and the signature of the digest `hashed`.
    fn sign(&self, hashed: &[u8]) -> (AlgorithmIdentifierOwned, Vec<u8>) {
        let oid = ObjectIdentifier::new_unwrap;
        match self.signer.key() {
            Key::Rsa(key) if self.pss => {
                let sig = match self.digest {
                    Digest::Sha1 => key.sign_with_rng(&mut FixedRng(7), Pss::<Sha1>::new(), hashed),
                    Digest::Sha256 => key.sign_with_rng(&mut FixedRng(7), Pss::<Sha256>::new(), hashed),
                    Digest::Sha384 => key.sign_with_rng(&mut FixedRng(7), Pss::<Sha384>::new(), hashed),
                    Digest::Sha512 => key.sign_with_rng(&mut FixedRng(7), Pss::<Sha512>::new(), hashed),
                };
                let hash = self.digest.algorithm().to_der().unwrap();
                let mgf = sequence(&[oid("1.2.840.113549.1.1.8").to_der().unwrap(), hash.clone()]);
                let salt = u32::try_from(hashed.len()).unwrap().to_der().unwrap();
                let params = sequence(&[explicit(0, &hash), explicit(1, &mgf), explicit(2, &salt)]);
                let params = Some(Any::from_der(&params).unwrap());
                (AlgorithmIdentifierOwned { oid: oid("1.2.840.113549.1.1.10"), parameters: params }, sig.unwrap())
            }
            Key::Rsa(key) => {
                let sig = match self.digest {
                    Digest::Sha1 => key.sign_with_rng(&mut FixedRng(7), Pkcs1v15Sign::new::<Sha1>(), hashed),
                    Digest::Sha256 => key.sign_with_rng(&mut FixedRng(7), Pkcs1v15Sign::new::<Sha256>(), hashed),
                    Digest::Sha384 => key.sign_with_rng(&mut FixedRng(7), Pkcs1v15Sign::new::<Sha384>(), hashed),
                    Digest::Sha512 => key.sign_with_rng(&mut FixedRng(7), Pkcs1v15Sign::new::<Sha512>(), hashed),
                };
                (
                    AlgorithmIdentifierOwned { oid: oid("1.2.840.113549.1.1.1"), parameters: Some(Any::null()) },
                    sig.unwrap(),
                )
            }
            Key::P256(key) => {
                let sig: p256::ecdsa::Signature = key.sign_prehash(hashed).unwrap();
                (self.ecdsa_algorithm(), sig.to_der().as_bytes().to_vec())
            }
            Key::P384(key) => {
                let sig: p384::ecdsa::Signature = key.sign_prehash(hashed).unwrap();
                (self.ecdsa_algorithm(), sig.to_der().as_bytes().to_vec())
            }
        }
    }

    /// `ecdsa-with-` the digest.
    fn ecdsa_algorithm(&self) -> AlgorithmIdentifierOwned {
        let oid = match self.digest {
            Digest::Sha1 => "1.2.840.10045.4.1",
            Digest::Sha256 => "1.2.840.10045.4.3.2",
            Digest::Sha384 => "1.2.840.10045.4.3.3",
            Digest::Sha512 => "1.2.840.10045.4.3.4",
        };
        AlgorithmIdentifierOwned { oid: ObjectIdentifier::new_unwrap(oid), parameters: None }
    }
}

/// The key of a certificate to make: one of the test signers', or one of no other use, which is
/// its number 32 times over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertKey {
    Signer(Signer),
    /// The RSA signer's, for RSA-PSS with this digest (and a salt as long) alone.
    PssOnly(Digest),
    /// On P-256; not 0.
    Number(u8),
}

impl CertKey {
    fn public(self) -> SubjectPublicKeyInfoOwned {
        match self {
            CertKey::Signer(signer) => signer.certificate().tbs_certificate().subject_public_key_info().clone(),
            CertKey::PssOnly(digest) => SubjectPublicKeyInfoOwned {
                algorithm: self.sign(digest, b"").0,
                ..CertKey::Signer(Signer::Rsa).public()
            },
            CertKey::Number(n) => {
                let key = p256::ecdsa::SigningKey::from_slice(&[n; 32]).unwrap();
                let curve = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
                SubjectPublicKeyInfoOwned {
                    algorithm: AlgorithmIdentifierOwned {
                        oid: ObjectIdentifier::new_unwrap("1.2.840.10045.2.1"),
                        parameters: Some(Any::encode_from(&curve).unwrap()),
                    },
                    subject_public_key: BitString::from_bytes(key.verifying_key().to_sec1_point(false).as_bytes())
                        .unwrap(),
                }
            }
        }
    }

    /// The signature algorithm, `digest` in its name, and the signature of `message`.
    fn sign(self, digest: Digest, message: &[u8]) -> (AlgorithmIdentifierOwned, Vec<u8>) {
        match self {
            CertKey::Signer(signer) => {
                let cms = Cms::new(signer, digest);
                let (mut algorithm, signature) = cms.sign(&digest.hash(message));
                if matches!(signer, Signer::Rsa | Signer::ShortRsa) {
                    algorithm.oid = ObjectIdentifier::new_unwrap(match digest {
                        Digest::Sha1 => "1.2.840.113549.1.1.5",
                        Digest::Sha256 => "1.2.840.113549.1.1.11",
                        Digest::Sha384 => "1.2.840.113549.1.1.12",
                        Digest::Sha512 => "1.2.840.113549.1.1.13",
                    });
                }
                (algorithm, signature)
            }
            CertKey::PssOnly(_) => Cms { pss: true, ..Cms::new(Signer::Rsa, digest) }.sign(&digest.hash(message)),
            CertKey::Number(n) => {
                let key = p256::ecdsa::SigningKey::from_slice(&[n; 32]).unwrap();
                let signature: p256::ecdsa::Signature = key.sign_prehash(&digest.hash(message)).unwrap();
                (Cms::new(Signer::Ec, digest).ecdsa_algorithm(), signature.to_der().as_bytes().to_vec())
            }
        }
    }
}

/// A certificate to make.
#[derive(Clone, Debug)]
pub struct Cert {
    /// The common names of its subject and its issuer, both of the organization "Pagurus PDF
    /// tests"; an empty one stands for a name with neither (`OU=Nameless`).
    pub subject: &'static str,
    pub issuer: &'static str,
    pub key: CertKey,
    pub issuer_key: CertKey,
    /// When it's valid, in seconds since 1970.
    pub valid: (u64, u64),
    /// The digest its issuer signs.
    pub digest: Digest,
    /// Is it a CA's (with room for this many more below it, if given)? None: no basic constraints.
    pub ca: Option<(bool, Option<u8>)>,
    pub key_usage: Option<KeyUsages>,
    pub extended_key_usage: Option<&'static str>,
    /// Another extension: its OID, and whether it's critical. Its value is an empty SEQUENCE.
    pub extension: Option<(&'static str, bool)>,
    /// Say it's of version 2, which has no extensions, rather than 3.
    pub version_2: bool,
}

/// Key number 1, the test root's.
pub const ROOT: CertKey = CertKey::Number(1);
/// Key number 2, the test intermediate's.
pub const INTERMEDIATE: CertKey = CertKey::Number(2);
pub const DAY: u64 = 24 * 60 * 60;

impl Cert {
    /// "Test Root", a self-signed CA certificate, valid from 2026 to 2036.
    pub fn root() -> Cert {
        Cert {
            subject: "Test Root",
            issuer: "Test Root",
            key: ROOT,
            issuer_key: ROOT,
            valid: (SIGNING_TIME - DAY, SIGNING_TIME + 3650 * DAY),
            digest: Digest::Sha256,
            ca: Some((true, None)),
            key_usage: Some(KeyUsages::KeyCertSign),
            extended_key_usage: None,
            extension: None,
            version_2: false,
        }
    }

    /// "Test Intermediate", a CA certificate issued under the test root.
    pub fn intermediate() -> Cert {
        Cert { subject: "Test Intermediate", key: INTERMEDIATE, ca: Some((true, Some(0))), ..Cert::root() }
    }

    /// "Test Signer Issued", a certificate for signing issued under the test intermediate, for
    /// the EC signer's key.
    pub fn issued() -> Cert {
        Cert {
            subject: "Test Signer Issued",
            issuer: "Test Intermediate",
            key: CertKey::Signer(Signer::Ec),
            issuer_key: INTERMEDIATE,
            ca: None,
            key_usage: Some(KeyUsages::NonRepudiation),
            ..Cert::root()
        }
    }

    /// The certificate, signed.
    pub fn make(&self) -> Certificate {
        let name = |cn: &str| match cn {
            "" => Name::from_str("OU=Nameless").unwrap().to_der().unwrap(),
            _ => Name::from_str(&format!("CN={cn},O=Pagurus PDF tests")).unwrap().to_der().unwrap(),
        };
        let time = |secs| UtcTime::from_unix_duration(Duration::from_secs(secs)).unwrap().to_der().unwrap();
        let extension = |oid: &str, critical, value: Vec<u8>| {
            Extension { extn_id: ObjectIdentifier::new_unwrap(oid), critical, extn_value: octets(value) }
                .to_der()
                .unwrap()
        };
        let mut extensions = Vec::new();
        if let Some((ca, path_len_constraint)) = self.ca {
            let value = BasicConstraints { ca, path_len_constraint }.to_der().unwrap();
            extensions.push(extension("2.5.29.19", true, value));
        }
        if let Some(usage) = self.key_usage {
            extensions.push(extension("2.5.29.15", true, KeyUsage(usage.into()).to_der().unwrap()));
        }
        if let Some(usage) = self.extended_key_usage {
            let value = ExtendedKeyUsage(vec![ObjectIdentifier::new_unwrap(usage)]).to_der().unwrap();
            extensions.push(extension("2.5.29.37", false, value));
        }
        if let Some((oid, critical)) = self.extension {
            extensions.push(extension(oid, critical, sequence(&[])));
        }
        let algorithm = self.issuer_key.sign(self.digest, b"").0.to_der().unwrap();
        // Its serial number: the first bytes of its subject's and its key's digest.
        let mut serial = Digest::Sha256.hash(format!("{} {:?}", self.subject, self.key).as_bytes())[..8].to_vec();
        serial[0] = serial[0] & 0x7f | 0x40;
        let mut fields = vec![
            explicit(0, &if self.version_2 { 1u8 } else { 2 }.to_der().unwrap()),
            Any::new(Tag::Integer, serial).unwrap().to_der().unwrap(),
            algorithm.clone(),
            name(self.issuer),
            sequence(&[time(self.valid.0), time(self.valid.1)]),
            name(self.subject),
            self.key.public().to_der().unwrap(),
        ];
        if !extensions.is_empty() {
            fields.push(explicit(3, &sequence(&extensions)));
        }
        let tbs = sequence(&fields);
        let signature = self.issuer_key.sign(self.digest, &tbs).1;
        let signature = BitString::from_bytes(&signature).unwrap().to_der().unwrap();
        Certificate::from_der(&sequence(&[tbs, algorithm, signature])).expect("a certificate")
    }
}

/// `certificate` as a PEM file.
pub fn pem_file(certificate: &Certificate) -> String {
    der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, &certificate.to_der().unwrap()).unwrap()
}

fn attribute(oid: &str, value: Any) -> Attribute {
    Attribute { oid: ObjectIdentifier::new_unwrap(oid), values: SetOfVec::try_from(vec![value]).unwrap() }
}

fn octets(bytes: Vec<u8>) -> OctetString {
    OctetString::new(bytes).unwrap()
}

/// The DER of a SEQUENCE of the DER items `items`.
fn sequence(items: &[Vec<u8>]) -> Vec<u8> {
    Any::new(Tag::Sequence, items.concat()).unwrap().to_der().unwrap()
}

/// The TLVs one after another in `bytes`, each as its DER.
fn tlvs(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut reader = der::SliceReader::new(bytes).unwrap();
    let mut out = Vec::new();
    while !der::Reader::is_finished(&reader) {
        out.push(Any::decode(&mut reader).unwrap().to_der().unwrap());
    }
    out
}

/// The length of the header of the TLV `der` starts with.
fn header_len(der: &[u8]) -> usize {
    if der[1] < 0x80 { 2 } else { 2 + usize::from(der[1] & 0x7f) }
}

/// `der`, a TLV, with indefinite lengths (BER) for it and its constructed values `levels - 1`
/// levels down: as streaming encoders write CMS.
pub fn indefinite(der: &[u8], levels: usize) -> Vec<u8> {
    let constructed = der[0] & 0x20 != 0;
    if levels == 0 || !constructed {
        return der.to_vec();
    }
    let value = &der[header_len(der)..];
    let inner: Vec<u8> = tlvs(value).iter().flat_map(|t| indefinite(t, levels - 1)).collect();
    [&[der[0], 0x80][..], &inner, &[0, 0]].concat()
}

/// The DER `der` explicitly tagged `[number]`.
fn explicit(number: u32, der: &[u8]) -> Vec<u8> {
    let tag = Tag::ContextSpecific { constructed: true, number: TagNumber(number) };
    Any::new(tag, der.to_vec()).unwrap().to_der().unwrap()
}

/// A fixed sequence of "random" bytes (xorshift), so that RSA-PSS salts, and the blinding, are
/// the same every run. Test-only: it's no source of randomness.
struct FixedRng(u64);

impl rand_core::TryRng for FixedRng {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        Ok(self.try_next_u64()? as u32)
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Ok(self.0)
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        for chunk in dst.chunks_mut(8) {
            let n = self.try_next_u64()?.to_le_bytes();
            chunk.copy_from_slice(&n[..chunk.len()]);
        }
        Ok(())
    }
}

impl rand_core::TryCryptoRng for FixedRng {}
