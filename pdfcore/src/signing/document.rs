//! Signing a document ([`sign`]): one incremental update (ADR 0003) with the signature
//! dictionary, the signature field that holds it and what names the field: its page's `/Annots`
//! and the form's `/Fields`.
//!
//! The update is written with placeholders first, as the signature signs the whole file but
//! itself: `/Contents` as long as the CMS gets at most, in zeros, and a `/ByteRange` wide enough
//! for any file. Then the byte range is put in, spaces filling it up, then the CMS of the bytes
//! it names; the zeros left over stay. The file is otherwise the writer's, and the same each time
//! for the same time and identity, if that one's signatures are (a smart card's may differ).

use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::object::{Array, Dict as HayroDict, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

use super::cms::CmsBuilder;
use super::{CantSign, SigningError, SigningIdentity};
use crate::pdf_date::pdf_date;
use crate::text_string::text_bytes;
use crate::writer::{self, Dict, Obj, Update, Value, WriteError, alloc};
use crate::{Bytes, Document, LocalTime, OpenError, SaveBytes, SaveOutcome, mark, prepare_save, signatures};

/// Where a signature goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignaturePlace {
    /// In a new signature field without a spot to see, on page `page` (from 0).
    Invisible { page: usize },
}

/// What a signature says besides who signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningDetails {
    /// When it's signed, by the computer's clock.
    pub time: LocalTime,
    /// Why, where, and how to reach the signer, as they entered it; blank ones are left out.
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
}

/// Why a document couldn't be signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignError {
    /// It doesn't open.
    Open(OpenError),
    /// It doesn't allow the signature.
    CantSign(CantSign),
    /// It has no such page.
    NoSuchPage(usize),
    /// The signing time is one a PDF can't say: before 1970 or after 9999.
    Time,
    /// One of the signing identity's certificates can't be read, or its own isn't for its key.
    Certificate,
    /// The signing identity couldn't sign.
    Identity(SigningError),
}

impl fmt::Display for SignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignError::Open(e) => e.fmt(f),
            SignError::CantSign(reason) => write!(f, "{reason}."),
            SignError::NoSuchPage(p) => write!(f, "The document has no page {}.", p + 1),
            SignError::Time => f.write_str("The computer's clock is wrong."),
            SignError::Certificate => f.write_str("One of the signing identity's certificates can't be used."),
            SignError::Identity(e) => write!(f, "{e}."),
        }
    }
}

impl std::error::Error for SignError {}

/// For the certificates, the only DER here that isn't ours: what we write ourselves always encodes.
impl From<der::Error> for SignError {
    fn from(_: der::Error) -> SignError {
        SignError::Certificate
    }
}

impl From<SigningError> for SignError {
    fn from(e: SigningError) -> SignError {
        SignError::Identity(e)
    }
}

impl From<CantSign> for SignError {
    fn from(reason: CantSign) -> SignError {
        SignError::CantSign(reason)
    }
}

impl From<WriteError> for SignError {
    fn from(e: WriteError) -> SignError {
        SignError::CantSign(match e {
            WriteError::NoXref => CantSign::Damaged,
            WriteError::Encrypted => CantSign::Encryption,
        })
    }
}

/// A number as wide as any a byte range needs, where it's put in later.
const BYTE_RANGE_PLACEHOLDER: i64 = 999_999_999_999;

/// What a save of `bytes`, a document's current bytes, writes ([`prepare_save`]), signed as
/// [`sign`] does, and what the save made of them: whether removed content is gone from them. A
/// compacted rewrite mends cross-reference data that doesn't lead to the objects, so `bytes` may
/// be signed here where [`Document::may_sign`] calls them damaged.
pub fn save_and_sign(
    bytes: &Bytes,
    password: &str,
    identity: &dyn SigningIdentity,
    place: SignaturePlace,
    details: &SigningDetails,
) -> Result<SaveBytes, SignError> {
    let SaveBytes { bytes, outcome } = prepare_save(bytes);
    if outcome == SaveOutcome::Damaged {
        return Err(CantSign::Damaged.into());
    }
    Ok(SaveBytes { bytes: sign(&bytes, password, identity, place, details)?, outcome })
}

