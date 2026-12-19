//! The CMS of a signature we make (RFC 5652): a detached `SignedData` by one signer, as PAdES
//! (ETSI EN 319 142-1) asks for it: the signed attributes are the content type, the message digest
//! and the signer's certificate by its hash, but no signing time, which is in the signature
//! dictionary. It carries the identity's whole certificate chain, byte for byte as given: `cms`'s
//! own type for certificates would write them anew, and not every certificate in use is written
//! as it would (its hash and its issuer's signature would no longer match).

use cms::cert::IssuerAndSerialNumber;
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{EncapsulatedContentInfo, SignerIdentifier, SignerInfo, SignerInfos};
use der::asn1::{Any, ObjectIdentifier, OctetString, SetOfVec};
use der::{Decode, Encode, Tag, TagNumber};
use rsa::pkcs1;
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::spki::AlgorithmIdentifierOwned;

use super::document::SignError;
use super::{SigningAlgorithm, SigningIdentity};
use crate::oids::{
    CONTENT_TYPE, DATA, EC_PUBLIC_KEY, ECDSA_WITH_SHA256, ECDSA_WITH_SHA384, MESSAGE_DIGEST, P256, P384, RSA,
    SIGNED_DATA,
};
use crate::signatures::{self, DigestAlg};

const SIGNING_CERTIFICATE_V2: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.47");

/// What the CMS of each signature by one identity has in common.
pub(super) struct CmsBuilder<'a> {
    identity: &'a dyn SigningIdentity,
    certificate: Certificate,
    digest: DigestAlg,
    /// How the CMS names the signature's algorithm.
    algorithm: AlgorithmIdentifierOwned,
    /// The most bytes a signature takes.
    max_signature_len: usize,
}

impl<'a> CmsBuilder<'a> {
    /// Signing with `identity`; an error if one of its certificates can't be read, or its own isn't
    /// for a key of its algorithm.
    pub(super) fn new(identity: &'a dyn SigningIdentity) -> Result<CmsBuilder<'a>, SignError> {
        // All of them are read, as the signature couldn't be checked with one that can't be.
        let certificates: Vec<Certificate> =
            identity.certificates().iter().map(|der| Certificate::from_der(der)).collect::<Result<_, _>>()?;
        let certificate = certificates.into_iter().next().ok_or(SignError::Certificate)?;
        let key = certificate.tbs_certificate().subject_public_key_info();
        let curve = key.algorithm.parameters.as_ref().and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
        let algorithm = |oid, parameters| AlgorithmIdentifierOwned { oid, parameters };
        // The lengths of ECDSA's: two numbers as long as the curve's, each maybe with a zero
        // before it, in DER.
        let (digest, algorithm, max_signature_len) = match (identity.algorithm(), key.algorithm.oid, curve) {
            (SigningAlgorithm::RsaSha256, RSA, _) => {
                let key = pkcs1::RsaPublicKeyRef::from_der(key.subject_public_key.raw_bytes())?;
                let len = key.modulus.as_bytes().len();
                (DigestAlg::Sha256, algorithm(RSA, Some(Any::null())), len)
            }
            (SigningAlgorithm::EcdsaP256Sha256, EC_PUBLIC_KEY, Some(P256)) => {
                (DigestAlg::Sha256, algorithm(ECDSA_WITH_SHA256, None), 72)
            }
            (SigningAlgorithm::EcdsaP384Sha384, EC_PUBLIC_KEY, Some(P384)) => {
                (DigestAlg::Sha384, algorithm(ECDSA_WITH_SHA384, None), 104)
            }
            _ => return Err(SignError::Certificate),
        };
        Ok(CmsBuilder { identity, certificate, digest, algorithm, max_signature_len })
    }

    /// Who signs, as the identity's certificate names them and the signature check shows them.
    pub(super) fn signer_name(&self) -> Option<String> {
        signatures::signer_name(&self.certificate)
    }

    /// The most bytes [`CmsBuilder::sign`] gives, worked out without the identity signing: a smart
    /// card may ask for its PIN each time it does.
    pub(super) fn max_len(&self) -> Result<usize, SignError> {
        let attributes = self.signed_attributes(&[])?;
        Ok(self.cms(attributes, vec![0; self.max_signature_len])?.len())
    }

    /// The DER of the CMS that signs `parts`, one after another; the identity signs once.
    pub(super) fn sign(&self, parts: &[&[u8]]) -> Result<Vec<u8>, SignError> {
        let attributes = self.signed_attributes(parts)?;
        let signature = self.identity.sign(&attributes.to_der()?)?;
        self.cms(attributes, signature)
    }

    /// The attributes signed for a signature of `parts`.
    fn signed_attributes(&self, parts: &[&[u8]]) -> Result<SetOfVec<Attribute>, SignError> {
        let digest = OctetString::new(self.digest.hash(parts))?;
        // SigningCertificateV2 ::= SEQUENCE { certs SEQUENCE OF ESSCertIDv2, ... }, ESSCertIDv2
        // ::= SEQUENCE { hashAlgorithm DEFAULT sha256, certHash OCTET STRING, ... } (RFC 5035).
        let cert_hash = OctetString::new(DigestAlg::Sha256.hash(&[&self.identity.certificates()[0]]))?;
        let cert_id = sequence(&[cert_hash.to_der()?])?;
        let signing_certificate = sequence(&[sequence(&[cert_id])?])?;
        let attribute = |oid, value| Ok::<_, der::Error>(Attribute { oid, values: SetOfVec::try_from(vec![value])? });
        Ok(SetOfVec::try_from(vec![
            attribute(CONTENT_TYPE, Any::encode_from(&DATA)?)?,
            attribute(MESSAGE_DIGEST, Any::encode_from(&digest)?)?,
            attribute(SIGNING_CERTIFICATE_V2, Any::from_der(&signing_certificate)?)?,
        ])?)
    }

    /// The DER of the CMS with `signature` of the signed `attributes`.
    fn cms(&self, attributes: SetOfVec<Attribute>, signature: Vec<u8>) -> Result<Vec<u8>, SignError> {
        let certificate = self.certificate.tbs_certificate();
        let digest_alg = AlgorithmIdentifierOwned { oid: self.digest.oid(), parameters: None };
        let signer_info = SignerInfo {
            version: CmsVersion::V1,
            sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: certificate.issuer().clone(),
                serial_number: certificate.serial_number().clone(),
            }),
            digest_alg: digest_alg.clone(),
            signed_attrs: Some(attributes),
            signature_algorithm: self.algorithm.clone(),
            signature: OctetString::new(signature)?,
            unsigned_attrs: None,
        };
        // Each once, in DER's order for a set.
        let mut certificates = self.identity.certificates().to_vec();
        certificates.sort();
        certificates.dedup();
        let certificates_tag = Tag::ContextSpecific { constructed: true, number: TagNumber(0) };
        // SignedData ::= SEQUENCE { version, digestAlgorithms SET, encapContentInfo,
        // certificates [0] IMPLICIT SET, signerInfos SET }
        let signed_data = sequence(&[
            CmsVersion::V1.to_der()?,
            SetOfVec::try_from(vec![digest_alg])?.to_der()?,
            EncapsulatedContentInfo { econtent_type: DATA, econtent: None }.to_der()?,
            Any::new(certificates_tag, certificates.concat())?.to_der()?,
            SignerInfos::try_from(vec![signer_info])?.to_der()?,
        ])?;
        Ok(ContentInfo { content_type: SIGNED_DATA, content: Any::from_der(&signed_data)? }.to_der()?)
    }
}

