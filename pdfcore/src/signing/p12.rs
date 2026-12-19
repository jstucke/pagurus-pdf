//! Reading a signing identity from a .p12 (PKCS #12, .pfx) file: our own reader on RustCrypto
//! (ADR 0010, RFC 7292). The file holds "safes", most of them encrypted with the password, and in
//! them "bags" with certificates and the private key, encrypted once more; a MAC over them all,
//! made with the password too, says whether the password is right.

use std::fmt;

use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt, InnerIvInit};
use cms::content_info::ContentInfo;
use der::asn1::{Any, AnyRef, ObjectIdentifier, OctetString, OctetStringRef};
use der::{Decode, ErrorKind, Reader, SliceReader, Tagged};
use des::TdesEde3;
use hmac::{Hmac, KeyInit, Mac};
use pkcs5::pbes2::{self, Kdf};
use pkcs12::kdf::{Pkcs12KeyType, derive_key};
use pkcs12::pbe_params::{EncryptedPrivateKeyInfo, Pkcs12PbeParams};
use pkcs12::{MacData, Pfx};
use rc2::Rc2;
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::{DecodePrivateKey, PrivateKeyInfoRef};
use rsa::signature::Signer;
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};
use x509_cert::Certificate;
use x509_cert::spki::{AlgorithmIdentifierOwned, AlgorithmIdentifierRef};
use zeroize::Zeroizing;

use super::ber::to_der;
use super::{SigningAlgorithm, SigningError, SigningIdentity};
use crate::oids::{DATA, EC_PUBLIC_KEY, P256, P384, RSA, SHA1, SHA256, SHA384, SHA512};

const ENCRYPTED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.6");
const SHA224: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.4");
const PBMAC1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.14");

/// The most rounds of key derivation a file may ask for, so a damaged one doesn't keep us busy
/// for minutes: many times what programs write (2,048 to 600,000).
const MAX_ROUNDS: u32 = 10_000_000;

/// The longest private key read, in bytes of its DER, as `rsa` works on one of any size for as
/// long as it takes: more than one of 8192 bits has, the largest whose certificate it reads.
const MAX_KEY_LEN: usize = 8192;

/// A signing identity read from a .p12 file. Its key is wiped when it's dropped.
pub struct P12Identity {
    certificates: Vec<Vec<u8>>,
    key: Key,
}

impl fmt::Debug for P12Identity {
    /// Nothing of its key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("P12Identity").field("algorithm", &self.algorithm()).finish_non_exhaustive()
    }
}

impl SigningIdentity for P12Identity {
    fn certificates(&self) -> &[Vec<u8>] {
        &self.certificates
    }

    fn algorithm(&self) -> SigningAlgorithm {
        match self.key {
            Key::Rsa(_) => SigningAlgorithm::RsaSha256,
            Key::P256(_) => SigningAlgorithm::EcdsaP256Sha256,
            Key::P384(_) => SigningAlgorithm::EcdsaP384Sha384,
        }
    }

    fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SigningError> {
        let signature = match &self.key {
            Key::Rsa(key) => key.try_sign(bytes).map(|s: rsa::pkcs1v15::Signature| Box::<[u8]>::from(s).into_vec()),
            Key::P256(key) => key.try_sign(bytes).map(|s: p256::ecdsa::Signature| s.to_der().as_bytes().to_vec()),
            Key::P384(key) => key.try_sign(bytes).map(|s: p384::ecdsa::Signature| s.to_der().as_bytes().to_vec()),
        };
        signature.map_err(|e| SigningError(e.to_string()))
    }
}

/// Why a .p12 file doesn't give a signing identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum P12Error {
    /// The password doesn't match the file's MAC, so it's wrong, or the file was changed.
    WrongPassword,
    /// Not a .p12 file, or a damaged one.
    Malformed,
    /// Encrypted, or its MAC made, with an algorithm we don't support (its name or OID).
    UnsupportedEncryption(String),
    /// It has no MAC made with a password, so whether the password is right can't be told.
    NoMac,
    /// Its private key isn't encrypted.
    KeyNotEncrypted,
    /// It doesn't have exactly one private key.
    NotOneKey,
    /// It has no certificate for its private key.
    NoCertificate,
    /// Its key isn't RSA, or ECDSA on P-256 or P-384.
    UnsupportedKey,
}

impl fmt::Display for P12Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            P12Error::WrongPassword => f.write_str("Wrong password, or the file is damaged"),
            P12Error::Malformed => f.write_str("This isn't a .p12 file, or it's damaged"),
            P12Error::UnsupportedEncryption(s) => write!(f, "This file's encryption ({s}) isn't supported"),
            P12Error::NoMac => {
                f.write_str("This file's password can't be checked, as it has no checksum (MAC) made with one")
            }
            P12Error::KeyNotEncrypted => f.write_str("This file's private key isn't encrypted"),
            P12Error::NotOneKey => f.write_str("This file doesn't have exactly one private key"),
            P12Error::NoCertificate => f.write_str("This file has no certificate for its private key"),
            P12Error::UnsupportedKey => f.write_str("This signing identity's key type isn't supported"),
        }
    }
}

impl std::error::Error for P12Error {}

/// For what doesn't decode.
impl From<der::Error> for P12Error {
    fn from(_: der::Error) -> P12Error {
        P12Error::Malformed
    }
}

