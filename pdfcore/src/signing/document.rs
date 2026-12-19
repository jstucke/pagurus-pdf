//! Signing a document ([`sign`]): one incremental update (ADR 0003) with the signature
//! dictionary, the signature field that holds it with what it looks like (`appearance.rs`), and
//! what names a new field: its page's `/Annots` and the form's `/Fields`.
//!
//! The update is written with placeholders first, as the signature signs the whole file but
//! itself: `/Contents` as long as the CMS gets at most, in zeros, and a `/ByteRange` wide enough
//! for any file. Then the byte range is put in, spaces filling it up, then the CMS of the bytes
//! it names; the zeros left over stay. The file is otherwise the writer's, and the same each time
//! for the same time and identity, if that one's signatures are (a smart card's may differ).

use std::fmt;
use std::sync::Arc;

use hayro::hayro_syntax::object::{Array, Dict as HayroDict, Name, Object, ObjectIdentifier};
use hayro::hayro_syntax::page::Rotation;
use hayro::hayro_syntax::xref::XRef;
use hayro::kurbo::Rect;

use super::cms::CmsBuilder;
use super::{CantSign, SigningError, SigningIdentity, appearance};
use crate::appearance::{appearance_dict, rect_value, round};
use crate::links::{Quad, annot_rect, page_transform};
use crate::objects::resolve;
use crate::pdf_date::pdf_date;
use crate::signatures::{EmptyField, Place};
use crate::text_string::text_bytes;
use crate::writer::{self, Dict, Obj, Update, Value, WriteError, alloc};
use crate::{Bytes, Document, LocalTime, OpenError, SaveBytes, SaveOutcome, mark, prepare_save, signatures};