/// The DER of a SEQUENCE of the DER values `items`.
fn sequence(items: &[Vec<u8>]) -> der::Result<Vec<u8>> {
    Any::new(Tag::Sequence, items.concat())?.to_der()
}

#[cfg(test)]
mod tests {
    use cms::signed_data::SignedData;
    use der::{Reader, SliceReader, Tagged};

    use super::*;
    use crate::P12Identity;
    use crate::signatures::test_signing::Signer as TestSigner;
    use crate::signing::{SigningError, p12};

    /// The RSA test identity, but with `certificates`.
    struct Identity(P12Identity, Vec<Vec<u8>>);

    impl Identity {
        fn with(certificates: Vec<Vec<u8>>) -> Identity {
            let file = format!("{}/../fixtures/test-signer-rsa.p12", env!("CARGO_MANIFEST_DIR"));
            Identity(p12::open(&std::fs::read(file).unwrap(), "test").unwrap(), certificates)
        }
    }

    impl SigningIdentity for Identity {
        fn certificates(&self) -> &[Vec<u8>] {
            &self.1
        }

        fn algorithm(&self) -> SigningAlgorithm {
            self.0.algorithm()
        }

        fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SigningError> {
            self.0.sign(bytes)
        }
    }

    fn der_of(signer: TestSigner) -> Vec<u8> {
        signer.certificate().to_der().unwrap()
    }

    /// The CMS of a signature of `agreed` by `identity`, and how long it was said to get.
    fn cms(identity: &Identity) -> (Vec<u8>, usize) {
        let builder = CmsBuilder::new(identity).unwrap();
        (builder.sign(&[b"agr", b"eed"]).unwrap(), builder.max_len().unwrap())
    }

    fn items(contents: &[u8]) -> Vec<Any> {
        let mut reader = SliceReader::new(contents).unwrap();
        let mut items = Vec::new();
        while !reader.is_finished() {
            items.push(Any::decode(&mut reader).unwrap());
        }
        items
    }

