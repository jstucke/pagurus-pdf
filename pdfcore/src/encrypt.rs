//! A document's security (ISO 32000-2, 7.6), read once when it opens ([`Security`]): whether
//! it's encrypted and needed a password, whether its owner password opened it, what its
//! permissions (`/P`) allow (printing, filling in forms, changing it, signing it), and how an
//! update to it is encrypted.
//!
//! Encrypting what an update writes into an encrypted document lets a filled-in dynamic form, or
//! files attached or removed, be saved into one whose permissions allow it (ADR 0008), and a
//! signature be added where they do: the standard security handler's file key from the password
//! that opened it, and with it each string and stream of a written object encrypted for that
//! object, by RC4, AES-128 (AESV2) or AES-256 (AESV3) as the crypt filters say (`/EFF` for
//! embedded files), but for a signature's `/Contents`, which is never encrypted. hayro decrypts
//! what it reads but doesn't encrypt, so this mirrors its key derivation, which also tells which
//! documents it opens.
//!
//! The `/Encrypt` dictionary is read as written: hayro would decrypt its `/O` and `/U` strings,
//! which the encryption leaves out, when read through a document it decrypts. Its `/P` may be
//! given by reference, as hayro resolves it too.

use aes::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use hayro::hayro_syntax::object::{self, FromBytes, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;
use hayro::hayro_syntax::{PasswordKind, Pdf};
use md5::{Digest, Md5};
use rc4::{Rc4, StreamCipher};
use sha2::{Sha256, Sha384, Sha512};

use crate::Bytes;
use crate::restrictions::Permissions;
use crate::signing::{CantSign, MaySign};
use crate::text_string::pdf_doc_byte;
use crate::writer::{BaseXref, Dict, Obj, Value};

/// The padding a password is filled up to 32 bytes with (ISO 32000-2, 7.6.4.3.2).
const PASSWORD_PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00,
    0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// `/P`'s bit 3: print.
const PRINT_BIT: u32 = 1 << 2;
/// `/P`'s bit 4: modify the document otherwise than by bits 6, 9 and 11.
const MODIFY_BIT: u32 = 1 << 3;
/// `/P`'s bit 6: modify annotations and fill in form fields.
const ANNOTATIONS_BIT: u32 = 1 << 5;
/// `/P`'s bit 9 (revision 3 on): fill in form fields, even if bit 6 is clear.
const FILL_IN_BIT: u32 = 1 << 8;

/// How strings or streams are encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cipher {
    /// Not at all (the `Identity` crypt filter, or none named).
    Identity,
    /// RC4 with a key for each object.
    Rc4,
    /// AES-128 in CBC mode with a key for each object (AESV2).
    Aes128,
    /// AES-256 in CBC mode with the file key itself (AESV3).
    Aes256,
}

/// The standard security handler's entries in an `/Encrypt` dictionary, as written.
struct Handler {
    revision: u8,
    /// The file key's length in bytes.
    key_length: usize,
    owner: Vec<u8>,
    user: Vec<u8>,
    /// From revision 5: the file key encrypted with the owner's and the user's password.
    owner_key: Option<Vec<u8>>,
    user_key: Option<Vec<u8>>,
    /// The permissions (`/P`).
    permission_bits: u32,
    encrypt_metadata: bool,
    strings: Cipher,
    streams: Cipher,
    /// Embedded file streams' (`/EFF`, the streams' if it isn't there).
    files: Cipher,
}

impl Handler {
    /// The handler of `dict`; None if it's another handler, or one hayro doesn't open either.
    fn read(dict: &Dict) -> Option<Handler> {
        let int = |key: &[u8]| match dict.get(key) {
            Some(&Value::Int(i)) => Some(i),
            _ => None,
        };
        let string = |key: &[u8]| match dict.get(key) {
            Some(Value::String(s) | Value::HexString(s)) => Some(s.clone()),
            _ => None,
        };
        let name = |d: &Dict, key: &[u8]| match d.get(key) {
            Some(Value::Name(n)) => Some(n.clone()),
            _ => None,
        };
        if name(dict, b"Filter").as_deref() != Some(b"Standard") {
            return None;
        }
        let version = int(b"V")?;
        let revision = u8::try_from(int(b"R")?).ok().filter(|r| (2..=6).contains(r))?;
        let length = |default: i64| usize::try_from(int(b"Length").unwrap_or(default) / 8).ok();
        let (key_length, (strings, streams, files)) = match version {
            1 => (5, (Cipher::Rc4, Cipher::Rc4, Cipher::Rc4)),
            2 => (length(40)?, (Cipher::Rc4, Cipher::Rc4, Cipher::Rc4)),
            // A shorter key hayro reads as 16 bytes, zeros after it (pdf.js issue 19484), where
            // other readers take it as it is: which one the file was written with is unknown.
            4 => (length(128)?.eq(&16).then_some(16)?, crypt_filters(dict)?),
            5 => (32, crypt_filters(dict)?),
            _ => return None,
        };
        if revision <= 4 && !(1..=16).contains(&key_length) || revision >= 5 && version != 5 {
            return None;
        }
        let encrypt_metadata = !matches!(dict.get(b"EncryptMetadata"), Some(Value::Bool(false)));
        Some(Handler {
            revision,
            key_length,
            owner: string(b"O")?,
            user: string(b"U")?,
            owner_key: string(b"OE"),
            user_key: string(b"UE"),
            permission_bits: permission_bits(dict)?,
            encrypt_metadata,
            strings,
            streams,
            files,
        })
    }