/// Where a signature goes.
#[derive(Clone, Debug, PartialEq)]
pub enum SignaturePlace {
    /// In a new signature field without a spot to see, on page `page` (from 0).
    Invisible { page: usize },
    /// In a new signature field that shows who signed, when and why at `rect` on page `page`
    /// (from 0), in page points as [`crate::SignatureSpot::rect`].
    Visible { page: usize, rect: Rect },
    /// In the empty signature field with this name and place among them (see
    /// [`crate::EmptySignatureField`]), which shows the same if it has a spot to see.
    EmptyField { field: String, field_order: usize },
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
    /// The spot for the signature has no area.
    NoArea,
    /// It has no such empty signature field, by its name.
    NoSuchField(String),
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
            SignError::NoArea => f.write_str("The spot for the signature has no area."),
            SignError::NoSuchField(name) => write!(f, "The document has no empty signature field “{name}”."),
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

/// The flag (`/F`) of an annotation that stays as it is where its page is turned.
const NO_ROTATE: i64 = 16;

/// What a save of `bytes`, a document's current bytes, writes ([`prepare_save`]), signed as
/// [`sign`] does, and what the save made of them: whether removed content is gone from them. A
/// compacted rewrite mends cross-reference data that doesn't lead to the objects, so `bytes` may
/// be signed here where [`Document::may_sign`] calls them damaged.
pub fn save_and_sign(
    bytes: &Bytes,
    password: &str,
    identity: &dyn SigningIdentity,
    place: &SignaturePlace,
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
    place: &SignaturePlace,
    details: &SigningDetails,
) -> Result<Bytes, SignError> {
    let doc = Document::open_with_password(bytes.clone(), password).map_err(SignError::Open)?;
    let may_sign = doc.may_sign();
    match place {
        SignaturePlace::Invisible { .. } | SignaturePlace::Visible { .. } => may_sign.in_new_field?,
        SignaturePlace::EmptyField { .. } => may_sign.in_empty_field?,
    }
    let base_xref = doc.last_xref.as_ref().map_err(|e| e.clone())?;
    let encryption = match doc.security.is_encrypted() {
        true => Some(doc.security.encryption(password).ok_or(CantSign::Encryption)?),
        false => None,
    };
    let cms_builder = CmsBuilder::new(identity)?;
    let contents_len = cms_builder.max_len()?;

    let mut dict = signature_dict(details, contents_len)?;
    let mut next = base_xref.next_object_number();
    let signature = alloc(&mut next);
    let text = appearance::text(cms_builder.signer_name().as_deref(), details);
    let mut added = SignatureUpdate { doc: &doc, signature, text, next, update: Update::default() };
    match *place {
        SignaturePlace::Invisible { page } => added.add_field(page, None)?,
        SignaturePlace::Visible { page, rect } => added.add_field(page, Some(rect))?,
        SignaturePlace::EmptyField { ref field, field_order } => {
            let found = signatures::empty_fields(&doc.pdf).into_iter().nth(field_order);
            let (field, places) =
                found.filter(|(f, _)| f.name == *field).ok_or_else(|| SignError::NoSuchField(field.clone()))?;
            if let Some(lock) = field.dict.get::<HayroDict<'_>>(b"Lock")
                && let Some(reference) = lock_reference(&lock, doc.pdf.xref())
            {
                dict.set(b"Reference", Value::Array(vec![Value::Dict(reference)]));
            }
            added.fill_field(&field, &places)?;
        }
    }
    let mut update = added.update;
    update.set(signature, Obj::Value(Value::Dict(dict)));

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

/// The signature reference that locks the fields a signature field's `/Lock`, `lock`, names
/// (ISO 32000-1, 12.8.2.4): its action and fields, as a FieldMDP transform of the document with
/// cross-reference data `xref`. None if it names no action the standard has.
fn lock_reference(lock: &HayroDict<'_>, xref: &XRef) -> Option<Dict> {
    let name = |n: &[u8]| Value::Name(n.to_vec());
    let action = lock.get::<Name<'_>>(b"Action")?;
    let fields = match action.as_ref() {
        b"All" => None,
        b"Include" | b"Exclude" => Some(lock.get::<Array<'_>>(b"Fields")),
        _ => return None,
    };
    let mut params = Dict::default();
    params.set(b"Type", name(b"TransformParams"));
    params.set(b"Action", name(action.as_ref()));
    if let Some(fields) = fields {
        let names = fields.into_iter().flat_map(|f| f.raw_iter()).filter_map(|f| match resolve(f, xref)? {
            Object::String(s) => Some(Value::String(s.as_bytes().to_vec())),
            _ => None,
        });
        params.set(b"Fields", Value::Array(names.collect()));
    }
    params.set(b"V", name(b"1.2"));
    let mut reference = Dict::default();
    reference.set(b"Type", name(b"SigRef"));
    reference.set(b"TransformMethod", name(b"FieldMDP"));
    reference.set(b"TransformParams", Value::Dict(params));
    reference.set(b"Data", Value::Ref(xref.root_id()));
    Some(reference)
}

/// The update that signs a document, as it's made.
struct SignatureUpdate<'a> {
    doc: &'a Document,
    /// The signature dictionary.
    signature: ObjectIdentifier,
    /// What the signature shows, if it has a spot to see.
    text: Vec<String>,
    /// The next new object's number.
    next: u32,
    update: Update,
}

impl SignatureUpdate<'_> {
    /// Adds a new signature field on page `page` holding the signature, its own widget: at
    /// `rect` (in page points), or without any area.
    fn add_field(&mut self, page: usize, rect: Option<Rect>) -> Result<(), SignError> {
        let xref = self.doc.pdf.xref();
        let pages = self.doc.pdf.pages();
        let on_page = pages.get(page).ok_or(SignError::NoSuchPage(page))?;
        let page_dict = on_page.raw();
        let page_id = page_dict.obj_id().ok_or(CantSign::Damaged)?;

        let field = alloc(&mut self.next);
        let mut dict = Dict::default();
        dict.set(b"Type", Value::Name(b"Annot".to_vec()));
        dict.set(b"Subtype", Value::Name(b"Widget".to_vec()));
        dict.set(b"FT", Value::Name(b"Sig".to_vec()));
        dict.set(b"T", Value::String(new_field_name(xref).into_bytes()));
        dict.set(b"V", Value::Ref(self.signature));
        match rect {
            None => {
                dict.set(b"Rect", Value::Array(vec![Value::Int(0); 4]));
                // Print and Locked.
                dict.set(b"F", Value::Int(132));
            }
            Some(rect) => {
                let rect = Quad::from_rect(rect).transformed(page_transform(on_page).inverse()).bounds();
                let rect = Rect::new(round(rect.x0), round(rect.y0), round(rect.x1), round(rect.y1));
                if !(rect.is_finite() && rect.width() > 0.0 && rect.height() > 0.0) {
                    return Err(SignError::NoArea);
                }
                dict.set(b"Rect", rect_value(rect));
                // Print.
                dict.set(b"F", Value::Int(4));
                dict.set(b"AP", self.appearance(rect, on_page.rotation()));
            }
        }
        dict.set(b"P", Value::Ref(page_id));
        self.set(field, dict);

        let mut new_page = Dict::from_hayro(page_dict);
        let annots = page_dict.get_ref(b"Annots");
        let shared = |p: &HayroDict<'_>| p.obj_id() != Some(page_id) && p.get_ref(b"Annots") == annots;
        if annots.is_some() && pages.iter().any(|p| shared(p.raw())) {
            // The field is on this page only, so the page gets a list of its own.
            new_page.set(b"Annots", Value::Array(mark::annots(&new_page, &self.update, xref)));
        }
        if self.push(&mut new_page, b"Annots", field) {
            self.set(page_id, new_page);
        }
        self.mark_form_signed(Some(field))
    }

    /// Puts the signature in empty field `field`, whose widgets are at `places`, and what it shows
    /// in place of what each of them with a spot to see did.
    fn fill_field(&mut self, field: &EmptyField<'_>, places: &[Place]) -> Result<(), SignError> {
        let mut dict = Dict::from_hayro(&field.dict);
        dict.set(b"V", Value::Ref(self.signature));
        for ((id, widget), place) in field.widgets.iter().zip(places) {
            let (Some(id), Some(page), Some(_), Some(rect)) = (*id, place.page, place.rect, annot_rect(widget)) else {
                continue;
            };
            // A widget that doesn't turn with its page (NoRotate) is upright as it is.
            let turns = widget.get::<i64>(b"F").is_none_or(|f| f & NO_ROTATE == 0);
            let rotation = if turns { self.doc.pdf.pages()[page].rotation() } else { Rotation::None };
            let appearance = self.appearance(rect, rotation);
            if id == field.id {
                dict.set(b"AP", appearance);
            } else {
                let mut widget = Dict::from_hayro(widget);
                widget.set(b"AP", appearance);
                self.set(id, widget);
            }
        }
        self.set(field.id, dict);
        self.mark_form_signed(None)
    }

    /// A widget's `/AP` showing the signature's text, for one whose `/Rect` is `rect` on a page
    /// turned by `rotation`.
    fn appearance(&mut self, rect: Rect, rotation: Rotation) -> Value {
        appearance_dict(appearance::write(&self.text, rect, rotation, &mut self.next, &mut self.update))
    }

    /// Says in the form (`/AcroForm`) that the document is signed, and adds the new signature
    /// field `new_field` to it. The catalog is written anew only if the form is in it or there's
    /// none yet.
    fn mark_form_signed(&mut self, new_field: Option<ObjectIdentifier>) -> Result<(), SignError> {
        let xref = self.doc.pdf.xref();
        let mut catalog = writer::current_dict(&self.update, xref, xref.root_id()).ok_or(CantSign::Damaged)?;
        let existing = match catalog.get(b"AcroForm") {
            Some(&Value::Ref(id)) => writer::current_dict(&self.update, xref, id).map(|d| (Some(id), d)),
            Some(Value::Dict(d)) => Some((None, d.clone())),
            _ => None,
        };
        let is_new = existing.is_none();
        let (id, mut form) = existing.unwrap_or_else(|| (Some(alloc(&mut self.next)), Dict::default()));
        let mut changed = new_field.is_some_and(|field| self.push(&mut form, b"Fields", field));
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
            Some(id) => self.set(id, form),
            None => catalog.set(b"AcroForm", Value::Dict(form)),
        }
        if is_new && let Some(id) = id {
            catalog.set(b"AcroForm", Value::Ref(id));
        }
        if is_new || id.is_none() {
            self.set(xref.root_id(), catalog);
        }
        Ok(())
    }