    #[test]
    fn the_signed_attributes_are_the_three_pades_asks_for() {
        let certificate = der_of(TestSigner::Rsa);
        let (cms, max_len) = cms(&Identity::with(vec![certificate.clone()]));
        assert_eq!(cms.len(), max_len, "an RSA signature is as long as its key");
        let signed_data: SignedData = ContentInfo::from_der(&cms).unwrap().content.decode_as().unwrap();
        assert_eq!(signed_data.encap_content_info.econtent, None, "detached");
        let [signer] = signed_data.signer_infos.0.as_slice() else { panic!("one signer") };
        let attributes = signer.signed_attrs.as_ref().unwrap();
        let value = |oid| attributes.iter().find(|a| a.oid == oid).unwrap().values.get(0).unwrap();
        assert_eq!(attributes.len(), 3, "no signing time");
        assert_eq!(value(CONTENT_TYPE).decode_as::<ObjectIdentifier>().unwrap(), DATA);
        // `printf agreed | sha256sum`.
        let digest = "9eace41237dcecc2fd793cf88494b80062add70fac8358316003ac38866257da";
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(value(MESSAGE_DIGEST).value()), digest);
        // SigningCertificateV2 { certs { ESSCertIDv2 { certHash } } }, the hash of the fixture's
        // certificate by `openssl x509 -fingerprint -sha256`.
        let within = |any: &Any| {
            let [item] = &items(any.value())[..] else { panic!("one value") };
            item.clone()
        };
        let hash = within(&within(&within(value(SIGNING_CERTIFICATE_V2))));
        assert_eq!(
            (hash.tag(), hex(hash.value())),
            (Tag::OctetString, "7e9ae2ded2acd6a1a91af546b0fa2f4dc63fdce54421d2609c68b3ed985910aa".to_string())
        );
    }

    /// `certificate` with its first extension that isn't critical saying so, which DER leaves
    /// out: some issuers write it nevertheless.
    fn saying_not_critical(certificate: &[u8]) -> Vec<u8> {
        let rebuilt = |any: &Any, items: &[Any]| {
            let contents: Vec<u8> = items.iter().flat_map(|i| i.to_der().unwrap()).collect();
            Any::new(any.tag(), contents).unwrap()
        };
        let cert = Any::from_der(certificate).unwrap();
        let mut parts = items(cert.value());
        let mut tbs = items(parts[0].value());
        let tagged = tbs.last().unwrap().clone();
        let list = items(tagged.value()).remove(0);
        let mut extensions = items(list.value());
        let plain = extensions.iter_mut().find(|e| items(e.value()).len() == 2).expect("one not critical");
        let mut fields = items(plain.value());
        fields.insert(1, Any::new(Tag::Boolean, [0]).unwrap());
        *plain = rebuilt(plain, &fields);
        *tbs.last_mut().unwrap() = rebuilt(&tagged, &[rebuilt(&list, &extensions)]);
        parts[0] = rebuilt(&parts[0], &tbs);
        rebuilt(&cert, &parts).to_der().unwrap()
    }

    #[test]
    fn the_whole_chain_is_carried_as_given_each_certificate_once() {
        let odd = saying_not_critical(&der_of(TestSigner::Ec));
        assert_ne!(Certificate::from_der(&odd).unwrap().to_der().unwrap(), odd, "written anew it would change");
        let (rsa, tsa) = (der_of(TestSigner::Rsa), der_of(TestSigner::Tsa));
        let (cms, _) = cms(&Identity::with(vec![rsa.clone(), tsa.clone(), odd.clone(), tsa.clone()]));
        // ContentInfo { type, [0] { SignedData { version, digests, content, [0] certificates, ... } } }
        let content = items(Any::from_der(&cms).unwrap().value()).remove(1);
        let signed_data = items(content.value()).remove(0);
        let carried: Vec<Vec<u8>> =
            items(items(signed_data.value())[3].value()).iter().map(|c| c.to_der().unwrap()).collect();
        let mut expected = [rsa, tsa, odd];
        expected.sort();
        assert!(carried == expected, "{} certificates", carried.len());
    }

    #[test]
    fn an_identity_without_a_certificate_for_its_key_is_refused() {
        let (rsa, ec) = (der_of(TestSigner::Rsa), der_of(TestSigner::Ec));
        let damaged = rsa[..rsa.len() - 1].to_vec();
        for certificates in [vec![], vec![ec], vec![damaged.clone()], vec![rsa, damaged]] {
            let identity = Identity::with(certificates);
            assert_eq!(CmsBuilder::new(&identity).err(), Some(SignError::Certificate));
        }
    }
}