    /// Do the permissions allow filling in forms?
    fn allows_filling(&self) -> bool {
        self.permission_bits & ANNOTATIONS_BIT != 0 || self.revision >= 3 && self.permission_bits & FILL_IN_BIT != 0
    }

    /// Do the permissions allow changing the document (bit 4)?
    fn allows_changes(&self) -> bool {
        self.permission_bits & MODIFY_BIT != 0
    }

    /// Which signatures the permissions allow (ISO 32000-1, Table 22): in an empty signature
    /// field as filling in forms, in a new field as bits 6 and 4 together allow making one.
    fn may_sign(&self) -> MaySign {
        if !self.allows_filling() {
            MaySign::nowhere(CantSign::Permissions)
        } else if self.permission_bits & ANNOTATIONS_BIT == 0 || !self.allows_changes() {
            MaySign::in_empty_fields_only(CantSign::Permissions)
        } else {
            MaySign::ANYWHERE
        }
    }

    /// What the document allows to change, `owner` if its owner password opened it. No attached
    /// files where embedded files are encrypted otherwise than other streams: hayro decrypts
    /// them all as streams (it doesn't read `/EFF`), so it couldn't read a file written back.
    fn permissions(&self, owner: bool) -> Permissions {
        Permissions {
            fill_forms: owner || self.allows_filling(),
            modify: (owner || self.allows_changes()) && self.files == self.streams,
        }
    }

    /// The file key that `password` (its user or owner password) gives with file identifier
    /// `id`; None if it's neither.
    fn file_key(&self, password: &str, id: &[u8]) -> Option<Vec<u8>> {
        if self.revision >= 5 {
            return self.file_key_rev56(password);
        }
        let password: Vec<u8> = password.chars().map(pdf_doc_byte).collect::<Option<_>>()?;
        // The key from an owner password is the user password's, which the owner entry holds.
        let user_password = self.user_password_from_owner(&password);
        [user_password, password].into_iter().map(|p| self.key_rev234(&p, id)).find(|key| self.authenticates(key, id))
    }

    /// Algorithm 2: the file key from user password `password`, before checking it.
    fn key_rev234(&self, password: &[u8], id: &[u8]) -> Vec<u8> {
        let mut md5 = Md5::new();
        md5.update(pad(password));
        md5.update(&self.owner);
        md5.update(self.permission_bits.to_le_bytes());
        md5.update(id);
        if self.revision >= 4 && !self.encrypt_metadata {
            md5.update([0xFF; 4]);
        }
        let mut hash: [u8; 16] = md5.finalize().into();
        let n = self.key_length;
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = Md5::digest(&hash[..n]).into();
            }
        }
        hash[..n].to_vec()
    }

    /// Algorithms 4 and 5: does `key` reproduce the user entry?
    fn authenticates(&self, key: &[u8], id: &[u8]) -> bool {
        if self.revision == 2 {
            return rc4_rounds(key, &PASSWORD_PADDING, 0..=0) == self.user;
        }
        let hash: [u8; 16] = Md5::digest([&PASSWORD_PADDING[..], id].concat()).into();
        self.user.get(..16) == Some(rc4_rounds(key, &hash, 0..=19).as_slice())
    }

    /// Algorithm 7: the user password that the owner entry holds, if `password` is the owner's.
    fn user_password_from_owner(&self, password: &[u8]) -> Vec<u8> {
        let mut hash: [u8; 16] = Md5::digest(pad(password)).into();
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = Md5::digest(hash).into();
            }
        }
        let n = if self.revision == 2 { 5 } else { self.key_length };
        let rounds: Vec<u8> = if self.revision == 2 { vec![0] } else { (0..=19).rev().collect() };
        rc4_rounds(&hash[..n], &self.owner, rounds.into_iter())
    }

    /// Algorithm 2.A: revisions 5 and 6's file key, which the owner or user key entry holds
    /// encrypted with a hash of the password.
    fn file_key_rev56(&self, password: &str) -> Option<Vec<u8>> {
        // UTF-8 (without SASLprep, as hayro reads it), at most 127 bytes.
        let password = &password.as_bytes()[..password.len().min(127)];
        let (owner, user) = (self.owner.get(..48)?, self.user.get(..48)?);
        let hash = |salt: &[u8], user: &[u8]| hash_rev56(password, salt, user, self.revision);
        let (salt, user_entry, encrypted) = if hash(&owner[32..40], user) == owner[..32] {
            (&owner[40..48], user, self.owner_key.as_ref()?)
        } else if hash(&user[32..40], &[]) == user[..32] {
            (&user[40..48], &[][..], self.user_key.as_ref()?)
        } else {
            return None;
        };
        let encrypted: &[u8; 32] = encrypted.as_slice().try_into().ok()?;
        let cipher = Aes256::new_from_slice(&hash(salt, user_entry)).ok()?;
        // AES-256 in CBC mode with a zero initialization vector, no padding.
        let mut key = Vec::with_capacity(32);
        let mut previous = [0u8; 16];
        for chunk in encrypted.as_chunks::<16>().0 {
            let mut block = Block::<Aes256>::from(*chunk);
            cipher.decrypt_block(&mut block);
            key.extend(block.iter().zip(previous).map(|(b, p)| b ^ p));
            previous = *chunk;
        }
        Some(key)
    }
}