/// The signing identity in the .p12 file with bytes `file`, opened with `password`.
pub fn open(file: &[u8], password: &str) -> Result<P12Identity, P12Error> {
    let pfx = Pfx::from_der(&to_der(file).ok_or(P12Error::Malformed)?)?;
    if pfx.auth_safe.content_type != DATA {
        return Err(P12Error::NoMac);
    }
    let safes = pfx.auth_safe.content.decode_as::<OctetString>()?;
    let mac = pfx.mac_data.ok_or(P12Error::NoMac)?;
    let password = Password::checked(password, &mac, safes.as_bytes())?;

    let mut bags = Bags::default();
    for safe in Vec::<ContentInfo>::from_der(&to_der(safes.as_bytes()).ok_or(P12Error::Malformed)?)? {
        match safe.content_type {
            DATA => bags.read(safe.content.decode_as::<OctetString>()?.as_bytes(), false, &password)?,
            ENCRYPTED_DATA => bags.read(&decrypt_safe(safe.content.to_ref(), &password)?, true, &password)?,
            other => return Err(unsupported(other)),
        }
    }
    let [key] = &bags.keys[..] else { return Err(P12Error::NotOneKey) };
    let key = Key::read(key)?;
    let signer = bags.certificates.iter().position(|c| key.is_of(c)).ok_or(P12Error::NoCertificate)?;
    bags.certificates[..=signer].rotate_right(1);
    Ok(P12Identity { certificates: bags.certificates, key })
}

/// A password that opens the file.
struct Password<'a> {
    text: &'a str,
    /// As the file format's own key derivation takes it: UTF-16, big-endian, with a zero at the
    /// end.
    utf16: Zeroizing<Vec<u8>>,
}

impl<'a> Password<'a> {
    /// `text`, if `mac` is the MAC of `safes` made with it.
    fn checked(text: &'a str, mac: &MacData, safes: &[u8]) -> Result<Password<'a>, P12Error> {
        let mut utf16 = Zeroizing::new(Vec::with_capacity(2 * text.len() + 2));
        text.encode_utf16().chain([0]).for_each(|unit| utf16.extend(unit.to_be_bytes()));
        if mac_matches(&utf16, mac, safes)? {
            return Ok(Password { text, utf16 });
        }
        // Some programs take an empty password as none: without the zero.
        if text.is_empty() && mac_matches(&[], mac, safes)? {
            return Ok(Password { text, utf16: Zeroizing::default() });
        }
        Err(P12Error::WrongPassword)
    }

    /// The key, `key_len` bytes long, and the 8-byte IV for the format's own encryption schemes
    /// with parameters `params`.
    fn key_and_iv(&self, params: &Any, key_len: usize) -> Result<(Zeroizing<Vec<u8>>, Vec<u8>), P12Error> {
        let params = params.decode_as::<Pkcs12PbeParams>()?;
        let (salt, rounds) = (params.salt.as_bytes(), checked_rounds(params.iterations)?);
        let key = derive_key::<Sha1>(&self.utf16, salt, Pkcs12KeyType::EncryptionKey, rounds, key_len)?;
        let iv = derive_key::<Sha1>(&self.utf16, salt, Pkcs12KeyType::Iv, rounds, 8)?;
        Ok((Zeroizing::new(key), iv))
    }
}

/// Is `mac` the MAC of `safes` with the password `utf16`?
fn mac_matches(utf16: &[u8], mac: &MacData, safes: &[u8]) -> Result<bool, P12Error> {
    match mac.mac.algorithm.oid {
        SHA1 => mac_matches_with::<Sha1>(utf16, mac, safes),
        SHA224 => mac_matches_with::<Sha224>(utf16, mac, safes),
        SHA256 => mac_matches_with::<Sha256>(utf16, mac, safes),
        SHA384 => mac_matches_with::<Sha384>(utf16, mac, safes),
        SHA512 => mac_matches_with::<Sha512>(utf16, mac, safes),
        other => Err(unsupported(other)),
    }
}

/// [`mac_matches`] for a MAC with digest `D`.
fn mac_matches_with<D>(utf16: &[u8], mac: &MacData, safes: &[u8]) -> Result<bool, P12Error>
where
    D: Digest + hmac::digest::FixedOutputReset + hmac::digest::block_api::BlockSizeUser + hmac::EagerHash,
{
    let rounds = checked_rounds(mac.iterations)?;
    let key = derive_key::<D>(utf16, mac.mac_salt.as_bytes(), Pkcs12KeyType::Mac, rounds, <D as Digest>::output_size());
    let key = Zeroizing::new(key?);
    let mut computed = Hmac::<D>::new_from_slice(&key).map_err(|_| P12Error::Malformed)?;
    computed.update(safes);
    Ok(computed.verify_slice(mac.mac.digest.as_bytes()).is_ok())
}

/// `rounds` of key derivation, if it's a number we go along with.
fn checked_rounds<N: Copy + TryInto<u32>>(rounds: N) -> Result<N, P12Error> {
    let known = rounds.try_into().is_ok_and(|n| (1..=MAX_ROUNDS).contains(&n));
    known.then_some(rounds).ok_or(P12Error::Malformed)
}

/// What the file's safes hold that we look for.
#[derive(Default)]
struct Bags {
    /// The private keys, each as PKCS #8.
    keys: Vec<Zeroizing<Vec<u8>>>,
    /// The certificates as DER, each once.
    certificates: Vec<Vec<u8>>,
}

impl Bags {
    /// Adds what the safe with contents `safe` holds, which were `encrypted` in the file.
    fn read(&mut self, safe: &[u8], encrypted: bool, password: &Password) -> Result<(), P12Error> {
        // Read by hand where `pkcs12`'s types would copy keys without wiping them.
        let safe = to_der(safe).ok_or(P12Error::Malformed)?;
        let mut bags = parts_of(&safe)?;
        while !bags.is_finished() {
            let (id, value) = id_and_value(AnyRef::decode(&mut bags)?)?;
            match id {
                pkcs12::PKCS_12_KEY_BAG_OID if !encrypted => return Err(P12Error::KeyNotEncrypted),
                pkcs12::PKCS_12_KEY_BAG_OID => self.keys.push(Zeroizing::new(value.to_vec())),
                pkcs12::PKCS_12_PKCS8_KEY_BAG_OID => {
                    let key = EncryptedPrivateKeyInfo::from_der(value)?;
                    let key = decrypt(&key.encryption_algorithm, key.encrypted_data.as_bytes(), password)?;
                    self.keys.push(to_der(&key).ok_or(P12Error::Malformed)?);
                }
                pkcs12::PKCS_12_CERT_BAG_OID => {
                    let (kind, cert) = id_and_value(AnyRef::from_der(value)?)?;
                    if kind == pkcs12::PKCS_12_X509_CERT_OID {
                        let cert = <&OctetStringRef>::from_der(cert)?.as_bytes().to_vec();
                        if !self.certificates.contains(&cert) {
                            self.certificates.push(cert);
                        }
                    }
                }
                // As deep as `to_der` lets values nest, at most.
                pkcs12::PKCS_12_SAFE_CONTENTS_BAG_OID => self.read(value, encrypted, password)?,
                _ => {}
            }
        }
        Ok(())
    }
}

/// What the constructed value with DER `der` holds.
fn parts_of(der: &[u8]) -> Result<SliceReader<'_>, P12Error> {
    Ok(SliceReader::new(AnyRef::from_der(der)?.value())?)
}