    /// Adds a reference to `item` to the end of `dict`'s array `key`, or to a new one if it has
    /// none. If the array is an object of its own, that's what's written anew, and `dict` stays as
    /// it is; whether `dict` changed.
    fn push(&mut self, dict: &mut Dict, key: &[u8], item: ObjectIdentifier) -> bool {
        let item = Value::Ref(item);
        match dict.get(key) {
            Some(&Value::Ref(id)) if let Some(array) = self.doc.pdf.xref().get::<Array<'_>>(id) => {
                let items = array.raw_iter().map(|v| Value::from_hayro(&v)).chain([item]).collect();
                self.update.set(id, Obj::Value(Value::Array(items)));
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

    /// Object `id` becomes `dict`.
    fn set(&mut self, id: ObjectIdentifier, dict: Dict) {
        self.update.set(id, Obj::Value(Value::Dict(dict)));
    }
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
        let signed = sign(base, "", &P384::new(), &SignaturePlace::Invisible { page: 0 }, &details).unwrap();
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

    /// `base` signed in its first empty signature field, `field`, by the P-384 identity, and what
    /// was appended to it.
    fn signed_in(base: &Bytes, field: &str) -> (Bytes, String, Vec<u32>) {
        let time = LocalTime { time: UNIX_EPOCH, utc_offset_minutes: 0 };
        let details = SigningDetails { time, reason: None, location: None, contact: None };
        let place = SignaturePlace::EmptyField { field: field.into(), field_order: 0 };
        let signed = sign(base, "", &P384::new(), &place, &details).unwrap();
        let signatures = Document::open(signed.clone()).unwrap().signatures();
        assert_eq!((signatures[0].field.as_str(), &signatures[0].outcome), (field, &SignatureOutcome::Intact));
        let (text, numbers) = appended(base, &signed);
        (signed, text, numbers)
    }

    #[test]
    fn signing_an_empty_field_writes_only_it_its_widget_and_that_the_document_is_signed() {
        let catalog = "/AcroForm << /Fields [7 0 R] >>";
        let widget = "/Subtype /Widget /Parent 7 0 R /F 4 /AP << /N 99 0 R /D 99 0 R >>";
        let base = pdf_bytes_with(catalog, &["<< /FT /Sig /T (S) /Kids [8 0 R] >>"], &[widget], 0);
        let (_, text, numbers) = signed_in(&base, "S");
        assert_eq!(numbers, [1, 7, 8, 9, 10, 11], "catalog, field, widget; signature, appearance, font");
        assert!(text.contains("/AcroForm <</Fields [7 0 R]/SigFlags 3>>"), "{text}");
        assert!(text.contains("7 0 obj\n<</FT /Sig/Kids [8 0 R]/T (S)/V 9 0 R>>"), "{text}");
        assert!(text.contains("/AP <</N 10 0 R>>") && !text.contains("99 0 R"), "{text}");

        // Merged with its widget, in a form that says it's signed, with no spot to see.
        let catalog = "/AcroForm << /Fields [7 0 R] /SigFlags 3 >>";
        let hidden = "/Subtype /Widget /FT /Sig /T (S) /F 2 /AP << /N 99 0 R >>";
        let (_, text, numbers) = signed_in(&pdf_bytes_with(catalog, &[], &[hidden], 0), "S");
        assert_eq!(numbers, [7, 8]);
        assert!(text.contains("/AP <</N 99 0 R>>"), "what it looked like stays, hidden: {text}");
        let (_, _, numbers) = signed_in(&pdf_bytes_with(catalog, &["<< /FT /Sig /T (S) >>"], &[] as &[&str], 0), "S");
        assert_eq!(numbers, [7, 8], "a field without a widget");
    }

    #[test]
    fn every_widget_of_a_field_shows_the_signature_upright() {
        let catalog = "/AcroForm << /Fields [7 0 R] /SigFlags 3 >>";
        // The first has no area, and the last doesn't turn with its page.
        let widgets = ["/Rect [0 0 0 0]", "/Rect [10 10 60 210]", "/Rect [100 10 300 60] /F 20"];
        let widgets = widgets.map(|w| format!("/Subtype /Widget /Parent 7 0 R {w}"));
        let base = pdf_bytes_with(catalog, &["<< /FT /Sig /T (S) /Kids [8 0 R 9 0 R 10 0 R] >>"], &widgets, 90);
        let rect = Document::open(base.clone()).unwrap().empty_signature_fields()[0].spot.rect;
        assert_eq!(rect, Some(Rect::new(10.0, 10.0, 210.0, 60.0)), "the first one with a spot to see");
        let (signed, text, numbers) = signed_in(&base, "S");
        assert_eq!(numbers, [7, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(Document::open(signed).unwrap().signatures()[0].rect, rect);
        for turned in ["/BBox [0 0 200 50]/Matrix [0 1 -1 0 50 0]", "/BBox [0 0 200 50]/Matrix [1 0 0 1 0 0]"] {
            assert!(text.contains(turned), "{turned}: {text}");
        }
    }

    #[test]
    fn a_fields_lock_is_copied_into_a_reference_that_locks_the_same_fields() {
        let params = |lock: &str| {
            let field = format!("<< /FT /Sig /T (S) {lock} >>");
            let objects = [&field[..], "[(Name) 9 0 R null /No (P\\(1\\))]", "(By reference)", "/Exclude"];
            let base = pdf_bytes_with("/AcroForm << /Fields [7 0 R] >>", &objects, &[] as &[&str], 0);
            let (_, text, _) = signed_in(&base, "S");
            let (start, end) = ("/Reference [<</Type /SigRef/TransformMethod /FieldMDP/TransformParams <<", ">>");
            let (_, rest) = text.split_once(start)?;
            let (params, rest) = rest.split_once(end).unwrap();
            assert!(rest.starts_with("/Data 1 0 R>>]"), "the catalog: {rest}");
            Some(params.to_string())
        };
        let written = |entries: &str| Some(format!("/Type /TransformParams/Action {entries}/V /1.2"));
        let lock = |entries: &str| params(&format!("/Lock << /Type /SigFieldLock {entries} >>"));
        assert_eq!(lock("/Action /All /Fields [(Name)] /P 1"), written("/All"), "no /Fields, nor /P");
        assert_eq!(lock("/Action /Include /Fields [(Name) (A.B)]"), written("/Include/Fields [(Name) (A.B)]"));
        let by_reference = written("/Exclude/Fields [(Name) (By reference) (P\\(1\\))]");
        assert_eq!(lock("/Action 10 0 R /Fields 8 0 R"), by_reference);
        assert_eq!(lock("/Action /Exclude"), written("/Exclude/Fields []"));
        assert_eq!(lock("/Action /Other"), None);
        assert_eq!(params(""), None);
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
            sign(base, "owner", &P384::new(), &SignaturePlace::Invisible { page: 0 }, &details)
        };
        for level in ["1", "2"] {
            assert_eq!(signed(&certified(level)), Err(CantSign::Certified.into()), "{level}");
        }
        let signed = signed(&certified("3")).unwrap();
        let signatures = Document::open_with_password(signed, "owner").unwrap().signatures();
        assert_eq!(signatures.last().unwrap().outcome, SignatureOutcome::Intact);
    }
}