/// The ciphers of the crypt filters `dict` names for strings (`/StrF`), streams (`/StmF`) and
/// embedded files (`/EFF`, the streams' filter if it names none); None if one isn't known, or
/// is given by reference (hayro resolves it, so taking it for the identity would write
/// cleartext into a document it reads encrypted). A null entry is none.
fn crypt_filters(dict: &Dict) -> Option<(Cipher, Cipher, Cipher)> {
    let filters = match dict.get(b"CF") {
        Some(Value::Dict(d)) => Some(d),
        _ => None,
    };
    let cipher = |key: &[u8]| -> Option<Cipher> {
        let name = match dict.get(key) {
            None | Some(Value::Null) => return Some(Cipher::Identity),
            Some(Value::Name(n)) => n,
            Some(_) => return None,
        };
        if name == b"Identity" {
            return Some(Cipher::Identity);
        }
        let filter = match filters?.get(name) {
            Some(Value::Dict(d)) => d,
            // A name not in `/CF` is the identity, as hayro takes it.
            None | Some(Value::Null) => return Some(Cipher::Identity),
            Some(_) => return None,
        };
        match filter.get(b"CFM") {
            None => Some(Cipher::Identity),
            Some(Value::Name(m)) => match m.as_slice() {
                b"None" => Some(Cipher::Identity),
                b"V2" => Some(Cipher::Rc4),
                b"AESV2" => Some(Cipher::Aes128),
                b"AESV3" => Some(Cipher::Aes256),
                _ => None,
            },
            Some(_) => None,
        }
    };
    let streams = cipher(b"StmF")?;
    let files = match dict.get(b"EFF") {
        None | Some(Value::Null) => streams,
        Some(_) => cipher(b"EFF")?,
    };
    Some((cipher(b"StrF")?, streams, files))
}

/// The encryption of an encrypted document's update: its file key and ciphers.
pub(crate) struct Encryption {
    key: Vec<u8>,
    strings: Cipher,
    streams: Cipher,
    files: Cipher,
    encrypt_metadata: bool,
}

/// An opened document's security, read once when it opens: from how hayro opened it and from
/// its last trailer's `/Encrypt`.
pub(crate) struct Security {
    /// Did hayro open it encrypted (even with an empty user password)?
    encrypted: bool,
    /// Does its last trailer have an `/Encrypt`? A damaged or unusual file's may not name the
    /// encryption hayro found, nor may a damaged one's trailer be read at all.
    trailer_has_encrypt: bool,
    /// See [`Security::is_password_protected`].
    password_protected: bool,
    /// Was it opened with its owner password, and that isn't empty?
    owner_password_given: bool,
    /// An encrypted document's permissions (`/P`), as the last trailer's `/Encrypt` gives them;
    /// None if they can't be read. The handler's, if it's read, are the same.
    permission_bits: Option<u32>,
    /// An encrypted document's security handler and file identifier, if an update can be
    /// encrypted as it is: a handler hayro reads too, and an identifier read as written
    /// (revisions 2 to 4 take it into the key).
    writable: Option<(Handler, Vec<u8>)>,
}