/// The document `bytes`, as a save wrote it (see [`save_and_sign`]), which opens with
/// `password`, signed by `identity` at `place`: `bytes` with one incremental update appended. An
/// error if the document doesn't allow it (see [`Document::may_sign`]).
pub fn sign(
    bytes: &Bytes,
    password: &str,
    identity: &dyn SigningIdentity,
    place: SignaturePlace,
    details: &SigningDetails,
) -> Result<Bytes, SignError> {
    let doc = Document::open_with_password(bytes.clone(), password).map_err(SignError::Open)?;
    let SignaturePlace::Invisible { page } = place;
    doc.may_sign().in_new_field?;
    let base_xref = doc.last_xref.as_ref().map_err(|e| e.clone())?;
    let encryption = match doc.security.is_encrypted() {
        true => Some(doc.security.encryption(password).ok_or(CantSign::Encryption)?),
        false => None,
    };
    let cms_builder = CmsBuilder::new(identity)?;
    let contents_len = cms_builder.max_len()?;

    let mut update = Update::default();
    let mut next = base_xref.next_object_number();
    let signature = alloc(&mut next);
    update.set(signature, Obj::Value(Value::Dict(signature_dict(details, contents_len)?)));
    add_invisible_field(&doc, page, signature, &mut next, &mut update)?;

    let written = writer::append(bytes, base_xref, &update, encryption.as_ref())?;
    let at = written.offset(signature).expect("the update has the signature");
    let mut signed = written.bytes;
    let [start, end] = fill_in_byte_range(&mut signed, at);
    let cms = cms_builder.sign(&[&signed[..start], &signed[end..]])?;
    if cms.len() > contents_len {
        return Err(SigningError("the signature is longer than its certificate's key makes them".into()).into());
    }
    for (digits, byte) in signed[start + 1..end - 1].chunks_mut(2).zip(cms) {
        digits.copy_from_slice(format!("{byte:02x}").as_bytes());
    }
    Ok(Arc::new(signed))
}

/// The signature dictionary saying `details`, its `/ByteRange` and its `/Contents` of
/// `contents_len` bytes placeholders, in this order and before anything entered.
fn signature_dict(details: &SigningDetails, contents_len: usize) -> Result<Dict, SignError> {
    let time = pdf_date(details.time.time, details.time.utc_offset_minutes).ok_or(SignError::Time)?;
    let name = |n: &[u8]| Value::Name(n.to_vec());
    let mut dict = Dict::default();
    dict.set(b"Type", name(b"Sig"));
    dict.set(b"Filter", name(b"Adobe.PPKLite"));
    dict.set(b"SubFilter", name(b"ETSI.CAdES.detached"));
    let placeholder = || Value::Int(BYTE_RANGE_PLACEHOLDER);
    dict.set(b"ByteRange", Value::Array(vec![Value::Int(0), placeholder(), placeholder(), placeholder()]));
    dict.set(b"Contents", Value::HexString(vec![0; contents_len]));
    dict.set(b"M", Value::String(time.into_bytes()));
    for (key, text) in
        [(&b"Reason"[..], &details.reason), (b"Location", &details.location), (b"ContactInfo", &details.contact)]
    {
        if let Some(text) = text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            dict.set(key, Value::String(text_bytes(text)));
        }
    }
    Ok(dict)
}