/// The kind of a bag and the DER of what it holds: both safe bags and certificate bags are a
/// `SEQUENCE { id, [0] EXPLICIT value, ... }`.
fn id_and_value(bag: AnyRef<'_>) -> Result<(ObjectIdentifier, &[u8]), P12Error> {
    let mut fields = SliceReader::new(bag.value())?;
    Ok((ObjectIdentifier::decode(&mut fields)?, AnyRef::decode(&mut fields)?.value()))
}

/// The contents of the safe that the `EncryptedData` `data` encrypts.
fn decrypt_safe(data: AnyRef<'_>, password: &Password) -> Result<Zeroizing<Vec<u8>>, P12Error> {
    // EncryptedData ::= SEQUENCE { version, SEQUENCE { contentType, algorithm,
    // [0] IMPLICIT OCTET STRING }, ... }
    let mut fields = SliceReader::new(data.value())?;
    let _version = AnyRef::decode(&mut fields)?;
    let content = AnyRef::decode(&mut fields)?;
    let mut content = SliceReader::new(content.value())?;
    let _type = AnyRef::decode(&mut content)?;
    let algorithm = AlgorithmIdentifierOwned::decode(&mut content)?;
    let encrypted = AnyRef::decode(&mut content)?;
    if !encrypted.tag().is_constructed() {
        return decrypt(&algorithm, encrypted.value(), password);
    }
    // Written in parts, which `to_der` can't tell from a tag around a string of its own.
    let mut parts = SliceReader::new(encrypted.value())?;
    let mut joined = Vec::new();
    while !parts.is_finished() {
        joined.extend_from_slice(<&OctetStringRef>::decode(&mut parts)?.as_bytes());
    }
    decrypt(&algorithm, &joined, password)
}

/// `data` decrypted with `password` by `algorithm`.
fn decrypt(
    algorithm: &AlgorithmIdentifierOwned,
    data: &[u8],
    password: &Password,
) -> Result<Zeroizing<Vec<u8>>, P12Error> {
    let params = algorithm.parameters.as_ref().ok_or(P12Error::Malformed)?;
    let mut data = Zeroizing::new(data.to_vec());
    let len = match algorithm.oid {
        pbes2::PBES2_OID => {
            check_cipher(params)?;
            let params = pbes2::Parameters::try_from(params.to_ref()).map_err(|e| match e.kind() {
                ErrorKind::OidUnknown { oid } => unsupported(oid),
                _ => P12Error::Malformed,
            })?;
            let Kdf::Pbkdf2(kdf) = &params.kdf else { return Err(unsupported(params.kdf.oid())) };
            checked_rounds(kdf.iteration_count)?;
            params.decrypt_in_place(password.text, &mut data).map_err(|_| P12Error::Malformed)?.len()
        }
        pkcs12::PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC => {
            let (key, iv) = password.key_and_iv(params, 24)?;
            let cipher = TdesEde3::new_from_slice(&key).map_err(|_| P12Error::Malformed)?;
            decrypt_cbc(cipher, &iv, &mut data)?
        }
        pkcs12::PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC => {
            let (key, iv) = password.key_and_iv(params, 5)?;
            decrypt_cbc(Rc2::new_with_eff_key_len(&key, 40), &iv, &mut data)?
        }
        other => return Err(unsupported(other)),
    };
    data.truncate(len);
    Ok(data)
}

/// Refuses PBES2 parameters `params` with a cipher we don't support, which `pkcs5` doesn't always
/// tell from damaged ones, or an initialization vector of a wrong length, on which it may panic.
fn check_cipher(params: &Any) -> Result<(), P12Error> {
    let mut schemes = SliceReader::new(params.value())?;
    let _key_derivation = AnyRef::decode(&mut schemes)?;
    let cipher = AlgorithmIdentifierRef::decode(&mut schemes)?;
    let iv_len = match cipher.oid {
        pbes2::AES_128_CBC_OID | pbes2::AES_192_CBC_OID | pbes2::AES_256_CBC_OID => 16,
        pbes2::DES_EDE3_CBC_OID => 8,
        other => return Err(unsupported(other)),
    };
    let iv = cipher.parameters.ok_or(P12Error::Malformed)?.decode_as::<&OctetStringRef>()?;
    (iv.as_bytes().len() == iv_len).then_some(()).ok_or(P12Error::Malformed)
}