impl Security {
    /// The security of `pdf`, opened from `bytes` with `password` (empty if none was given),
    /// whose last xref section is `last_xref` (None if it can't be read).
    pub(crate) fn read(pdf: &Pdf, bytes: &Bytes, password: &str, last_xref: Option<&BaseXref>) -> Security {
        // hayro says which password opened it only if it's encrypted.
        let encrypted = pdf.password_kind().is_some();
        // hayro falls back to the empty password when `password` is wrong, so only opening with
        // the empty one too tells which of them opened the document.
        let without_password = (encrypted && !password.is_empty()).then(|| crate::load(bytes.clone()));
        let opened_as_owner = |pdf: &Pdf| pdf.password_kind() == Some(PasswordKind::Owner);
        let password_protected = matches!(without_password, Some(Err(_)));
        let owner_password_given =
            opened_as_owner(pdf) && without_password.is_some_and(|p| !p.is_ok_and(|p| opened_as_owner(&p)));
        let trailer_encrypt = last_xref.and_then(BaseXref::encrypt);
        let dict = trailer_encrypt.filter(|_| encrypted).and_then(|e| encrypt_dict(e, pdf.xref()));
        let bits = dict.as_ref().and_then(permission_bits);
        let writable = dict.as_ref().and_then(Handler::read).and_then(|handler| {
            let id = last_xref.and_then(BaseXref::file_id);
            let id = if handler.revision >= 5 { id.unwrap_or_default() } else { id? };
            Some((handler, id))
        });
        Security {
            encrypted,
            trailer_has_encrypt: trailer_encrypt.is_some(),
            password_protected,
            owner_password_given,
            permission_bits: bits,
            writable,
        }
    }

    /// Is the document encrypted (even with an empty user password, which opens without asking)?
    pub(crate) fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    /// Does the last trailer name the encryption the document has, or none if it has none? Not in
    /// a damaged or unusual file whose last trailer doesn't say what hayro found, so that an
    /// update appended to it would lose or misname its encryption.
    pub(crate) fn trailer_matches_encryption(&self) -> bool {
        self.encrypted == self.trailer_has_encrypt
    }

    /// Did the document need a password (a non-empty one) to open? An encrypted one may not.
    pub(crate) fn is_password_protected(&self) -> bool {
        self.password_protected
    }

    /// What an encrypted document allows to change: what its permissions allow (all if its
    /// owner password lifts them), and nothing if its encryption isn't one an update can be
    /// written in. None if it isn't encrypted.
    pub(crate) fn permissions(&self) -> Option<Permissions> {
        let owner = self.owner_password_given;
        self.encrypted.then(|| self.writable.as_ref().map_or_else(Permissions::default, |(h, _)| h.permissions(owner)))
    }

    /// Which signatures the document's encryption allows: all if it isn't encrypted or its owner
    /// password opened it, none if an update can't be encrypted as it is.
    pub(crate) fn may_sign(&self) -> MaySign {
        match &self.writable {
            _ if !self.encrypted => MaySign::ANYWHERE,
            None => MaySign::nowhere(CantSign::Encryption),
            Some(_) if self.owner_password_given => MaySign::ANYWHERE,
            Some((handler, _)) => handler.may_sign(),
        }
    }

    /// Do the document's permissions allow printing (`/P` bit 3)? Not if they can't be read;
    /// an unencrypted document's always do.
    pub(crate) fn permissions_allow_printing(&self) -> bool {
        !self.encrypted || self.permission_bits.is_some_and(|p| p & PRINT_BIT != 0)
    }

    /// May the document be printed: do its permissions allow it, or did its owner password open
    /// it?
    pub(crate) fn allows_printing(&self) -> bool {
        self.owner_password_given || self.permissions_allow_printing()
    }

    /// The encryption of an encrypted document's update, with the key from `password`, as hayro
    /// opens it: the empty password if `password` is neither the user's nor the owner's. None if
    /// the encryption isn't one an update can be written in.
    pub(crate) fn encryption(&self, password: &str) -> Option<Encryption> {
        let (handler, id) = self.writable.as_ref()?;
        let key = handler.file_key(password, id).or_else(|| handler.file_key("", id))?;
        Some(Encryption {
            key,
            strings: handler.strings,
            streams: handler.streams,
            files: handler.files,
            encrypt_metadata: handler.encrypt_metadata,
        })
    }
}

/// The permissions (`/P`) of `/Encrypt` dictionary `dict`, as a 32-bit two's complement number,
/// however it's written (resolved by [`encrypt_dict`] if it's given by reference).
fn permission_bits(dict: &Dict) -> Option<u32> {
    match dict.get(b"P") {
        Some(&Value::Int(p)) => Some(p as u32),
        _ => None,
    }
}