/// Puts the byte range of the signature whose object starts at `at` in its place in `file`: all
/// of it but the signature's `/Contents`, which starts (`<`) and ends (after `>`) where returned.
fn fill_in_byte_range(file: &mut [u8], at: usize) -> [usize; 2] {
    let find = |from: usize, what: &[u8]| {
        from + file[from..].windows(what.len()).position(|w| w == what).expect("the signature as written")
    };
    let range = find(at, b"/ByteRange [") + b"/ByteRange [".len();
    let range_end = find(range, b"]");
    let start = find(range_end, b"/Contents <") + b"/Contents ".len();
    let end = find(start, b">") + 1;
    let numbers = format!("0 {start} {end} {}", file.len() - end);
    let width = range_end - range;
    file[range..range_end].copy_from_slice(format!("{numbers:<width$}").as_bytes());
    [start, end]
}

/// Adds to `update` a new signature field on page `page` of `doc` holding the signature
/// `signature`, its own widget, which has no area.
fn add_invisible_field(
    doc: &Document,
    page: usize,
    signature: ObjectIdentifier,
    next: &mut u32,
    update: &mut Update,
) -> Result<(), SignError> {
    let xref = doc.pdf.xref();
    let pages = doc.pdf.pages();
    let page_dict = pages.get(page).ok_or(SignError::NoSuchPage(page))?.raw();
    let page_id = page_dict.obj_id().ok_or(CantSign::Damaged)?;

    let field = alloc(next);
    let mut dict = Dict::default();
    dict.set(b"Type", Value::Name(b"Annot".to_vec()));
    dict.set(b"Subtype", Value::Name(b"Widget".to_vec()));
    dict.set(b"FT", Value::Name(b"Sig".to_vec()));
    dict.set(b"T", Value::String(new_field_name(xref).into_bytes()));
    dict.set(b"V", Value::Ref(signature));
    dict.set(b"Rect", Value::Array(vec![Value::Int(0); 4]));
    // Print and Locked.
    dict.set(b"F", Value::Int(132));
    dict.set(b"P", Value::Ref(page_id));
    update.set(field, Obj::Value(Value::Dict(dict)));

    let mut new_page = Dict::from_hayro(page_dict);
    let annots = page_dict.get_ref(b"Annots");
    let shared = |p: &HayroDict<'_>| p.obj_id() != Some(page_id) && p.get_ref(b"Annots") == annots;
    if annots.is_some() && pages.iter().any(|p| shared(p.raw())) {
        // The field is on this page only, so the page gets a list of its own.
        new_page.set(b"Annots", Value::Array(mark::annots(&new_page, update, xref)));
    }
    if push(&mut new_page, b"Annots", field, update, xref) {
        update.set(page_id, Obj::Value(Value::Dict(new_page)));
    }
    add_to_form(field, xref, next, update)
}

/// Adds the signature field `field` to the form (`/AcroForm`), and says there that the document
/// is signed. The catalog is written anew only if the form is in it or there's none yet.
fn add_to_form(field: ObjectIdentifier, xref: &XRef, next: &mut u32, update: &mut Update) -> Result<(), SignError> {
    let mut catalog = writer::current_dict(update, xref, xref.root_id()).ok_or(CantSign::Damaged)?;
    let existing = match catalog.get(b"AcroForm") {
        Some(&Value::Ref(id)) => writer::current_dict(update, xref, id).map(|d| (Some(id), d)),
        Some(Value::Dict(d)) => Some((None, d.clone())),
        _ => None,
    };
    let is_new = existing.is_none();
    let (id, mut form) = existing.unwrap_or_else(|| (Some(alloc(next)), Dict::default()));
    let mut changed = push(&mut form, b"Fields", field, update, xref);
    // SignaturesExist and AppendOnly, next to whatever else it says.
    let flags = match form.get(b"SigFlags") {
        Some(&Value::Int(flags)) => flags,
        Some(&Value::Ref(id)) => xref.get::<i64>(id).unwrap_or(0),
        _ => 0,
    };
    if flags & 3 != 3 {
        form.set(b"SigFlags", Value::Int(flags | 3));
        changed = true;
    }
    if !changed {
        return Ok(());
    }
    match id {
        Some(id) => update.set(id, Obj::Value(Value::Dict(form))),
        None => catalog.set(b"AcroForm", Value::Dict(form)),
    }
    if is_new && let Some(id) = id {
        catalog.set(b"AcroForm", Value::Ref(id));
    }
    if is_new || id.is_none() {
        update.set(xref.root_id(), Obj::Value(Value::Dict(catalog)));
    }
    Ok(())
}