/// Decrypts `data` in place with `cipher` in CBC mode; how long what it decrypts to is.
fn decrypt_cbc<C: BlockCipherDecrypt>(cipher: C, iv: &[u8], data: &mut [u8]) -> Result<usize, P12Error> {
    let cipher = cbc::Decryptor::inner_iv_slice_init(cipher, iv).map_err(|_| P12Error::Malformed)?;
    cipher.decrypt_padded::<Pkcs7>(data).map(<[u8]>::len).map_err(|_| P12Error::Malformed)
}

/// For an encryption or MAC algorithm we don't support: by name where files use it.
fn unsupported(algorithm: ObjectIdentifier) -> P12Error {
    P12Error::UnsupportedEncryption(match algorithm {
        pkcs12::PKCS_12_PBE_WITH_SHAAND128_BIT_RC4 | pkcs12::PKCS_12_PBE_WITH_SHAAND40_BIT_RC4 => "RC4".to_string(),
        pkcs12::PKCS_12_PBE_WITH_SHAAND2_KEY_TRIPLE_DES_CBC => "2-key Triple DES".to_string(),
        pkcs12::PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC => "128-bit RC2".to_string(),
        PBMAC1 => "PBMAC1".to_string(),
        pbes2::SCRYPT_OID => "scrypt".to_string(),
        other => other.to_string(),
    })
}

/// A private key and how it signs.
enum Key {
    Rsa(rsa::pkcs1v15::SigningKey<Sha256>),
    P256(p256::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
}

impl Key {
    /// The private key in the PKCS #8 `der`.
    fn read(der: &[u8]) -> Result<Key, P12Error> {
        let info = PrivateKeyInfoRef::from_der(der)?;
        if info.private_key.as_bytes().len() > MAX_KEY_LEN {
            return Err(P12Error::UnsupportedKey);
        }
        let malformed = |_| P12Error::Malformed;
        match (info.algorithm.oid, info.algorithm.parameters.and_then(|p| p.decode_as::<ObjectIdentifier>().ok())) {
            (RSA, _) => rsa::PrivateKey::from_pkcs8_der(der).map(|key| Key::Rsa(key.into())).map_err(malformed),
            (EC_PUBLIC_KEY, Some(P256)) => {
                p256::ecdsa::SigningKey::from_pkcs8_der(der).map(Key::P256).map_err(malformed)
            }
            (EC_PUBLIC_KEY, Some(P384)) => {
                p384::ecdsa::SigningKey::from_pkcs8_der(der).map(Key::P384).map_err(malformed)
            }
            _ => Err(P12Error::UnsupportedKey),
        }
    }