/// The `/Encrypt` dictionary that `encrypt`, a trailer's entry, gives, as written, its strings
/// not decrypted, and its `/P` resolved if it's given by reference; read through `xref`.
fn encrypt_dict(encrypt: &Value, xref: &XRef) -> Option<Dict> {
    let mut dict = match encrypt {
        Value::Dict(d) => d.clone(),
        &Value::Ref(id) => {
            let read = xref.get::<object::Dict<'_>>(id)?;
            object::Dict::from_bytes(read.data()).map(|d| Dict::from_hayro(&d))?
        }
        _ => return None,
    };
    if let Some(&Value::Ref(id)) = dict.get(b"P") {
        dict.set(b"P", xref.get::<i64>(id).map_or(Value::Null, Value::Int));
    }
    Some(dict)
}

impl Encryption {
    /// `obj`, object `id`, with its strings and its stream's data encrypted; None if its stream
    /// says how it's encrypted itself (a `/Crypt` filter), which isn't supported.
    pub(crate) fn seal(&self, id: ObjectIdentifier, obj: &Obj) -> Option<Obj> {
        Some(match obj {
            Obj::Value(v) => Obj::Value(self.seal_strings(id, v)),
            Obj::Stream { dict, data } => {
                let filters = match dict.get(b"Filter") {
                    Some(Value::Array(f)) => f.clone(),
                    Some(f) => vec![f.clone()],
                    None => Vec::new(),
                };
                if filters.iter().any(|f| matches!(f, Value::Name(n) if n == b"Crypt")) {
                    return None;
                }
                let Value::Dict(sealed) = self.seal_strings(id, &Value::Dict(dict.clone())) else { unreachable!() };
                let cipher = match dict.get(b"Type") {
                    Some(Value::Name(n)) if n == b"Metadata" && !self.encrypt_metadata => Cipher::Identity,
                    Some(Value::Name(n)) if n == b"EmbeddedFile" => self.files,
                    _ => self.streams,
                };
                Obj::Stream { dict: sealed, data: self.encrypt(cipher, id, data) }
            }
        })
    }

    /// `v` with its strings, at any depth, encrypted for object `id`, but for the `/Contents` of
    /// a signature or document timestamp, which never are (ISO 32000-2, 7.6.2).
    fn seal_strings(&self, id: ObjectIdentifier, v: &Value) -> Value {
        match v {
            Value::String(s) | Value::HexString(s) => Value::HexString(self.encrypt(self.strings, id, s)),
            Value::Array(items) => Value::Array(items.iter().map(|v| self.seal_strings(id, v)).collect()),
            Value::Dict(d) => {
                let mut sealed = d.clone();
                sealed.values_mut().for_each(|v| *v = self.seal_strings(id, v));
                if let Some(Value::Name(t)) = d.get(b"Type")
                    && (t == b"Sig" || t == b"DocTimeStamp")
                    && let Some(Value::String(contents) | Value::HexString(contents)) = d.get(b"Contents")
                {
                    sealed.set(b"Contents", Value::HexString(contents.clone()));
                }
                Value::Dict(sealed)
            }
            v => v.clone(),
        }
    }

    /// `data` of object `id`, encrypted by `cipher`. AES's initialization vector, which comes
    /// first, is the MD5 hash of the key and the data, so a save gives the same bytes each time.
    fn encrypt(&self, cipher: Cipher, id: ObjectIdentifier, data: &[u8]) -> Vec<u8> {
        match cipher {
            Cipher::Identity => data.to_vec(),
            Cipher::Rc4 => rc4(&self.object_key(id, false), data),
            Cipher::Aes128 => {
                let key = self.object_key(id, true);
                aes_cbc(&Aes128::new_from_slice(&key).expect("16 bytes"), &key, data)
            }
            Cipher::Aes256 => match Aes256::new_from_slice(&self.key) {
                Ok(aes) => aes_cbc(&aes, &self.key, data),
                // A file key of another length opens nothing in hayro: no AES-256 document gets here.
                Err(_) => data.to_vec(),
            },
        }
    }

    /// Algorithm 1: the key for object `id`, with the salt for AES.
    fn object_key(&self, id: ObjectIdentifier, aes: bool) -> Vec<u8> {
        let mut md5 = Md5::new();
        md5.update(&self.key);
        md5.update(&id.obj_number.to_le_bytes()[..3]);
        md5.update(&id.gen_number.to_le_bytes()[..2]);
        if aes {
            md5.update(b"sAlT");
        }
        md5.finalize()[..(self.key.len() + 5).min(16)].to_vec()
    }
}