/// Adds a reference to `item` to the end of `dict`'s array `key`, or to a new one if it has none.
/// If the array is an object of its own, that's what's written anew, and `dict` stays as it is;
/// whether `dict` changed.
fn push(dict: &mut Dict, key: &[u8], item: ObjectIdentifier, update: &mut Update, xref: &XRef) -> bool {
    let item = Value::Ref(item);
    match dict.get(key) {
        Some(&Value::Ref(id)) if let Some(array) = xref.get::<Array<'_>>(id) => {
            let items = array.raw_iter().map(|v| Value::from_hayro(&v)).chain([item]).collect();
            update.set(id, Obj::Value(Value::Array(items)));
            return false;
        }
        Some(Value::Array(items)) => {
            let items = items.iter().cloned().chain([item]).collect();
            dict.set(key, Value::Array(items));
        }
        _ => dict.set(key, Value::Array(vec![item])),
    }
    true
}

/// The first of `Signature1`, `Signature2`… that no field has.
fn new_field_name(xref: &XRef) -> String {
    let catalog = xref.get::<HayroDict<'_>>(xref.root_id());
    let taken = catalog.map(|c| signatures::field_names(&c, xref)).unwrap_or_default();
    (1..).map(|n| format!("Signature{n}")).find(|n| !taken.contains(n)).expect("a number not taken")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use hayro::hayro_syntax::object::FromBytes as _;
    use p384::ecdsa::signature::Signer as _;
    use rsa::pkcs8::DecodePrivateKey;

    use super::*;
    use crate::links::tests::pdf_bytes_with;
    use crate::signatures::test_signing::Signer as TestSigner;
    use crate::signing::SigningAlgorithm;
    use crate::writer::BaseXref;
    use crate::{Signature, SignatureOutcome};

    /// The P-384 test identity.
    struct P384(Vec<Vec<u8>>);

    impl P384 {
        fn new() -> P384 {
            P384(vec![der::Encode::to_der(&TestSigner::Tsa.certificate()).unwrap()])
        }
    }

    impl SigningIdentity for P384 {
        fn certificates(&self) -> &[Vec<u8>] {
            &self.0
        }

        fn algorithm(&self) -> SigningAlgorithm {
            SigningAlgorithm::EcdsaP384Sha384
        }

        fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SigningError> {
            let key = p384::ecdsa::SigningKey::from_pkcs8_der(&TestSigner::Tsa.key_der()).unwrap();
            let signature: p384::ecdsa::Signature = key.sign(bytes);
            Ok(signature.to_der().as_bytes().to_vec())
        }
    }

    /// `base` signed on page 1 by the P-384 identity, and its one signature, which is intact.
    fn signed(base: &Bytes) -> (Bytes, Signature) {
        let time = LocalTime { time: UNIX_EPOCH + Duration::from_secs(1_797_685_380), utc_offset_minutes: 0 };
        let blank = Some(" ".to_string());
        let details = SigningDetails { time, reason: blank.clone(), location: blank, contact: None };
        let signed = sign(base, "", &P384::new(), SignaturePlace::Invisible { page: 0 }, &details).unwrap();
        let mut signatures = Document::open(signed.clone()).unwrap().signatures();
        assert_eq!(signatures.len(), 1);
        let signature = signatures.remove(0);
        assert_eq!((&signature.outcome, signature.page), (&SignatureOutcome::Intact, Some(0)));
        (signed, signature)
    }

    /// What was appended to `base`, and the numbers of the objects in it.
    fn appended(base: &Bytes, signed: &Bytes) -> (String, Vec<u32>) {
        assert!(signed.starts_with(base));
        let text = String::from_utf8(signed[base.len()..].to_vec()).unwrap();
        let numbers = text.lines().filter_map(|l| l.strip_suffix(" 0 obj")?.parse().ok()).collect();
        (text, numbers)
    }

    #[test]
    fn a_p384_identity_signs_with_sha384_and_blank_details_are_left_out() {
        let base = pdf_bytes_with("", &[], &[] as &[&str], 0);
        let (signed, signature) = signed(&base);
        assert_eq!((signature.format.digest, signature.format.key.as_deref()), (Some("SHA-384"), Some("ECDSA P-384")));
        let (text, _) = appended(&base, &signed);
        assert!(!text.contains("/Reason") && !text.contains("/Location") && !text.contains("/ContactInfo"));
    }

    #[test]
    fn a_document_without_a_form_gets_one() {
        // Objects 1 to 6: the catalog, and page 1 is 3.
        let base = pdf_bytes_with("", &[], &[] as &[&str], 0);
        let (signed, _) = signed(&base);
        let (text, numbers) = appended(&base, &signed);
        assert_eq!(numbers, [1, 3, 7, 8, 9], "catalog, page, signature, field, form");
        assert!(text.contains("<</Fields [8 0 R]/SigFlags 3>>") && text.contains("/AcroForm 9 0 R"), "{text}");
        assert!(text.contains("/Annots [8 0 R]"));
    }

    #[test]
    fn a_form_in_the_catalog_keeps_what_it_has() {
        let form = "/AcroForm << /Fields [<< /FT /Tx /T (Name) >>] /DA (/Helv 0 Tf) /SigFlags 4 >>";
        let base = pdf_bytes_with(form, &[], &[] as &[&str], 0);
        let (signed, _) = signed(&base);
        let (text, numbers) = appended(&base, &signed);
        assert_eq!(numbers, [1, 3, 7, 8], "the form stays in the catalog");
        let form = "/AcroForm <</DA (/Helv 0 Tf)/Fields [<</FT /Tx/T (Name)>> 8 0 R]/SigFlags 7>>";
        assert!(text.contains(form), "{text}");
    }

    #[test]
    fn a_form_and_its_fields_that_are_objects_leave_the_catalog_as_it_is() {
        let base =
            pdf_bytes_with("/AcroForm 7 0 R", &["<< /Fields 8 0 R /SigFlags 8 0 R >>", "[null]"], &[] as &[&str], 0);
        let (signed_once, _) = signed(&base);
        let (text, numbers) = appended(&base, &signed_once);
        assert_eq!(numbers, [3, 7, 8, 9, 10]);
        assert!(text.contains("8 0 obj\n[null 10 0 R]") && text.contains("/Fields 8 0 R/SigFlags 3"), "{text}");

        let form = "<< /Fields 8 0 R /SigFlags 9 0 R >>";
        let flagged = |flags| {
            let base = pdf_bytes_with("/AcroForm 7 0 R", &[form, "[]", flags], &[] as &[&str], 0);
            appended(&base, &signed(&base).0)
        };
        let (_, numbers) = flagged("3");
        assert_eq!(numbers, [3, 8, 10, 11], "nor the form, where it says the document is signed");
        let (text, numbers) = flagged("4");
        assert_eq!(numbers, [3, 7, 8, 10, 11]);
        assert!(text.contains("/SigFlags 7"), "{text}");
    }

    #[test]
    fn the_new_field_has_the_first_name_no_field_has() {
        let name = |fields: &str| {
            let form = format!("/AcroForm << /Fields [{fields}] >>");
            signed(&pdf_bytes_with(&form, &[], &[] as &[&str], 0)).1.field
        };
        assert_eq!(name("<< /FT /Sig /T (Signature2) >>"), "Signature1");
        // A text field, a group, and one under a parent without a name.
        let taken = "<< /FT /Tx /T (Signature1) >> << /T (Signature2) /Kids [<< /FT /Tx /T (Signature4) >>] >> \
                     << /Kids [<< /FT /Btn /T (Signature3) >>] >>";
        assert_eq!(name(taken), "Signature4", "Signature2.Signature4 is another");
    }

    /// A document whose pages `pages` (3 the first, 6 the second) list their annotations, a note,
    /// in array 8.
    fn with_listed_annots(pages: &[u32]) -> Bytes {
        let note = "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (Hi) >>";
        let base = pdf_bytes_with("", &[note, "[7 0 R]"], &[] as &[&str], 0);
        let doc = Document::open(base.clone()).unwrap();
        let mut update = Update::default();
        for &page in pages {
            let id = ObjectIdentifier::new(page, 0);
            let mut dict = writer::current_dict(&update, doc.pdf.xref(), id).unwrap();
            dict.set(b"Annots", Value::Ref(ObjectIdentifier::new(8, 0)));
            update.set(id, Obj::Value(Value::Dict(dict)));
        }
        Arc::new(writer::append(&base, &BaseXref::read(&base).unwrap(), &update, None).unwrap().bytes)
    }

    #[test]
    fn annotations_listed_in_an_array_of_their_own_get_the_field_there() {
        let base = with_listed_annots(&[3]);
        let (signed, _) = signed(&base);
        let (text, numbers) = appended(&base, &signed);
        assert_eq!(numbers, [1, 8, 9, 10, 11], "the array, not the page");
        assert!(text.contains("[7 0 R 10 0 R]"), "{text}");
        assert_eq!(Document::open(signed).unwrap().comments(0).len(), 1);
    }

    #[test]
    fn pages_that_share_their_annotations_dont_share_the_field() {
        let base = with_listed_annots(&[3, 6]);
        let (signed, _) = signed(&base);
        let (text, numbers) = appended(&base, &signed);
        assert_eq!(numbers, [1, 3, 9, 10, 11], "the page, with a list of its own");
        assert!(text.contains("/Annots [7 0 R 10 0 R]"), "{text}");
        let doc = Document::open(signed).unwrap();
        assert_eq!((doc.comments(0).len(), doc.comments(1).len()), (1, 1));
    }

    #[test]
    fn an_encrypted_and_certified_document_is_signed_where_its_level_allows_it() {
        let file = format!("{}/../fixtures/viewer-test-password-aes256.pdf", env!("CARGO_MANIFEST_DIR"));
        let base = Arc::new(std::fs::read(file).unwrap());
        let doc = Document::open_with_password(base.clone(), "owner").unwrap();
        let certified = |level: &str| {
            let perms = format!(
                "<< /DocMDP << /Type /Sig /Reference [<< /TransformMethod /DocMDP /TransformParams << /P {level} >> >>] >> >>"
            );
            let perms = Dict::from_hayro(&HayroDict::from_bytes(perms.as_bytes()).unwrap());
            let mut update = Update::default();
            let root = doc.pdf.xref().root_id();
            let mut catalog = writer::current_dict(&update, doc.pdf.xref(), root).unwrap();
            catalog.set(b"Perms", Value::Dict(perms));
            update.set(root, Obj::Value(Value::Dict(catalog)));
            let encryption = doc.security.encryption("owner").unwrap();
            let xref = doc.last_xref.as_ref().unwrap();
            Arc::new(writer::append(&base, xref, &update, Some(&encryption)).unwrap().bytes)
        };
        let signed = |base: &Bytes| {
            let time = LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 };
            let details = SigningDetails { time, reason: None, location: None, contact: None };
            sign(base, "owner", &P384::new(), SignaturePlace::Invisible { page: 0 }, &details)
        };
        for level in ["1", "2"] {
            assert_eq!(signed(&certified(level)), Err(CantSign::Certified.into()), "{level}");
        }
        let signed = signed(&certified("3")).unwrap();
        let signatures = Document::open_with_password(signed, "owner").unwrap().signatures();
        assert_eq!(signatures.last().unwrap().outcome, SignatureOutcome::Intact);
    }
}