    /// Is `certificate` (DER) the one for this key: is its public key this one's?
    fn is_of(&self, certificate: &[u8]) -> bool {
        let Ok(certificate) = Certificate::from_der(certificate) else { return false };
        let public = certificate.tbs_certificate().subject_public_key_info();
        let Some(bytes) = public.subject_public_key.as_bytes() else { return false };
        let algorithm = if matches!(self, Key::Rsa(_)) { RSA } else { EC_PUBLIC_KEY };
        if public.algorithm.oid != algorithm {
            return false;
        }
        match self {
            Key::Rsa(key) => {
                let private: &rsa::PrivateKey = key.as_ref();
                rsa::PublicKey::from_pkcs1_der(bytes).is_ok_and(|k| k == private.to_public_key())
            }
            Key::P256(key) => {
                p256::ecdsa::VerifyingKey::from_sec1_bytes(bytes).is_ok_and(|k| k == *key.verifying_key())
            }
            Key::P384(key) => {
                p384::ecdsa::VerifyingKey::from_sec1_bytes(bytes).is_ok_and(|k| k == *key.verifying_key())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use der::Encode;
    use x509_cert::Certificate;

    use super::*;
    use crate::signatures::test_signing::Signer;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// Does `signature` sign `bytes` with the RSA key of `cert`, PKCS#1 v1.5 with SHA-256?
    fn rsa_verifies(cert: &Certificate, bytes: &[u8], signature: &[u8]) -> bool {
        use rsa::pkcs1::DecodeRsaPublicKey;
        use sha2::Digest;
        let key = cert.tbs_certificate().subject_public_key_info().subject_public_key.raw_bytes();
        let key = rsa::PublicKey::from_pkcs1_der(key).unwrap();
        key.verify(rsa::Pkcs1v15Sign::new::<sha2::Sha256>(), &sha2::Sha256::digest(bytes), signature).is_ok()
    }

    #[test]
    fn an_rsa_identity_opens_and_signs() {
        let id = open(&fixture("test-signer-rsa.p12"), "test").unwrap();
        let cert = Signer::Rsa.certificate();
        assert_eq!(id.certificates(), [cert.to_der().unwrap()]);
        assert_eq!(id.algorithm(), SigningAlgorithm::RsaSha256);
        assert!(rsa_verifies(&cert, b"agreed", &id.sign(b"agreed").unwrap()));
    }

    #[test]
    fn an_identity_with_the_older_encryption_opens_and_signs() {
        let id = open(&fixture("test-signer-rsa-legacy.p12"), "test").unwrap();
        let cert = Signer::Rsa.certificate();
        assert_eq!(id.certificates(), [cert.to_der().unwrap()]);
        assert!(rsa_verifies(&cert, b"agreed", &id.sign(b"agreed").unwrap()));
    }

    #[test]
    fn an_ecdsa_identity_opens_and_signs() {
        use p256::ecdsa::signature::Verifier;
        let id = open(&fixture("test-signer-ec.p12"), "test").unwrap();
        let cert = Signer::Ec.certificate();
        assert_eq!(id.certificates(), [cert.to_der().unwrap()]);
        assert_eq!(id.algorithm(), SigningAlgorithm::EcdsaP256Sha256);
        let key = cert.tbs_certificate().subject_public_key_info().subject_public_key.raw_bytes();
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key).unwrap();
        let signature = p256::ecdsa::Signature::from_der(&id.sign(b"agreed").unwrap()).unwrap();
        assert!(key.verify(b"agreed", &signature).is_ok());
    }

    #[test]
    fn a_wrong_password_is_told_from_a_damaged_file() {
        for name in ["test-signer-rsa.p12", "test-signer-rsa-legacy.p12", "test-signer-ec.p12"] {
            let file = fixture(name);
            for password in ["", "Test", "test "] {
                assert_eq!(open(&file, password).unwrap_err(), P12Error::WrongPassword, "{name} {password:?}");
            }
            assert_eq!(open(&file[..file.len() - 1], "test").unwrap_err(), P12Error::Malformed, "{name} cut short");
        }
        assert_eq!(open(b"", "test").unwrap_err(), P12Error::Malformed);
        assert_eq!(open(b"%PDF-1.7", "test").unwrap_err(), P12Error::Malformed);
    }

    // Writing .p12 files as no program at hand does, DER by hand; what real ones look like is
    // the fixtures' part.

    /// The DER of a value with tag `tag` holding `parts`.
    fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let contents = parts.concat();
        let len = u16::try_from(contents.len()).unwrap().to_be_bytes();
        [&[tag, 0x82], &len[..], &contents].concat()
    }

    fn oid(oid: &str) -> Vec<u8> {
        ObjectIdentifier::new_unwrap(oid).to_der().unwrap()
    }

    /// The password `test` as the MAC's key derivation takes it.
    const TEST: &[u8] = b"\0t\0e\0s\0t\0\0";

    const PLAIN_KEY: &str = "1.2.840.113549.1.12.10.1.1";
    const ENCRYPTED_KEY: &str = "1.2.840.113549.1.12.10.1.2";
    const CERTIFICATE: &str = "1.2.840.113549.1.12.10.1.3";

    fn bag(id: &str, value: &[u8]) -> Vec<u8> {
        tlv(0x30, &[&oid(id), &tlv(0xa0, &[value])])
    }

    fn cert_bag(signer: Signer) -> Vec<u8> {
        let cert = tlv(0x04, &[&signer.certificate().to_der().unwrap()]);
        bag(CERTIFICATE, &tlv(0x30, &[&oid("1.2.840.113549.1.9.22.1"), &tlv(0xa0, &[&cert])]))
    }

    /// A bag with `key`, encrypted with the password `test`.
    fn key_bag(key: &[u8]) -> Vec<u8> {
        let (algorithm, data) = encrypted(key, 1000);
        encrypted_key_bag(&algorithm, &data)
    }

    /// A bag with the encrypted key `data`, which says it's encrypted by `algorithm`.
    fn encrypted_key_bag(algorithm: &[u8], data: &[u8]) -> Vec<u8> {
        bag(ENCRYPTED_KEY, &tlv(0x30, &[algorithm, &tlv(0x04, &[data])]))
    }

    /// `plain` encrypted with the password `test` (PBES2, PBKDF2 with SHA-256, AES-256), and the
    /// algorithm's DER, saying it took `rounds`.
    fn encrypted(plain: &[u8], rounds: u32) -> (Vec<u8>, Vec<u8>) {
        let params = |rounds| pbes2::Parameters::generate_pbkdf2_sha256_aes256cbc(rounds, b"salt", [7; 16]).unwrap();
        let mut data = [plain, &[0; 16]].concat();
        let len = params(1000).encrypt_in_place("test", &mut data, plain.len()).unwrap().len();
        data.truncate(len);
        (pkcs5::EncryptionScheme::from(params(rounds)).to_der().unwrap(), data)
    }

    /// A safe with `bags`, not encrypted.
    fn plain_safe(bags: &[Vec<u8>]) -> Vec<u8> {
        let safe = tlv(0x04, &[&tlv(0x30, &[&bags.concat()])]);
        tlv(0x30, &[&oid("1.2.840.113549.1.7.1"), &tlv(0xa0, &[&safe])])
    }

    /// A safe with `bags`, encrypted with the password `test`.
    fn encrypted_safe(bags: &[Vec<u8>]) -> Vec<u8> {
        let (algorithm, data) = encrypted(&tlv(0x30, &[&bags.concat()]), 1000);
        let content = tlv(0x30, &[&oid("1.2.840.113549.1.7.1"), &algorithm, &tlv(0x80, &[&data])]);
        let data = tlv(0x30, &[&[2, 1, 0], &content]);
        tlv(0x30, &[&oid("1.2.840.113549.1.7.6"), &tlv(0xa0, &[&data])])
    }

    /// The file with `safes`, its MAC made with SHA-1 and the password bytes `utf16`.
    fn file_with(safes: &[Vec<u8>], utf16: &[u8]) -> Vec<u8> {
        let safes = tlv(0x30, &[&safes.concat()]);
        tlv(0x30, &[&[2, 1, 3], &content(&safes), &mac(&safes, utf16)])
    }

    /// The `MacData` of `safes` with the password bytes `utf16`.
    fn mac(safes: &[u8], utf16: &[u8]) -> Vec<u8> {
        let key = derive_key::<Sha1>(utf16, b"salt", Pkcs12KeyType::Mac, 1, 20).unwrap();
        let mut mac = Hmac::<Sha1>::new_from_slice(&key).unwrap();
        mac.update(safes);
        mac_data("1.3.14.3.2.26", &mac.finalize().into_bytes())
    }

    /// The `MacData` with `digest`, made with the algorithm `digest_oid`.
    fn mac_data(digest_oid: &str, digest: &[u8]) -> Vec<u8> {
        let digest = tlv(0x30, &[&tlv(0x30, &[&oid(digest_oid), &[5, 0]]), &tlv(0x04, &[digest])]);
        tlv(0x30, &[&digest, &tlv(0x04, &[b"salt"])])
    }

    /// The `ContentInfo` of a file's `safes`.
    fn content(safes: &[u8]) -> Vec<u8> {
        tlv(0x30, &[&oid("1.2.840.113549.1.7.1"), &tlv(0xa0, &[&tlv(0x04, &[safes])])])
    }

    /// The file with `safes` and the password `test`.
    fn file(safes: &[Vec<u8>]) -> Vec<u8> {
        file_with(safes, TEST)
    }

    /// The names in the certificates of `id`, in their order.
    fn names(id: &P12Identity) -> Vec<String> {
        let name = |der: &Vec<u8>| Certificate::from_der(der).unwrap().tbs_certificate().subject().to_string();
        id.certificates().iter().map(|der| name(der).split("CN=").last().unwrap().to_string()).collect()
    }

    #[test]
    fn the_signers_certificate_comes_first_and_each_once() {
        use Signer::{Ec, Rsa, Tsa};
        // Not encrypted, as some files have them.
        let certs = plain_safe(&[cert_bag(Ec), cert_bag(Rsa), cert_bag(Tsa), cert_bag(Rsa), cert_bag(Ec)]);
        let id = open(&file(&[certs, plain_safe(&[key_bag(&Signer::Rsa.key_der())])]), "test").unwrap();
        assert!(names(&id)[0].starts_with("Test Signer RSA"), "{:?}", names(&id));
        let rest: Vec<_> = [Ec, Tsa].map(|s| s.certificate().to_der().unwrap()).into();
        assert_eq!(id.certificates().len(), 3);
        assert!(id.certificates()[1..] == rest, "{:?}", names(&id));
    }

    #[test]
    fn a_p384_identity_opens_and_signs() {
        use p384::ecdsa::signature::Verifier;
        let safe = encrypted_safe(&[cert_bag(Signer::Tsa), key_bag(&Signer::Tsa.key_der())]);
        let id = open(&file(&[safe]), "test").unwrap();
        assert_eq!(id.algorithm(), SigningAlgorithm::EcdsaP384Sha384);
        let cert = Signer::Tsa.certificate();
        let key = cert.tbs_certificate().subject_public_key_info().subject_public_key.raw_bytes();
        let key = p384::ecdsa::VerifyingKey::from_sec1_bytes(key).unwrap();
        let signature = p384::ecdsa::Signature::from_der(&id.sign(b"agreed").unwrap()).unwrap();
        assert!(key.verify(b"agreed", &signature).is_ok());
    }

    #[test]
    fn a_file_in_ber_opens() {
        // Lengths left open, and strings in parts, as older programs write them.
        let open_ended = |tag: u8, parts: &[&[u8]]| [&[tag, 0x80], &parts.concat()[..], &[0, 0]].concat();
        let halves = |bytes: &[u8]| {
            let (a, b) = bytes.split_at(bytes.len() / 2);
            [tlv(0x04, &[a]), tlv(0x04, &[b])].concat()
        };
        let data = oid("1.2.840.113549.1.7.1");
        let keys = open_ended(0x30, &[&key_bag(&Signer::Ec.key_der())]);
        let keys = open_ended(0x30, &[&data, &open_ended(0xa0, &[&open_ended(0x24, &[&halves(&keys)])])]);
        let (algorithm, certs) = encrypted(&open_ended(0x30, &[&cert_bag(Signer::Ec)]), 1000);
        // The encrypted data's own tag takes the string's place: its parts follow at once.
        let certs = open_ended(0x30, &[&data, &algorithm, &open_ended(0xa0, &[&halves(&certs)])]);
        let certs = open_ended(0x30, &[&[2, 1, 0], &certs]);
        let certs = open_ended(0x30, &[&oid("1.2.840.113549.1.7.6"), &open_ended(0xa0, &[&certs])]);
        let safes = open_ended(0x30, &[&keys, &certs]);
        // Parts of a definite length too.
        let content = open_ended(0x30, &[&data, &open_ended(0xa0, &[&tlv(0x24, &[&halves(&safes)])])]);
        let file = open_ended(0x30, &[&[2, 1, 3], &content, &mac(&safes, TEST)]);
        assert_eq!(names(&open(&file, "test").unwrap()).len(), 1);
    }

    #[test]
    fn an_empty_password_opens_a_file_made_with_either_form_of_one() {
        for utf16 in [&b"\0\0"[..], b""] {
            let safes = [plain_safe(&[cert_bag(Signer::Ec), older_key_bag(&Signer::Ec.key_der(), utf16)])];
            assert_eq!(names(&open(&file_with(&safes, utf16), "").unwrap()).len(), 1, "{utf16:?}");
            assert_eq!(open(&file_with(&safes, utf16), "test").unwrap_err(), P12Error::WrongPassword);
        }
    }

    /// A bag with `key`, encrypted with Triple DES and the password bytes `utf16`.
    fn older_key_bag(key: &[u8], utf16: &[u8]) -> Vec<u8> {
        use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
        let derived = |id, len| derive_key::<Sha1>(utf16, b"salt", id, 1, len).unwrap();
        let (des_key, iv) = (derived(Pkcs12KeyType::EncryptionKey, 24), derived(Pkcs12KeyType::Iv, 8));
        let cipher = cbc::Encryptor::<TdesEde3>::new_from_slices(&des_key, &iv).unwrap();
        let mut data = [key, &[0; 8]].concat();
        let data = cipher.encrypt_padded::<Pkcs7>(&mut data, key.len()).unwrap();
        encrypted_key_bag(&older_algorithm(3, 1), data)
    }

    /// The format's own encryption scheme number `n`, with `rounds` (below 128).
    fn older_algorithm(n: u8, rounds: u8) -> Vec<u8> {
        let params = tlv(0x30, &[&tlv(0x04, &[b"salt"]), &[2, 1, rounds]]);
        tlv(0x30, &[&oid(&format!("1.2.840.113549.1.12.1.{n}")), &params])
    }

    /// PBES2 with `cipher` and its parameters' DER `params`, and one round of PBKDF2 or, if
    /// `scrypt`, that instead.
    fn pbes2(scrypt: bool, cipher: &str, params: &[u8]) -> Vec<u8> {
        let salt = tlv(0x04, &[b"salt"]);
        let kdf = match scrypt {
            false => [oid("1.2.840.113549.1.5.12"), tlv(0x30, &[&salt, &[2, 1, 1]])],
            true => [oid("1.3.6.1.4.1.11591.4.11"), tlv(0x30, &[&salt, &[2, 1, 2, 2, 1, 1, 2, 1, 1]])],
        };
        let schemes = tlv(0x30, &[&tlv(0x30, &[&kdf.concat()]), &tlv(0x30, &[&oid(cipher), params])]);
        tlv(0x30, &[&oid("1.2.840.113549.1.5.13"), &schemes])
    }

    #[test]
    fn bags_within_a_bag_are_read() {
        const BAGS: &str = "1.2.840.113549.1.12.10.1.6";
        let within = |bags: &[Vec<u8>]| plain_safe(&[bag(BAGS, &tlv(0x30, &[&bags.concat()]))]);
        let file_of = |safe| open(&file(&[safe]), "test");
        let id = file_of(within(&[cert_bag(Signer::Ec), key_bag(&Signer::Ec.key_der())])).unwrap();
        assert_eq!(names(&id).len(), 1);
        let plain_key = within(&[cert_bag(Signer::Ec), bag(PLAIN_KEY, &Signer::Ec.key_der())]);
        assert_eq!(file_of(plain_key).unwrap_err(), P12Error::KeyNotEncrypted);
    }

    #[test]
    fn a_certificate_of_another_kind_is_passed_over() {
        let sdsi = tlv(0x30, &[&oid("1.2.840.113549.1.9.22.2"), &tlv(0xa0, &[&tlv(0x16, &[b"AAAA"])])]);
        let safe = plain_safe(&[bag(CERTIFICATE, &sdsi), cert_bag(Signer::Ec), key_bag(&Signer::Ec.key_der())]);
        assert_eq!(names(&open(&file(&[safe]), "test").unwrap()).len(), 1);
    }

    #[test]
    fn a_certificate_for_key_agreement_only_isnt_the_signers() {
        // The same public key under another algorithm, one as long in DER.
        let cert = Signer::Ec.certificate().to_der().unwrap();
        let ec = oid("1.2.840.10045.2.1");
        let at = cert.windows(ec.len()).position(|w| w == ec).unwrap();
        let cert = [&cert[..at], &oid("1.2.840.10045.2.2"), &cert[at + ec.len()..]].concat();
        let cert = tlv(0x30, &[&oid("1.2.840.113549.1.9.22.1"), &tlv(0xa0, &[&tlv(0x04, &[&cert])])]);
        let safe = plain_safe(&[bag(CERTIFICATE, &cert), key_bag(&Signer::Ec.key_der())]);
        assert_eq!(open(&file(&[safe]), "test").unwrap_err(), P12Error::NoCertificate);
    }

    #[test]
    fn debug_output_shows_no_key() {
        let id = open(&fixture("test-signer-ec.p12"), "test").unwrap();
        assert_eq!(format!("{id:?}"), "P12Identity { algorithm: EcdsaP256Sha256, .. }");
    }

    #[test]
    fn what_cant_be_used_is_refused_with_its_reason() {
        let certs = || plain_safe(&[cert_bag(Signer::Ec)]);
        let ec_key = key_bag(&Signer::Ec.key_der());
        let refused = |safes: &[Vec<u8>]| open(&file(safes), "test").unwrap_err();

        assert_eq!(refused(&[certs()]), P12Error::NotOneKey);
        assert_eq!(
            refused(&[certs(), plain_safe(&[ec_key.clone(), key_bag(&Signer::Rsa.key_der())])]),
            P12Error::NotOneKey
        );
        assert_eq!(refused(&[plain_safe(std::slice::from_ref(&ec_key))]), P12Error::NoCertificate);
        assert_eq!(refused(&[certs(), plain_safe(&[key_bag(&Signer::Rsa.key_der())])]), P12Error::NoCertificate);
        assert_eq!(
            refused(&[certs(), plain_safe(&[bag(PLAIN_KEY, &Signer::Ec.key_der())])]),
            P12Error::KeyNotEncrypted
        );

        // A P-521 key, an Ed25519 one and an RSA one for PSS only, by their algorithms.
        let ec = oid("1.2.840.10045.2.1");
        let algorithms = [[ec, oid("1.3.132.0.35")].concat(), oid("1.3.101.112"), oid("1.2.840.113549.1.1.10")];
        for algorithm in algorithms {
            let key = tlv(0x30, &[&[2, 1, 0], &tlv(0x30, &[&algorithm]), &tlv(0x04, &[&[1; 66]])]);
            assert_eq!(refused(&[certs(), plain_safe(&[key_bag(&key)])]), P12Error::UnsupportedKey, "{algorithm:?}");
        }

        // An RSA key larger than any in use, which would take minutes to read.
        let rsa = tlv(0x30, &[&oid("1.2.840.113549.1.1.1"), &[5, 0]]);
        let key = tlv(0x30, &[&[2, 1, 0], &rsa, &tlv(0x04, &[&tlv(0x30, &[&[1; 20_000]])])]);
        assert_eq!(refused(&[certs(), plain_safe(&[key_bag(&key)])]), P12Error::UnsupportedKey);

        let iv = |len| tlv(0x04, &[&vec![0; len]]);
        let (aes, des, rc2) = ("2.16.840.1.101.3.4.1.42", "1.2.840.113549.3.7", "1.2.840.113549.3.2");
        for (algorithm, name) in [
            (older_algorithm(1, 1), "RC4"),
            (older_algorithm(2, 1), "RC4"),
            (older_algorithm(4, 1), "2-key Triple DES"),
            (older_algorithm(5, 1), "128-bit RC2"),
            (pbes2(true, aes, &iv(16)), "scrypt"),
            (pbes2(false, rc2, &tlv(0x30, &[&[2, 1, 58], &iv(8)])), rc2),
        ] {
            let key = encrypted_key_bag(&algorithm, &[0; 16]);
            assert_eq!(refused(&[certs(), plain_safe(&[key])]), P12Error::UnsupportedEncryption(name.to_string()));
        }
        // Damaged: initialization vectors of a wrong length.
        for algorithm in [pbes2(false, des, &iv(4)), pbes2(false, des, &iv(9)), pbes2(false, aes, &iv(4))] {
            let key = encrypted_key_bag(&algorithm, &[0; 16]);
            assert_eq!(refused(&[certs(), plain_safe(&[key])]), P12Error::Malformed);
        }
    }

    #[test]
    fn a_key_encrypted_with_its_safe_opens() {
        let safe = encrypted_safe(&[cert_bag(Signer::Ec), bag(PLAIN_KEY, &Signer::Ec.key_der())]);
        assert_eq!(names(&open(&file(&[safe]), "test").unwrap()).len(), 1);
    }

    #[test]
    fn a_file_without_a_mac_we_can_check_is_refused() {
        let safes = tlv(0x30, &[&plain_safe(&[cert_bag(Signer::Ec)])]);
        let no_mac = tlv(0x30, &[&[2, 1, 3], &content(&safes)]);
        assert_eq!(open(&no_mac, "test").unwrap_err(), P12Error::NoMac);

        let digest = tlv(0x30, &[&tlv(0x30, &[&oid("1.2.840.113549.1.5.14")]), &tlv(0x04, &[&[0; 32]])]);
        let pbmac1 = tlv(0x30, &[&[2, 1, 3], &content(&safes), &tlv(0x30, &[&digest, &tlv(0x04, &[b"salt"])])]);
        assert_eq!(open(&pbmac1, "test").unwrap_err(), P12Error::UnsupportedEncryption("PBMAC1".to_string()));
    }

    #[test]
    fn a_mac_with_sha224_is_checked() {
        let safes = tlv(0x30, &[&plain_safe(&[cert_bag(Signer::Ec), key_bag(&Signer::Ec.key_der())])]);
        let key = derive_key::<Sha224>(TEST, b"salt", Pkcs12KeyType::Mac, 1, 28).unwrap();
        let mut mac = Hmac::<Sha224>::new_from_slice(&key).unwrap();
        mac.update(&safes);
        let mac = mac_data("2.16.840.1.101.3.4.2.4", &mac.finalize().into_bytes());
        let file = tlv(0x30, &[&[2, 1, 3], &content(&safes), &mac]);
        assert_eq!(names(&open(&file, "test").unwrap()).len(), 1);
        assert_eq!(open(&file, "Test").unwrap_err(), P12Error::WrongPassword);
    }

    #[test]
    fn a_crafted_file_is_refused_at_once() {
        // Many values with their lengths left open, which took a minute when each got room for
        // all that follows.
        let file = [&[0x30, 0x80][..], &[0x30, 0x80, 0, 0].repeat(500_000), &[0, 0]].concat();
        let start = std::time::Instant::now();
        assert_eq!(open(&file, "test").unwrap_err(), P12Error::Malformed);
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn a_changed_file_doesnt_match_its_mac() {
        let mut file = fixture("test-signer-rsa.p12");
        // In the encrypted certificates, past the headers.
        file[400] ^= 1;
        assert_eq!(open(&file, "test").unwrap_err(), P12Error::WrongPassword);
    }

    #[test]
    fn endless_key_derivation_is_refused() {
        let start = std::time::Instant::now();
        let (algorithm, data) = encrypted(&Signer::Ec.key_der(), 90_000_000);
        // No rounds at all is as wrong.
        for key in [encrypted_key_bag(&algorithm, &data), encrypted_key_bag(&older_algorithm(3, 0), &data)] {
            assert_eq!(open(&file(&[plain_safe(&[key])]), "test").unwrap_err(), P12Error::Malformed);
        }

        let safes = tlv(0x30, &[&plain_safe(&[cert_bag(Signer::Ec)])]);
        let digest = tlv(0x30, &[&tlv(0x30, &[&oid("1.3.14.3.2.26"), &[5, 0]]), &tlv(0x04, &[&[0; 20]])]);
        let mac = tlv(0x30, &[&digest, &tlv(0x04, &[b"salt"]), &[2, 4, 0x7f, 0xff, 0xff, 0xff]]);
        let file = tlv(0x30, &[&[2, 1, 3], &content(&safes), &mac]);
        assert_eq!(open(&file, "test").unwrap_err(), P12Error::Malformed);
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }
}