/// `data` encrypted by `cipher` in CBC mode, padded as PKCS #7, after its initialization vector,
/// which is the MD5 hash of `key` and `data`.
fn aes_cbc<C: BlockCipherEncrypt>(cipher: &C, key: &[u8], data: &[u8]) -> Vec<u8> {
    let iv: [u8; 16] = Md5::digest([key, data].concat()).into();
    let padding = 16 - data.len() % 16;
    let padded = [data, &vec![padding as u8; padding]].concat();
    [&iv[..], &cbc(cipher, iv, &padded)].concat()
}

/// `blocks` (whole 16-byte blocks; a rest is dropped) encrypted by `cipher` in CBC mode from
/// initialization vector `iv`, without padding.
fn cbc<C: BlockCipherEncrypt>(cipher: &C, iv: [u8; 16], blocks: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blocks.len());
    let mut previous = iv;
    for chunk in blocks.as_chunks::<16>().0 {
        let mut block = Block::<C>::try_from(&std::array::from_fn::<u8, 16, _>(|i| chunk[i] ^ previous[i])[..])
            .expect("16-byte blocks");
        cipher.encrypt_block(&mut block);
        previous.copy_from_slice(&block);
        out.extend_from_slice(&previous);
    }
    out
}

/// `data` encrypted (or decrypted) by RC4 with `key`.
fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    // A key of 1 to 256 bytes: the object keys and revision 2 to 4's file keys are 5 to 16.
    if let Ok(mut rc4) = Rc4::new_from_slice(key) {
        rc4.apply_keystream(&mut out);
    }
    out
}

/// `data` through RC4 once per round, with `key`'s bytes XORed with the round's number.
fn rc4_rounds(key: &[u8], data: &[u8], rounds: impl Iterator<Item = u8>) -> Vec<u8> {
    rounds.fold(data.to_vec(), |data, round| rc4(&key.iter().map(|b| b ^ round).collect::<Vec<_>>(), &data))
}

/// `password` padded or cut to 32 bytes.
fn pad(password: &[u8]) -> [u8; 32] {
    let n = password.len().min(32);
    let mut padded = PASSWORD_PADDING;
    padded[..n].copy_from_slice(&password[..n]);
    padded[n..].copy_from_slice(&PASSWORD_PADDING[..32 - n]);
    padded
}

/// Algorithm 2.B (revision 6; revision 5 hashes once): the hash of `password` with `salt` and,
/// for the owner password, the user entry.
fn hash_rev56(password: &[u8], salt: &[u8], user: &[u8], revision: u8) -> [u8; 32] {
    let first: [u8; 32] = Sha256::digest([password, salt, user].concat()).into();
    if revision == 5 {
        return first;
    }
    let mut k = first.to_vec();
    let mut round = 0u32;
    loop {
        let k1 = [password, &k, user].concat().repeat(64);
        let aes = Aes128::new_from_slice(&k[..16]).expect("16 bytes");
        let e = cbc(&aes, k[16..32].try_into().expect("16 bytes"), &k1);
        // The first 16 bytes as a number modulo 3, which is their sum's (256 is 1 modulo 3).
        k = match e[..16].iter().map(|&b| u32::from(b)).sum::<u32>() % 3 {
            0 => Sha256::digest(&e).to_vec(),
            1 => Sha384::digest(&e).to_vec(),
            _ => Sha512::digest(&e).to_vec(),
        };
        round += 1;
        if round >= 64 && u32::from(*e.last().expect("not empty")) <= round - 32 {
            break;
        }
    }
    k[..32].try_into().expect("at least 32 bytes")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `/Encrypt` dictionary of version `v` and revision `r`, with `rest` added.
    fn dict(v: i64, r: i64, rest: &[(&[u8], Value)]) -> Dict {
        let mut d = Dict::default();
        d.set(b"Filter", Value::Name(b"Standard".to_vec()));
        d.set(b"V", Value::Int(v));
        d.set(b"R", Value::Int(r));
        d.set(b"O", Value::String(vec![0; 32]));
        d.set(b"U", Value::String(vec![0; 32]));
        d.set(b"P", Value::Int(-3904));
        for (k, v) in rest {
            d.set(k, v.clone());
        }
        d
    }

    #[test]
    fn a_version_4_key_shorter_than_128_bits_is_refused_as_readers_take_it_differently() {
        let mut cf = Dict::default();
        let mut std_cf = Dict::default();
        std_cf.set(b"CFM", Value::Name(b"AESV2".to_vec()));
        cf.set(b"StdCF", Value::Dict(std_cf));
        let filters = [
            (&b"CF"[..], Value::Dict(cf)),
            (b"StmF", Value::Name(b"StdCF".to_vec())),
            (b"StrF", Value::Name(b"StdCF".to_vec())),
        ];
        assert!(Handler::read(&dict(4, 4, &filters)).is_some(), "128 bits by default");
        let short = [filters.as_slice(), &[(b"Length", Value::Int(40))]].concat();
        assert!(Handler::read(&dict(4, 4, &short)).is_none());
    }

    #[test]
    fn filling_in_is_allowed_by_bit_6_or_from_revision_3_by_bit_9() {
        let with = |r: i64, p: i64| Handler::read(&dict(2, r, &[(b"P", Value::Int(p))])).unwrap().allows_filling();
        assert!(with(2, -3904 + 32) && with(3, -3904 + 32));
        assert!(with(3, -3904 + 256));
        assert!(!with(2, -3904 + 256), "bit 9 means nothing at revision 2");
        assert!(!with(3, -3904));
    }

    #[test]
    fn changes_are_allowed_by_bit_4() {
        let with = |p: i64| Handler::read(&dict(2, 3, &[(b"P", Value::Int(p))])).unwrap().allows_changes();
        assert!(with(-3904 + 8));
        assert!(!with(-3904 + 32 + 256), "filling in isn't changing");
    }

    #[test]
    fn embedded_files_take_the_eff_crypt_filter_and_the_streams_one_without_it() {
        let filter = |cfm: &[u8]| {
            let mut f = Dict::default();
            f.set(b"CFM", Value::Name(cfm.to_vec()));
            Value::Dict(f)
        };
        let mut cf = Dict::default();
        cf.set(b"StdCF", filter(b"AESV2"));
        cf.set(b"Plain", filter(b"None"));
        let std_cf = Value::Name(b"StdCF".to_vec());
        let filters = [(&b"CF"[..], Value::Dict(cf)), (b"StmF", std_cf.clone()), (b"StrF", std_cf)];
        let files = |rest: &[(&[u8], Value)]| {
            Handler::read(&dict(4, 4, &[filters.as_slice(), rest].concat())).map(|h| (h.streams, h.files))
        };
        assert_eq!(files(&[]), Some((Cipher::Aes128, Cipher::Aes128)));
        assert_eq!(files(&[(b"EFF", Value::Name(b"Plain".to_vec()))]), Some((Cipher::Aes128, Cipher::Identity)));
        assert_eq!(files(&[(b"EFF", Value::Name(b"Identity".to_vec()))]), Some((Cipher::Aes128, Cipher::Identity)));
        let modify = |rest: &[(&[u8], Value)], owner| {
            let rest = [filters.as_slice(), rest, &[(b"P", Value::Int(-3904 + 8))]].concat();
            Handler::read(&dict(4, 4, &rest)).unwrap().permissions(owner).modify
        };
        assert!(modify(&[], false) && modify(&[(b"EFF", Value::Name(b"StdCF".to_vec()))], false));
        let plain = [(&b"EFF"[..], Value::Name(b"Plain".to_vec()))];
        assert!(!modify(&plain, false) && !modify(&plain, true), "hayro would read them by /StmF");
        let sign = [filters.as_slice(), &plain, &[(b"P", Value::Int(-3904 + 32 + 8))]].concat();
        let handler = Handler::read(&dict(4, 4, &sign)).unwrap();
        assert_eq!(handler.may_sign(), MaySign::ANYWHERE, "a signature writes no embedded file");

        let encryption = Encryption {
            key: vec![7; 16],
            strings: Cipher::Aes128,
            streams: Cipher::Aes128,
            files: Cipher::Identity,
            encrypt_metadata: true,
        };
        let stream = |kind: &[u8]| {
            let mut dict = Dict::default();
            dict.set(b"Type", Value::Name(kind.to_vec()));
            Obj::Stream { dict, data: b"data".to_vec() }
        };
        let id = ObjectIdentifier::new(9, 0);
        let data = |obj: Option<Obj>| match obj {
            Some(Obj::Stream { data, .. }) => data,
            _ => panic!("a stream"),
        };
        assert_eq!(data(encryption.seal(id, &stream(b"EmbeddedFile"))), b"data", "by /EFF");
        assert_ne!(data(encryption.seal(id, &stream(b"XObject"))), b"data", "by /StmF");
    }

    #[test]
    fn a_signatures_contents_stay_plain_but_no_other_string_does() {
        let text = |s: &[u8]| Value::String(s.to_vec());
        let sealed = |cipher, kind: &[u8]| {
            let key = vec![7; if cipher == Cipher::Aes256 { 32 } else { 16 }];
            let encryption =
                Encryption { key, strings: cipher, streams: cipher, files: cipher, encrypt_metadata: true };
            let mut dict = Dict::default();
            dict.set(b"Type", Value::Name(kind.to_vec()));
            dict.set(b"Contents", text(b"contents"));
            dict.set(b"Reason", text(b"reason"));
            match encryption.seal(ObjectIdentifier::new(9, 0), &Obj::Value(Value::Dict(dict))) {
                Some(Obj::Value(Value::Dict(d))) => (d.get(b"Contents").cloned(), d.get(b"Reason").cloned()),
                _ => panic!("a dictionary"),
            }
        };
        for cipher in [Cipher::Rc4, Cipher::Aes128, Cipher::Aes256] {
            for kind in [&b"Sig"[..], b"DocTimeStamp"] {
                let (contents, reason) = sealed(cipher, kind);
                assert_eq!(contents, Some(Value::HexString(b"contents".to_vec())), "{cipher:?}");
                assert!(!matches!(reason, Some(Value::HexString(r)) if r == b"reason"), "{cipher:?}");
            }
            let (comment, _) = sealed(cipher, b"Annot");
            assert!(!matches!(comment, Some(Value::HexString(c)) if c == b"contents"), "{cipher:?}: a comment's text");
        }
    }

    #[test]
    fn signing_in_an_empty_field_is_filling_in_and_in_a_new_one_takes_bits_6_and_4() {
        let with = |r: i64, p: i64| Handler::read(&dict(2, r, &[(b"P", Value::Int(p))])).unwrap().may_sign();
        let (bit_4, bit_6, bit_9) = (8, 32, 256);
        let only_empty = MaySign::in_empty_fields_only(CantSign::Permissions);
        let nowhere = MaySign::nowhere(CantSign::Permissions);
        assert_eq!(with(3, -3904 + bit_6 + bit_4), MaySign::ANYWHERE);
        assert_eq!(with(3, -3904 + bit_9 + bit_4), only_empty, "bit 6 is missing");
        assert_eq!(with(3, -3904 + bit_6), only_empty, "bit 4 is missing");
        assert_eq!(with(3, -3904 + bit_9), only_empty);
        assert_eq!(with(2, -3904 + bit_9 + bit_4), nowhere, "bit 9 means nothing at revision 2");
        assert_eq!(with(3, -3904 + bit_4), nowhere);
    }

    #[test]
    fn a_crypt_filter_or_its_name_given_by_reference_is_refused_and_a_null_one_is_absent() {
        let mut aes = Dict::default();
        aes.set(b"CFM", Value::Name(b"AESV2".to_vec()));
        let cf = |std_cf: Value| {
            let mut cf = Dict::default();
            cf.set(b"StdCF", std_cf);
            (&b"CF"[..], Value::Dict(cf))
        };
        let std_cf = Value::Name(b"StdCF".to_vec());
        let reference = Value::Ref(ObjectIdentifier::new(20, 0));
        let read = |rest: &[(&[u8], Value)]| Handler::read(&dict(4, 4, rest)).map(|h| (h.strings, h.streams, h.files));
        // hayro resolves the references, so it reads them encrypted; written as the identity
        // they'd be cleartext in an encrypted file.
        assert_eq!(read(&[cf(reference.clone()), (b"StmF", std_cf.clone()), (b"StrF", std_cf.clone())]), None);
        let filters = [cf(Value::Dict(aes)), (b"StrF", std_cf.clone())];
        assert_eq!(read(&[filters.as_slice(), &[(b"StmF", reference.clone())]].concat()), None);
        let with = |rest: &[(&[u8], Value)]| read(&[filters.as_slice(), &[(b"StmF", std_cf.clone())], rest].concat());
        assert_eq!(with(&[(b"EFF", reference)]), None);
        let aes = Some((Cipher::Aes128, Cipher::Aes128, Cipher::Aes128));
        assert_eq!(with(&[(b"EFF", Value::Null)]), aes, "a null /EFF is none: the streams' filter");
        assert_eq!(with(&[]), aes);
    }

    #[test]
    fn the_file_identifier_is_read_as_written_and_one_given_by_reference_is_refused() {
        // A trailer with `/ID` entry `id` after an empty xref table at offset 5.
        let base = |id: &str| {
            format!(
                "%PDF\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Root 1 0 R{id} >>\nstartxref\n5\n%%EOF\n"
            )
        };
        let file_id = |id| BaseXref::read(base(id).as_bytes()).unwrap().file_id();
        assert_eq!(file_id(" /ID [<0102> <0304>]"), Some(vec![1, 2]));
        assert_eq!(file_id(""), Some(Vec::new()), "none: an empty one");
        assert_eq!(file_id(" /ID null"), Some(Vec::new()));
        assert_eq!(file_id(" /ID 5 0 R"), None, "hayro resolves it; the writer can't");
    }
}
