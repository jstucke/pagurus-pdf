//! A document's signatures and document timestamps ([`Signature`]; see "Signatures" in the
//! glossary), each checked: whether the bytes it signed are unchanged and its signature matches
//! its certificate's key (intact), or not (broken), or why that can't be checked, and whether
//! the document was changed after it; and whether the reader's trusted certificates verify who
//! signed (`trust.rs`, ADR 0011).
//!
//! Signatures are the values of signature fields (`/FT /Sig`, the field's own or inherited);
//! usage rights (`/Perms /UR3`) count only if a field names them too. Fields not signed yet are
//! no signatures, and read on their own ([`EmptySignatureField`]). The CMS check is in `check.rs`
//! (ADR 0009).

mod check;
#[cfg(test)]
pub(crate) mod test_signing;
mod trust;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::SystemTime;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString};
use hayro::hayro_syntax::xref::XRef;
use hayro::kurbo::Rect;

use crate::LocalTime;
use crate::comments::HIDDEN;
use crate::links::{Quad, annot_rect, page_transform};
use crate::objects::dicts;
use crate::pdf_date::parse_moment;
use crate::text_string::{one_line, text_string};

use check::Content;
pub(crate) use check::{DigestAlg, certificate_details, signer_name};
pub use trust::{
    CertificateFault, CertificateFileError, NotVerifiedReason, StoreMark, TrustedCertificate, TrustedKind,
    TrustedThrough, Verification,
};

/// How deep a form's field tree may go: real ones have a few levels.
const MAX_DEPTH: usize = 32;

/// One signature or document timestamp, checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub kind: SignatureKind,
    /// Is it the signature that certifies the document (the one `/Perms /DocMDP` names)?
    pub certifying: bool,
    pub outcome: SignatureOutcome,
    /// Was the document changed after it: does anything but white space follow the bytes it
    /// signed?
    pub changed_after: bool,
    /// Who signed, as the certificate names them (its common name, else its organization), else
    /// as the signature dictionary does (`/Name`), which a verified signer's never is; for a
    /// document timestamp its service.
    pub signer: Option<String>,
    /// Is the signer who their certificate says? None for a signature that isn't intact, and for
    /// document timestamps: their services aren't verified yet.
    pub verification: Option<Verification>,
    /// The signer's certificate, if they aren't verified and the reader's trusting it, as a signer's,
    /// would change that.
    pub to_trust: Option<TrustedCertificate>,
    /// When it was signed, and whose clock says so.
    pub time: Option<SigningTime>,
    /// The reason, location and contact the signer entered (`/Reason`, `/Location`,
    /// `/ContactInfo`).
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
    /// The signer's certificate, as it describes itself; None if the signature carries none we
    /// could read.
    pub certificate: Option<SignerCertificate>,
    pub format: SignatureFormat,
    /// The signature field's full name (its own and its parents' `/T`, joined by dots).
    pub field: String,
    /// Its field's place among the document's signed signature fields, in the field tree's
    /// order: with the name, it tells fields of the same name (or none) apart.
    pub field_order: usize,
    /// The page its widget is on, if it's on one.
    pub page: Option<usize>,
    /// Its widget's spot on that page, in page points (as for links); None if it has none to
    /// show: zero-sized, hidden, or on no page.
    pub rect: Option<Rect>,
}

/// Where a signature field's widget (the first with a spot to see) is, read without checking its
/// signature: for finding a
/// signature's spot in a document edited since it was checked, by its field's name (and, among
/// fields of the same name, their order).
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureSpot {
    /// The field's full name and its place among the fields of its kind, signed or empty, as
    /// [`Signature::field`] and [`Signature::field_order`].
    pub field: String,
    pub field_order: usize,
    /// As [`Signature::page`] and [`Signature::rect`].
    pub page: Option<usize>,
    pub rect: Option<Rect>,
    /// Its widget's place in that page's annotation order, as [`crate::Link::order`]: its index
    /// in the page's `/Annots`. None if the page doesn't list it.
    pub order: Option<usize>,
}

/// A signature field nobody has signed in yet, which [`crate::sign`] can sign in
/// ([`crate::SignaturePlace::EmptyField`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EmptySignatureField {
    /// Its name and where its widget is; [`SignatureSpot::field_order`] is its place among the
    /// document's empty signature fields, which a compacted rewrite keeps.
    pub spot: SignatureSpot,
    /// Does signing in it lock fields of the form (`/Lock`)?
    pub has_lock: bool,
}

/// What signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureKind {
    /// A person's (or an organization's) signature.
    Signature,
    /// A timestamp service's signature, proving the document existed as it was then.
    DocumentTimestamp,
}

/// What checking a signature found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureOutcome {
    /// The bytes it signed are unchanged and its signature matches its certificate's key.
    Intact,
    /// The bytes it signed were changed, or its signature doesn't match.
    Broken { reason: BrokenReason },
    /// It couldn't be checked.
    CantCheck { reason: CantCheckReason },
}

/// Why a signature is broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrokenReason {
    /// The digest of the bytes it signed isn't the one signed.
    Changed,
    /// Its signature doesn't match its certificate's key.
    SignatureMismatch,
    /// Its byte range isn't exactly its whole revision but its signature (`/Contents`).
    ByteRange,
}

impl fmt::Display for BrokenReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BrokenReason::Changed | BrokenReason::SignatureMismatch => "Changed or damaged since signing",
            BrokenReason::ByteRange => "The signature doesn't cover its whole revision",
        })
    }
}

/// Why a signature can't be checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CantCheckReason {
    /// Its `/SubFilter` names a format we don't check (or it names none).
    UnsupportedFormat(String),
    /// It uses a digest, key or signature algorithm we don't check (its OID or name).
    UnsupportedAlgorithm(String),
    /// Its signature data (CMS) can't be read.
    Malformed,
    /// It doesn't carry its signer's certificate.
    NoSignerCertificate,
    /// It has more than one signer, or none.
    NotOneSigner,
}

impl fmt::Display for CantCheckReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CantCheckReason::UnsupportedFormat(s) if s.is_empty() => f.write_str("It names no signature format"),
            CantCheckReason::UnsupportedFormat(s) => write!(f, "Its format ({s}) isn't supported"),
            CantCheckReason::UnsupportedAlgorithm(s) => write!(f, "Its algorithm ({s}) isn't supported"),
            CantCheckReason::Malformed => f.write_str("Its signature data is damaged"),
            CantCheckReason::NoSignerCertificate => f.write_str("It doesn't carry its signer's certificate"),
            CantCheckReason::NotOneSigner => f.write_str("It doesn't have exactly one signer"),
        }
    }
}

/// When a signature was signed, by whose clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SigningTime {
    pub at: LocalTime,
    pub source: TimeSource,
}

/// Whose clock a signing time is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeSource {
    /// The signer's computer's: a signature's `signingTime` attribute or `/M`, which prove
    /// nothing.
    SignerComputer,
    /// A timestamp service's: a document timestamp's `genTime`.
    TimestampService,
}

/// A signer's certificate, as it describes itself ([`Signature::verification`] says whether to
/// believe it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignerCertificate {
    /// Its subject and issuer as distinguished names (RFC 4514: `CN=…,O=…`).
    pub subject: String,
    pub issuer: String,
    pub valid_from: SystemTime,
    pub valid_to: SystemTime,
    /// Its serial number in hexadecimal.
    pub serial_number: String,
}

/// How a signature is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureFormat {
    /// Its `/SubFilter` (`adbe.pkcs7.detached`…); empty if it names none.
    pub sub_filter: String,
    /// Its digest algorithm (`SHA-256`), if known.
    pub digest: Option<&'static str>,
    /// Its key's algorithm and size (`RSA 2048`, `RSA-PSS 2048`, `ECDSA P-256`), if known.
    pub key: Option<String>,
}

/// The signatures and document timestamps of `pdf`, whose file is `bytes`, checked, oldest
/// first (by where the bytes they signed end; ones whose byte range can't say, last), their
/// signers verified by the `trusted` certificates.
pub(crate) fn read(pdf: &Pdf, bytes: &[u8], trusted: &[TrustedCertificate]) -> Vec<Signature> {
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return Vec::new() };
    let certifying = catalog.get::<Dict<'_>>(b"Perms").and_then(|p| p.get_ref(b"DocMDP")).map(ObjectIdentifier::from);
    let found = signed_fields(&catalog, xref);
    let pages = Pages::of(pdf);
    let mut checked: HashMap<ObjectIdentifier, (Option<usize>, Signature)> = HashMap::new();
    let mut signatures: Vec<(Option<usize>, Signature)> = found
        .iter()
        .enumerate()
        .map(|(order, f)| {
            // Checked once, however many fields have it as their value.
            if let Some((end, same)) = f.value_id.and_then(|id| checked.get(&id)) {
                let Place { page, rect, .. } = Place::shown(pages.places(&f.widgets));
                return (*end, Signature { field: f.name.clone(), field_order: order, page, rect, ..same.clone() });
            }
            let range = ByteRange::read(&f.value, bytes);
            let end = ByteRange::end_of(&range);
            let signature = signature(f, order, range, bytes, certifying, &pages, trusted);
            checked.extend(f.value_id.map(|id| (id, (end, signature.clone()))));
            (end, signature)
        })
        .collect();
    signatures.sort_by_key(|(end, _)| end.unwrap_or(usize::MAX));
    signatures.into_iter().map(|(_, s)| s).collect()
}

/// Where the signed signature fields of `pdf` are, in the field tree's order, without checking
/// their signatures.
pub(crate) fn spots(pdf: &Pdf) -> Vec<SignatureSpot> {
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return Vec::new() };
    let pages = Pages::of(pdf);
    signed_fields(&catalog, xref)
        .iter()
        .enumerate()
        .map(|(field_order, f)| Place::shown(pages.places(&f.widgets)).spot_of(&f.name, field_order))
        .collect()
}

/// The empty signature fields of `pdf`, in the field tree's order.
pub(crate) fn empty_signature_fields(pdf: &Pdf) -> Vec<EmptySignatureField> {
    let spot = |(order, (f, places)): (usize, (EmptyField<'_>, Vec<Place>))| EmptySignatureField {
        spot: Place::shown(places).spot_of(&f.name, order),
        has_lock: f.lock().is_some(),
    };
    empty_fields(pdf).into_iter().enumerate().map(spot).collect()
}

/// The empty signature fields of `pdf`, each with where its widgets are, in the field tree's
/// order.
pub(crate) fn empty_fields(pdf: &Pdf) -> Vec<(EmptyField<'_>, Vec<Place>)> {
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else { return Vec::new() };
    let pages = Pages::of(pdf);
    let empty = signature_fields(&catalog, xref).empty;
    empty
        .into_iter()
        .map(|f| {
            let places = pages.places(&f.widgets);
            (f, places)
        })
        .collect()
}

/// The signed signature fields of the document with catalog `catalog`, in the field tree's
/// order: fields of type `/Sig` (their own or inherited) whose value is a dictionary.
pub(crate) fn signed_fields<'a>(catalog: &Dict<'a>, xref: &'a XRef) -> Vec<SignedField<'a>> {
    signature_fields(catalog, xref).signed
}

/// The signature fields of the document with catalog `catalog`.
fn signature_fields<'a>(catalog: &Dict<'a>, xref: &'a XRef) -> SignatureFields<'a> {
    let mut found = SignatureFields::default();
    if let Some(fields) = catalog.get::<Dict<'_>>(b"AcroForm").and_then(|f| f.get::<Array<'_>>(b"Fields")) {
        collect(&fields, xref, &Parent::default(), 0, &mut HashSet::new(), &mut found);
    }
    found
}

/// A document's signature fields, each kind in the field tree's order.
#[derive(Default)]
struct SignatureFields<'a> {
    signed: Vec<SignedField<'a>>,
    empty: Vec<EmptyField<'a>>,
}

/// A widget annotation, with its object id if it's an object.
type Widget<'a> = (Option<ObjectIdentifier>, Dict<'a>);

/// A signed signature field, as [`signed_fields`] finds it.
pub(crate) struct SignedField<'a> {
    /// Its full name.
    name: String,
    /// Its value, the signature dictionary, and that one's object id if it's an object.
    value: Dict<'a>,
    value_id: Option<ObjectIdentifier>,
    /// Its widgets: itself if it is one, else its kids that are (one, usually).
    widgets: Vec<Widget<'a>>,
}

/// An empty signature field, as [`empty_fields`] finds it. It and its widgets are objects, as
/// the standard asks for: an update couldn't change them otherwise.
pub(crate) struct EmptyField<'a> {
    /// Its full name.
    pub(crate) name: String,
    /// Itself, and its object id.
    pub(crate) id: ObjectIdentifier,
    pub(crate) dict: Dict<'a>,
    /// Its widgets, as [`SignedField::widgets`].
    pub(crate) widgets: Vec<Widget<'a>>,
}

impl<'a> EmptyField<'a> {
    /// What signing in it locks, if anything: its `/Lock` (ISO 32000-1, Table 233) and that one's
    /// `/Action`, if it's one the standard has.
    pub(crate) fn lock(&self) -> Option<(Dict<'a>, Name<'a>)> {
        let lock = self.dict.get::<Dict<'a>>(b"Lock")?;
        let action = lock.get::<Name<'a>>(b"Action")?;
        matches!(action.as_ref(), b"All" | b"Include" | b"Exclude").then_some((lock, action))
    }
}

/// What a field inherits from its parent.
#[derive(Default)]
struct Parent {
    /// Its full name.
    name: String,
    /// Is it a signature field (`/FT /Sig`)?
    sig: bool,
}

/// Adds the signature fields among `fields` (and under them, `depth` levels down) to
/// `found`, in the tree's order; `seen` holds the fields and lists of kids already looked at, so a
/// tree that loops ends.
fn collect<'a>(
    fields: &Array<'a>,
    xref: &'a XRef,
    parent: &Parent,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
    found: &mut SignatureFields<'a>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for (id, f) in dicts(fields.clone(), xref) {
        if id.is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let name = full_name(&f, &parent.name);
        let sig = f.get::<Name<'_>>(b"FT").map_or(parent.sig, |t| t.as_ref() == b"Sig");
        let kids = kids(&f, seen);
        let widgets = || match is_widget(&f) {
            true => vec![(id, f.clone())],
            false => kids.iter().flat_map(|k| dicts(k.clone(), xref)).filter(|(_, k)| is_widget(k)).collect(),
        };
        if sig && let Some((value_id, value)) = value(&f, xref) {
            found.signed.push(SignedField { name, value, value_id, widgets: widgets() });
            continue;
        }
        // Not a parent of fields, if its kids are only its widgets: those have no names.
        let only_widget = |k: &Dict<'_>| is_widget(k) && own_name(k).is_none() && value(k, xref).is_none();
        if sig && kids.iter().flat_map(|k| dicts(k.clone(), xref)).all(|(_, k)| only_widget(&k)) {
            let widgets = widgets();
            if let Some(id) = id
                && widgets.iter().all(|(id, _)| id.is_some())
            {
                found.empty.push(EmptyField { name, id, dict: f, widgets });
            }
            continue;
        }
        if let Some(kids) = kids {
            collect(&kids, xref, &Parent { name, sig }, depth + 1, seen, found);
        }
    }
}

/// Field `f`'s `/Kids`, unless they're a list of its own that `seen` has already: no two fields
/// have the same kids, and going through them once for each could take forever.
fn kids<'a>(f: &Dict<'a>, seen: &mut HashSet<ObjectIdentifier>) -> Option<Array<'a>> {
    let is_new = f.get_ref(b"Kids").is_none_or(|list| seen.insert(list.into()));
    f.get::<Array<'a>>(b"Kids").filter(|_| is_new)
}

/// Field `f`'s own name (`/T`), if it has one.
fn own_name(f: &Dict<'_>) -> Option<String> {
    f.get::<PdfString<'_>>(b"T").map(|t| text_string(t.as_bytes()))
}

/// The full name of field `f`, whose parent's is `parent`.
fn full_name(f: &Dict<'_>, parent: &str) -> String {
    match own_name(f) {
        None => parent.to_string(),
        Some(t) if parent.is_empty() => t,
        Some(t) => format!("{parent}.{t}"),
    }
}

/// The full names of every field of the document with catalog `catalog`, of any type, and of
/// those that only group others.
pub(crate) fn field_names(catalog: &Dict<'_>, xref: &XRef) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut seen = HashSet::new();
    let fields = catalog.get::<Dict<'_>>(b"AcroForm").and_then(|f| f.get::<Array<'_>>(b"Fields"));
    let mut todo: Vec<(Array<'_>, String, usize)> = fields.into_iter().map(|f| (f, String::new(), 0)).collect();
    while let Some((fields, parent, depth)) = todo.pop() {
        for (id, f) in dicts(fields, xref) {
            if id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let name = full_name(&f, &parent);
            if depth < MAX_DEPTH
                && let Some(kids) = kids(&f, &mut seen)
            {
                todo.push((kids, name.clone(), depth + 1));
            }
            names.insert(name);
        }
    }
    names
}

/// Field `f`'s value, if it's a dictionary, with its object id if it's an object.
fn value<'a>(f: &Dict<'a>, xref: &'a XRef) -> Option<(Option<ObjectIdentifier>, Dict<'a>)> {
    match f.get_raw::<Object<'a>>(b"V")? {
        MaybeRef::Ref(r) => {
            let id = ObjectIdentifier::from(r);
            Some((Some(id), xref.get::<Dict<'a>>(id)?))
        }
        MaybeRef::NotRef(Object::Dict(d)) => Some((None, d)),
        MaybeRef::NotRef(_) => None,
    }
}

/// Is `d` a widget annotation (or a field merged with one)?
fn is_widget(d: &Dict<'_>) -> bool {
    d.get::<Name<'_>>(b"Subtype").is_some_and(|s| s.as_ref() == b"Widget") || d.contains_key(b"Rect")
}

/// The document's pages, to find a widget's.
struct Pages<'a> {
    pdf: &'a Pdf,
    /// Each page's index by its object id.
    by_id: HashMap<ObjectIdentifier, usize>,
    /// The page of each annotation listed in a page's `/Annots` by reference, and its index there.
    by_annot: HashMap<ObjectIdentifier, (usize, usize)>,
}

/// Where a signature field's widget is.
#[derive(Default)]
pub(crate) struct Place {
    /// The page it's on, if any.
    pub(crate) page: Option<usize>,
    /// Its spot there (see [`Pages::spot`]).
    pub(crate) rect: Option<Rect>,
    /// Its index in the page's `/Annots`, if the page lists it.
    order: Option<usize>,
}

impl Place {
    /// Of the places of a field's widgets, the one where the field shows: the first with a spot to
    /// see, else the first; nowhere if it has no widgets.
    fn shown(mut places: Vec<Place>) -> Place {
        let first = places.iter().position(|p| p.rect.is_some()).unwrap_or(0);
        if places.is_empty() { Place::default() } else { places.swap_remove(first) }
    }

    /// The place of the widget of field `field`, the `field_order`th of its kind.
    fn spot_of(&self, field: &str, field_order: usize) -> SignatureSpot {
        let &Place { page, rect, order } = self;
        SignatureSpot { field: field.to_string(), field_order, page, rect, order }
    }
}

impl<'a> Pages<'a> {
    fn of(pdf: &'a Pdf) -> Pages<'a> {
        let mut by_id = HashMap::new();
        let mut by_annot = HashMap::new();
        for (i, page) in pdf.pages().iter().enumerate() {
            if let Some(id) = page.raw().obj_id() {
                by_id.insert(id, i);
            }
            let annots = page.raw().get::<Array<'_>>(b"Annots");
            for (order, a) in annots.into_iter().flat_map(|a| a.raw_iter()).enumerate() {
                if let MaybeRef::Ref(r) = a {
                    by_annot.entry(ObjectIdentifier::from(r)).or_insert((i, order));
                }
            }
        }
        Pages { pdf, by_id, by_annot }
    }

    /// The page widget `w` (with object id `id`) is on: the one whose `/Annots` lists it, with
    /// its index there, else the one its `/P` names.
    fn of_widget(&self, id: Option<ObjectIdentifier>, w: &Dict<'_>) -> Option<(usize, Option<usize>)> {
        let listed = id.and_then(|id| self.by_annot.get(&id)).map(|&(page, order)| (page, Some(order)));
        listed.or_else(|| w.get_ref(b"P").and_then(|p| self.by_id.get(&ObjectIdentifier::from(p))).map(|&p| (p, None)))
    }

    /// Where a field's widgets are, each.
    fn places(&self, widgets: &[Widget<'_>]) -> Vec<Place> {
        let place = |(id, w): &Widget<'_>| match self.of_widget(*id, w) {
            Some((page, order)) => Place { page: Some(page), rect: self.spot(page, w), order },
            None => Place::default(),
        };
        widgets.iter().map(place).collect()
    }

    /// Widget `w`'s spot on page `index` in page points; None if it has no area or is hidden.
    fn spot(&self, index: usize, w: &Dict<'_>) -> Option<Rect> {
        if w.get::<i64>(b"F").is_some_and(|f| f & HIDDEN != 0) {
            return None;
        }
        let rect = annot_rect(w)?;
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return None;
        }
        let page = self.pdf.pages().get(index)?;
        Some(Quad::from_rect(rect).transformed(page_transform(page)).bounds())
    }
}

/// A signature's `/ByteRange`, checked: the two parts of the file it signs, and the gap
/// between them, its `/Contents`.
struct ByteRange {
    /// Where the gap starts and ends: its `<` and the byte after its `>`.
    gap: (usize, usize),
    /// Where the second part ends.
    end: usize,
}

impl ByteRange {
    /// Where the bytes a `/ByteRange` read by [`ByteRange::read`] signs end, if it says.
    fn end_of(range: &Result<ByteRange, Option<usize>>) -> Option<usize> {
        match range {
            Ok(r) => Some(r.end),
            Err(end) => *end,
        }
    }

    /// The byte range of signature dictionary `sig` in `bytes`, if it's exactly four integers,
    /// starting at 0, whose gap is exactly the dictionary's own `/Contents` hex string with its
    /// `<` and `>`, and which covers the rest of the dictionary and goes on to an end-of-file
    /// marker within the file: its whole revision. Else the end it gives, if it gives one within
    /// the file.
    fn read(sig: &Dict<'_>, bytes: &[u8]) -> Result<ByteRange, Option<usize>> {
        let numbers: Vec<_> = sig.get::<Array<'_>>(b"ByteRange").map(|a| a.raw_iter().collect()).unwrap_or_default();
        let ints: Option<Vec<usize>> = numbers
            .iter()
            .map(|n| match n {
                MaybeRef::NotRef(Object::Number(n)) if n.as_f64().fract() == 0.0 => usize::try_from(n.as_i64()).ok(),
                _ => None,
            })
            .collect();
        let Some([start, len1, start2, len2]) = ints.and_then(|i| <[usize; 4]>::try_from(i).ok()) else {
            return Err(None);
        };
        let end = start2.checked_add(len2).filter(|&e| e <= bytes.len()).ok_or(None)?;
        if start != 0 || start2 < len1 {
            return Err(Some(end));
        }
        let gap = (len1, start2);
        let Some(dict) = span_in(sig, bytes) else { return Err(Some(end)) };
        let contents = contents_span(&bytes[dict.0..dict.1]).map(|(from, to)| (dict.0 + from, dict.0 + to));
        if contents != Some(gap) || end < dict.1 || !ends_revision(&bytes[..end]) {
            return Err(Some(end));
        }
        Ok(ByteRange { gap, end })
    }

    /// The two parts of `bytes` it signs.
    fn signed<'b>(&self, bytes: &'b [u8]) -> [&'b [u8]; 2] {
        [&bytes[..self.gap.0], &bytes[self.gap.1..self.end]]
    }

    /// The `/Contents` it leaves out, decoded.
    fn contents(&self, bytes: &[u8]) -> Vec<u8> {
        hex_decode(&bytes[self.gap.0..self.gap.1])
    }
}

/// The hex string `<…>` `hex`, decoded (white space skipped, a missing last digit 0).
fn hex_decode(hex: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = hex.iter().filter_map(|&b| char::from(b).to_digit(16).map(|d| d as u8)).collect();
    digits.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)).collect()
}

/// Signature dictionary `sig`'s `/Contents` as the file has it: unlike hayro's, never decrypted
/// (signatures' never are encrypted). Hayro's if the dictionary isn't in the file's bytes.
fn raw_contents(sig: &Dict<'_>, bytes: &[u8]) -> Option<Vec<u8>> {
    match span_in(sig, bytes) {
        Some((from, to)) => {
            let (c_from, c_to) = contents_span(&bytes[from..to])?;
            Some(hex_decode(&bytes[from + c_from..from + c_to]))
        }
        None => sig.get::<PdfString<'_>>(b"Contents").map(|c| c.as_bytes().to_vec()),
    }
}

/// Where dictionary `dict`'s bytes are in `bytes`, from its `<<` to after its `>>`; None if they
/// aren't the file's (a dictionary from a compressed object stream).
fn span_in(dict: &Dict<'_>, bytes: &[u8]) -> Option<(usize, usize)> {
    let data = dict.data();
    let from = (data.as_ptr() as usize).checked_sub(bytes.as_ptr() as usize)?;
    let to = from.checked_add(data.len()).filter(|&to| to <= bytes.len())?;
    Some((from, to))
}

/// Do `bytes` end with an end-of-file marker (`%%EOF`, maybe followed by white space)?
fn ends_revision(bytes: &[u8]) -> bool {
    let end = bytes.iter().rposition(|&b| !is_white(b)).map_or(0, |i| i + 1);
    bytes[..end].ends_with(b"%%EOF")
}

/// Where the value of dictionary `dict`'s `/Contents` entry is in its bytes, `<` to after `>`:
/// the dictionary's own entry (not one inside a string, a comment or a dictionary within it),
/// if it has exactly one and it's a hex string of hex digits and white space.
fn contents_span(dict: &[u8]) -> Option<(usize, usize)> {
    let delimiter = |b: u8| is_white(b) || b"()<>[]{}/%".contains(&b);
    if !dict.starts_with(b"<<") {
        return None;
    }
    let (mut i, mut depth) = (2, 1);
    // At the top level: is the next token a key? The key of the value being read, if `/Contents`.
    let (mut expect_key, mut in_contents) = (true, false);
    let mut found: Vec<Option<(usize, usize)>> = Vec::new();
    // A value at the top level was read: recorded if it's `/Contents`'s.
    let mut value = |span: Option<(usize, usize)>, expect_key: &mut bool, in_contents: &mut bool| {
        if *in_contents {
            found.push(span);
        }
        (*expect_key, *in_contents) = (true, false);
    };
    while i < dict.len() {
        let b = dict[i];
        let top = depth == 1;
        match b {
            _ if is_white(b) => i += 1,
            b'%' => i += dict[i..].iter().position(|&b| b == b'\r' || b == b'\n').unwrap_or(dict.len() - i),
            b'(' => {
                // A literal string: balanced parentheses, backslash escapes.
                let (mut nesting, mut j) = (0usize, i);
                while j < dict.len() {
                    match dict[j] {
                        b'\\' => j += 1,
                        b'(' => nesting += 1,
                        b')' => {
                            nesting -= 1;
                            if nesting == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if top {
                    if expect_key {
                        return None;
                    }
                    value(None, &mut expect_key, &mut in_contents);
                }
                i = j + 1;
            }
            b'<' if dict.get(i + 1) == Some(&b'<') => {
                if top {
                    if expect_key {
                        return None;
                    }
                    value(None, &mut expect_key, &mut in_contents);
                }
                depth += 1;
                i += 2;
            }
            b'<' => {
                let to = i + dict[i..].iter().position(|&b| b == b'>')? + 1;
                let hex = dict[i + 1..to - 1].iter().all(|&b| b.is_ascii_hexdigit() || is_white(b));
                if top {
                    if expect_key {
                        return None;
                    }
                    value(hex.then_some((i, to)), &mut expect_key, &mut in_contents);
                }
                i = to;
            }
            b'>' if dict.get(i + 1) == Some(&b'>') => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    break;
                }
            }
            b'[' => {
                if top {
                    if expect_key {
                        return None;
                    }
                    value(None, &mut expect_key, &mut in_contents);
                }
                depth += 1;
                i += 1;
            }
            b']' => {
                depth -= 1;
                i += 1;
            }
            b'/' => {
                let len = dict[i + 1..].iter().position(|&b| delimiter(b)).unwrap_or(dict.len() - i - 1);
                if top {
                    if expect_key {
                        (expect_key, in_contents) = (false, name(&dict[i + 1..i + 1 + len]) == b"Contents");
                    } else {
                        value(None, &mut expect_key, &mut in_contents);
                    }
                }
                i += 1 + len;
            }
            _ => {
                // A number or keyword; one where a key should be is the rest of a reference.
                let len = dict[i..].iter().position(|&b| delimiter(b)).unwrap_or(dict.len() - i).max(1);
                if top && !expect_key {
                    value(None, &mut expect_key, &mut in_contents);
                }
                i += len;
            }
        }
    }
    match found[..] {
        [Some(span)] if depth == 0 => Some(span),
        _ => None,
    }
}

/// Name `raw` (without its `/`) with its `#xx` escapes decoded.
fn name(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = raw.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (raw[i], hex) {
            (b'#', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

/// Do only white space and line ends follow `end` in `bytes`?
fn nothing_after(bytes: &[u8], end: usize) -> bool {
    bytes[end.min(bytes.len())..].iter().all(|&b| is_white(b))
}

/// Is `b` white space in a PDF (line ends included)?
fn is_white(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

/// Field `f`'s signature, checked; the field is at `field_order` in the field tree's order.
fn signature(
    f: &SignedField<'_>,
    field_order: usize,
    range: Result<ByteRange, Option<usize>>,
    bytes: &[u8],
    certifying: Option<ObjectIdentifier>,
    pages: &Pages<'_>,
    trusted: &[TrustedCertificate],
) -> Signature {
    let sig = &f.value;
    let sub_filter = sig.get::<Name<'_>>(b"SubFilter").map(|n| String::from_utf8_lossy(n.as_ref()).into_owned());
    let sub_filter = sub_filter.unwrap_or_default();
    let is_timestamp =
        sub_filter == "ETSI.RFC3161" || sig.get::<Name<'_>>(b"Type").is_some_and(|t| t.as_ref() == b"DocTimeStamp");
    let content = match sub_filter.as_str() {
        "ETSI.RFC3161" => Some(Content::Timestamp),
        // A document timestamp is a timestamp token, nothing else.
        _ if is_timestamp => None,
        "adbe.pkcs7.detached" | "ETSI.CAdES.detached" => Some(Content::Detached),
        "adbe.pkcs7.sha1" => Some(Content::Sha1Digest),
        _ => None,
    };
    let end = ByteRange::end_of(&range);
    let checked = match (&range, content) {
        (Ok(r), Some(content)) => Some(check::check(&r.contents(bytes), Some(r.signed(bytes)), content)),
        // Not checked, but what its CMS says is still worth showing.
        (Err(_), Some(content)) => raw_contents(sig, bytes).map(|c| check::check(&c, None, content)),
        (_, None) => None,
    };
    let outcome = match (&range, content, &checked) {
        (Err(_), _, _) => SignatureOutcome::Broken { reason: BrokenReason::ByteRange },
        (_, None, _) => SignatureOutcome::CantCheck { reason: CantCheckReason::UnsupportedFormat(sub_filter.clone()) },
        (_, _, Some(c)) => c.outcome.clone(),
        (_, _, None) => unreachable!("a byte range and a format are checked"),
    };
    // Only what's in the dictionary itself, which the signature signs: an object of its own could
    // be replaced later, and with `/M` the time the signer's certificate must be valid at.
    let text = |key: &[u8]| {
        if sig.get_ref(key).is_some() {
            return None;
        }
        let s = one_line(&text_string(sig.get::<PdfString<'_>>(key)?.as_bytes()));
        (!s.is_empty()).then_some(s)
    };
    let time = match checked.as_ref().and_then(|c| c.time) {
        Some(t) => Some(SigningTime {
            at: LocalTime { time: t, utc_offset_minutes: 0 },
            source: if content == Some(Content::Timestamp) {
                TimeSource::TimestampService
            } else {
                TimeSource::SignerComputer
            },
        }),
        None if !is_timestamp => {
            text(b"M").and_then(|m| parse_moment(&m)).map(|at| SigningTime { at, source: TimeSource::SignerComputer })
        }
        None => None,
    };
    let Place { page, rect, .. } = Place::shown(pages.places(&f.widgets));
    let to_verify = checked.as_ref().and_then(|c| c.to_verify.as_ref()).filter(|_| !is_timestamp);
    let signed_at = time.map(|t| t.at.time);
    let verification = to_verify.map(|signed| trust::verify(signed, signed_at, trusted));
    let to_trust = to_verify
        .filter(|_| matches!(verification, Some(Verification::NotVerified { .. })))
        .and_then(|signed| trust::to_trust(signed, signed_at));
    let checked_signer = checked.as_ref().and_then(|c| c.signer.clone());
    // What a verified signer is called is what was verified, not what the dictionary claims.
    let signer = checked_signer.or_else(|| match (&verification, to_verify) {
        (Some(Verification::Verified { .. }), Some(v)) => Some(trust::subject_name(&v.signer().parsed)),
        _ => text(b"Name"),
    });
    Signature {
        kind: if is_timestamp { SignatureKind::DocumentTimestamp } else { SignatureKind::Signature },
        certifying: f.value_id.is_some() && f.value_id == certifying,
        outcome,
        changed_after: end.is_some_and(|end| !nothing_after(bytes, end)),
        signer,
        verification,
        to_trust,
        time,
        reason: text(b"Reason"),
        location: text(b"Location"),
        contact: text(b"ContactInfo"),
        certificate: checked.as_ref().and_then(|c| c.certificate.clone()),
        format: SignatureFormat {
            sub_filter,
            digest: checked.as_ref().and_then(|c| c.digest),
            key: checked.as_ref().and_then(|c| c.key.clone()),
        },
        field: f.name.clone(),
        field_order,
        page,
        rect,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use super::test_signing::{Cms, Digest, SIGNING_TIME, Signer, sign_last, signature_dict};
    use super::*;
    use crate::Document;
    use crate::links::tests::pdf_bytes_with;

    /// Signature field `S1`, a widget on page 1 whose value is object 7.
    pub(super) const FIELD: &str = "/Subtype /Widget /FT /Sig /T (S1) /V 7 0 R /Rect [72 700 200 715]";

    /// A two-page document whose first page has signature field `S1` (a widget at
    /// [72 700 200 715]) signed with signature dictionary 7, `sig`; its bytes before signing.
    pub(super) fn unsigned(sig: &str) -> Vec<u8> {
        pdf_bytes_with("/AcroForm << /Fields [8 0 R] /SigFlags 3 >>", &[sig], &[FIELD], 0).to_vec()
    }

    /// The signatures of `bytes`.
    fn signatures(bytes: Vec<u8>) -> Vec<Signature> {
        Document::open(Arc::new(bytes)).expect("a valid PDF").signatures(&[])
    }

    /// The one signature of a document [`unsigned`] makes with `sig`, signed with `cms`.
    fn signed_with(sig: &str, cms: &Cms) -> Signature {
        let mut bytes = unsigned(sig);
        sign_last(&mut bytes, cms);
        let mut all = signatures(bytes);
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    #[test]
    fn fields_with_the_same_signature_each_show_it_in_their_own_place() {
        let sig = signature_dict("adbe.pkcs7.detached", "");
        let second = "/Subtype /Widget /FT /Sig /T (S2) /V 7 0 R /Rect [72 600 200 615]";
        let form = "/AcroForm << /Fields [8 0 R 9 0 R] /SigFlags 3 >>";
        let mut bytes = pdf_bytes_with(form, &[sig.as_str()], &[FIELD, second], 0).to_vec();
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        let all = signatures(bytes);
        let fields: Vec<_> = all.iter().map(|s| (s.field.as_str(), s.field_order, s.page)).collect();
        assert_eq!(fields, [("S1", 0, Some(0)), ("S2", 1, Some(0))]);
        assert!(all.iter().all(|s| s.outcome == SignatureOutcome::Intact));
        assert_ne!(all[0].rect, all[1].rect);
    }

    #[test]
    fn a_spot_has_its_widgets_place_in_its_pages_annotation_order() {
        // A link first, then the field's widget (object 9): its place is 1.
        let bytes = pdf_bytes_with(
            "/AcroForm << /Fields [9 0 R] /SigFlags 3 >>",
            &[signature_dict("adbe.pkcs7.detached", "").as_str()],
            &["/Dest [{p2} /Fit]", FIELD],
            0,
        );
        let spots = Document::open(bytes).expect("a valid PDF").signature_spots();
        assert_eq!(spots.len(), 1);
        assert_eq!((spots[0].page, spots[0].order), (Some(0), Some(1)));
        assert_eq!(spots[0].rect, Some(Rect::new(72.0, 77.0, 200.0, 92.0)));
    }

    #[test]
    fn an_rsa_signature_over_the_unchanged_document_is_intact_with_its_details() {
        let sig =
            signature_dict("adbe.pkcs7.detached", " /Reason (Agreed) /Location (Bonn) /ContactInfo (ben@example.com)");
        let s = signed_with(&sig, &Cms::new(Signer::Rsa, Digest::Sha256));
        assert_eq!(s.outcome, SignatureOutcome::Intact);
        assert_eq!(s.kind, SignatureKind::Signature);
        assert!(!s.certifying && !s.changed_after);
        assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"));
        let time = SigningTime {
            at: LocalTime { time: UNIX_EPOCH + Duration::from_secs(SIGNING_TIME), utc_offset_minutes: 0 },
            source: TimeSource::SignerComputer,
        };
        assert_eq!(s.time, Some(time));
        assert_eq!(
            (s.reason.as_deref(), s.location.as_deref(), s.contact.as_deref()),
            (Some("Agreed"), Some("Bonn"), Some("ben@example.com"))
        );
        let cert = s.certificate.expect("its certificate");
        assert_eq!(cert.subject, "CN=Test Signer RSA,O=Pagurus PDF tests");
        assert_eq!(cert.issuer, cert.subject, "self-signed");
        assert_eq!(cert.serial_number, "5041475552555301");
        assert!(cert.valid_from < cert.valid_to);
        assert_eq!(
            s.format,
            SignatureFormat {
                sub_filter: "adbe.pkcs7.detached".into(),
                digest: Some("SHA-256"),
                key: Some("RSA 2048".into())
            }
        );
        assert_eq!(s.field, "S1");
        assert_eq!(s.page, Some(0));
        // 792 points tall: [72 700 200 715] spans y 77..92 from the top.
        assert_eq!(s.rect, Some(Rect::new(72.0, 77.0, 200.0, 92.0)));
    }

    /// A detached RSA / SHA-256 signature dictionary.
    fn detached() -> String {
        signature_dict("adbe.pkcs7.detached", "")
    }

    /// A document signed with [`detached`] by the RSA signer, its bytes.
    fn signed_bytes() -> Vec<u8> {
        let mut bytes = unsigned(&detached());
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        bytes
    }

    /// The one signature of `bytes`.
    fn only(bytes: Vec<u8>) -> Signature {
        let mut all = signatures(bytes);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    /// `bytes` with `from` replaced by `to`, once.
    fn replaced(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
        let at = bytes.windows(from.len()).position(|w| w == from).expect("the bytes to replace");
        [&bytes[..at], to, &bytes[at + from.len()..]].concat()
    }

    #[test]
    fn a_byte_changed_in_the_signed_range_breaks_it() {
        let s = only(replaced(&signed_bytes(), b"%PDF-1.7", b"%PDF-1.6"));
        assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::Changed });
        assert_eq!(s.outcome, only(replaced(&signed_bytes(), b"(S1)", b"(S2)")).outcome);
        assert!(!s.changed_after);
    }

    #[test]
    fn a_signature_that_doesnt_match_its_key_is_broken() {
        let mut bytes = unsigned(&detached());
        let cms = Cms::new(Signer::Rsa, Digest::Sha256);
        // The CMS ends with the signature: change its last byte.
        super::test_signing::sign_last_with(&mut bytes, |signed| {
            let mut der = cms.build(signed);
            *der.last_mut().unwrap() ^= 1;
            der
        });
        assert_eq!(only(bytes).outcome, SignatureOutcome::Broken { reason: BrokenReason::SignatureMismatch });
    }

    #[test]
    fn anything_but_white_space_after_the_signed_bytes_is_a_change_after_signing() {
        let mut bytes = signed_bytes();
        bytes.extend_from_slice(b"\r\n \n");
        let s = only(bytes.clone());
        assert_eq!((s.outcome, s.changed_after), (SignatureOutcome::Intact, false));
        bytes.extend_from_slice(b"% an update\n");
        let s = only(bytes);
        assert_eq!((s.outcome, s.changed_after), (SignatureOutcome::Intact, true), "still intact");
    }

    #[test]
    fn every_supported_key_digest_and_format_checks_intact() {
        let cases: Vec<(&str, Cms, &str, &str)> = vec![
            ("adbe.pkcs7.detached", Cms::new(Signer::Ec, Digest::Sha256), "SHA-256", "ECDSA P-256"),
            ("adbe.pkcs7.detached", Cms::new(Signer::Tsa, Digest::Sha384), "SHA-384", "ECDSA P-384"),
            ("adbe.pkcs7.detached", Cms::new(Signer::Ec, Digest::Sha512), "SHA-512", "ECDSA P-256"),
            ("adbe.pkcs7.detached", Cms::new(Signer::Rsa, Digest::Sha1), "SHA-1", "RSA 2048"),
            ("ETSI.CAdES.detached", Cms::new(Signer::Rsa, Digest::Sha384), "SHA-384", "RSA 2048"),
            (
                "ETSI.CAdES.detached",
                Cms { pss: true, ..Cms::new(Signer::Rsa, Digest::Sha512) },
                "SHA-512",
                "RSA-PSS 2048",
            ),
            (
                "adbe.pkcs7.detached",
                Cms { pss: true, ..Cms::new(Signer::Rsa, Digest::Sha256) },
                "SHA-256",
                "RSA-PSS 2048",
            ),
            (
                "adbe.pkcs7.detached",
                Cms { signed_attrs: false, ..Cms::new(Signer::Rsa, Digest::Sha256) },
                "SHA-256",
                "RSA 2048",
            ),
            (
                "adbe.pkcs7.detached",
                Cms { signed_attrs: false, ..Cms::new(Signer::Ec, Digest::Sha256) },
                "SHA-256",
                "ECDSA P-256",
            ),
            (
                "adbe.pkcs7.detached",
                Cms { by_key_id: true, ..Cms::new(Signer::Ec, Digest::Sha256) },
                "SHA-256",
                "ECDSA P-256",
            ),
            (
                "adbe.pkcs7.sha1",
                Cms { content: super::test_signing::Content::Sha1Digest, ..Cms::new(Signer::Rsa, Digest::Sha256) },
                "SHA-256",
                "RSA 2048",
            ),
            (
                "adbe.pkcs7.sha1",
                Cms {
                    content: super::test_signing::Content::Sha1Digest,
                    signed_attrs: false,
                    ..Cms::new(Signer::Rsa, Digest::Sha1)
                },
                "SHA-1",
                "RSA 2048",
            ),
        ];
        for (sub_filter, cms, digest, key) in cases {
            let s = signed_with(&signature_dict(sub_filter, ""), &cms);
            assert_eq!(s.outcome, SignatureOutcome::Intact, "{sub_filter} {cms:?}");
            assert_eq!((s.format.digest, s.format.key.as_deref()), (Some(digest), Some(key)), "{cms:?}");
            let mut bytes = unsigned(&signature_dict(sub_filter, ""));
            sign_last(&mut bytes, &cms);
            let s = only(replaced(&bytes, b"%PDF-1.7", b"%PDF-1.6"));
            assert!(matches!(s.outcome, SignatureOutcome::Broken { .. }), "a change breaks {sub_filter} {cms:?}");
        }
    }

    #[test]
    fn a_document_timestamp_is_its_services_with_the_services_time() {
        let cms = Cms {
            content: super::test_signing::Content::Timestamp,
            time: SIGNING_TIME + 60,
            ..Cms::new(Signer::Tsa, Digest::Sha384)
        };
        let dict = signature_dict("ETSI.RFC3161", "").replace("/Type /Sig", "/Type /DocTimeStamp");
        let s = signed_with(&dict, &cms);
        assert_eq!(s.outcome, SignatureOutcome::Intact);
        assert_eq!(s.kind, SignatureKind::DocumentTimestamp);
        assert_eq!(s.signer.as_deref(), Some("Test Timestamp Service"));
        let at = LocalTime { time: UNIX_EPOCH + Duration::from_secs(SIGNING_TIME + 60), utc_offset_minutes: 0 };
        assert_eq!(s.time, Some(SigningTime { at, source: TimeSource::TimestampService }));
        let mut bytes = unsigned(&dict);
        sign_last(&mut bytes, &cms);
        let s = only(replaced(&bytes, b"%PDF-1.7", b"%PDF-1.6"));
        assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::Changed }, "the stamped digest differs");
    }

    #[test]
    fn a_signature_without_a_signing_time_attribute_takes_the_dictionarys() {
        let cms = Cms { signed_attrs: false, ..Cms::new(Signer::Rsa, Digest::Sha256) };
        let s = signed_with(&signature_dict("adbe.pkcs7.detached", " /M (D:20090716164700+02'00')"), &cms);
        let at = parse_moment("D:20090716164700+02'00'").unwrap();
        assert_eq!(s.time, Some(SigningTime { at, source: TimeSource::SignerComputer }));
    }

    #[test]
    fn a_signature_in_an_unsupported_format_cant_be_checked_and_says_why() {
        let s =
            signed_with(&signature_dict("adbe.x509.rsa_sha1", " /Name (Zoe)"), &Cms::new(Signer::Rsa, Digest::Sha1));
        let reason = CantCheckReason::UnsupportedFormat("adbe.x509.rsa_sha1".into());
        assert_eq!(s.outcome, SignatureOutcome::CantCheck { reason: reason.clone() });
        assert_eq!(reason.to_string(), "Its format (adbe.x509.rsa_sha1) isn't supported");
        assert_eq!(s.signer.as_deref(), Some("Zoe"), "the dictionary's name");
        let s = signed_with(
            &detached().replace("/SubFilter /adbe.pkcs7.detached ", ""),
            &Cms::new(Signer::Rsa, Digest::Sha1),
        );
        assert_eq!(
            s.outcome,
            SignatureOutcome::CantCheck { reason: CantCheckReason::UnsupportedFormat(String::new()) }
        );
    }

    #[test]
    fn a_cms_that_cant_be_checked_says_why() {
        let cant = |reason| SignatureOutcome::CantCheck { reason };
        let s = signed_with(&detached(), &Cms { with_certificate: false, ..Cms::new(Signer::Rsa, Digest::Sha256) });
        assert_eq!(s.outcome, cant(CantCheckReason::NoSignerCertificate));
        let s = signed_with(&detached(), &Cms { two_signers: true, ..Cms::new(Signer::Rsa, Digest::Sha256) });
        assert_eq!(s.outcome, cant(CantCheckReason::NotOneSigner));
        let mut bytes = unsigned(&detached());
        super::test_signing::sign_last_with(&mut bytes, |_| b"not a CMS".to_vec());
        assert_eq!(only(bytes).outcome, cant(CantCheckReason::Malformed));
        // SHA3-256 in place of SHA-256: the same length, so the DER stays whole.
        let mut bytes = unsigned(&detached());
        super::test_signing::sign_last_with(&mut bytes, |signed| {
            let der = Cms::new(Signer::Rsa, Digest::Sha256).build(signed);
            let (sha256, sha3) = ([0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 1], [0x60, 0x86, 0x48, 1, 0x65, 3, 4, 2, 8]);
            let mut der = der;
            while let Some(at) = der.windows(9).position(|w| w == sha256) {
                der[at..at + 9].copy_from_slice(&sha3);
            }
            der
        });
        let s = only(bytes);
        assert_eq!(s.outcome, cant(CantCheckReason::UnsupportedAlgorithm("2.16.840.1.101.3.4.2.8".into())));
        assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"), "the details it could read");
        assert_eq!((s.format.digest, s.format.key.as_deref()), (None, Some("RSA 2048")));
    }

    /// A signed document's bytes with its byte range written as `range` (as wide as the one
    /// written, padded with spaces).
    fn with_range(range: &str) -> Vec<u8> {
        range_rewritten(&signed_bytes(), range)
    }

    /// `bytes` with their byte range written as `range` (as wide as the one written, padded
    /// with spaces).
    fn range_rewritten(bytes: &[u8], range: &str) -> Vec<u8> {
        let at = bytes.windows(12).position(|w| w == b"/ByteRange [").unwrap();
        let end = at + bytes[at..].iter().position(|&b| b == b']').unwrap() + 1;
        let written = format!("/ByteRange {range}");
        assert!(written.len() <= end - at);
        replaced(bytes, &bytes[at..end], format!("{written:<width$}", width = end - at).as_bytes())
    }

    /// The byte range [`signed_bytes`] writes: (where its gap starts, ends, the file's length).
    fn written_range() -> (usize, usize, usize) {
        let bytes = signed_bytes();
        let at = bytes.windows(13).position(|w| w == b"/ByteRange [0").unwrap();
        let nums: Vec<usize> =
            String::from_utf8_lossy(&bytes[at + 13..at + 46]).split_whitespace().map(|n| n.parse().unwrap()).collect();
        (nums[0], nums[1], nums[1] + nums[2])
    }

    #[test]
    fn a_byte_range_that_isnt_exactly_the_revision_but_its_contents_is_broken() {
        let (gap, after, len) = written_range();
        let broken = SignatureOutcome::Broken { reason: BrokenReason::ByteRange };
        let same = format!("[0 {gap:010} {after:010} {:010}]", len - after);
        assert_eq!(only(with_range(&same)).outcome, SignatureOutcome::Intact, "the range as written");
        // Any other range changes the signed bytes too: it's the range that must be found wrong,
        // before the digest is compared.
        for range in [
            format!("[1 {} {after} {}]", gap - 1, len - after),
            format!("[0 {} {after} {}]", gap - 1, len - after),
            format!("[0 {gap} {} {}]", after + 1, len - after - 1),
            format!("[0 {} {} {}]", gap + 1, after - 1, len - after + 1),
            format!("[0 {gap} {after} {}]", len - after + 1),
            format!("[0 {gap} {after}]"),
            format!("[0 {gap} {after} {} 0]", len - after),
            format!("[0 {gap} {after} {}.5]", len - after - 1),
            format!("[0 {gap} {after} -1]"),
            "null".to_string(),
        ] {
            let s = only(with_range(&range));
            assert_eq!(s.outcome, broken, "{range}");
            assert_eq!(s.signer.as_deref(), Some("Test Signer RSA"), "{range}: its CMS still read");
        }
        assert_eq!(BrokenReason::ByteRange.to_string(), "The signature doesn't cover its whole revision");
    }

    #[test]
    fn a_byte_range_whose_gap_is_another_objects_contents_is_broken() {
        // Object 9 holds a /Contents hex string of its own: a gap there isn't the signature's.
        let objects = [detached(), "<< /Contents <ABCD> >>".to_string()];
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        let mut bytes = pdf_bytes_with("/AcroForm << /Fields [9 0 R] >>", &objects, &[FIELD], 0).to_vec();
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        assert_eq!(only(bytes.clone()).outcome, SignatureOutcome::Intact);
        let other = bytes.windows(6).position(|w| w == b"<ABCD>").unwrap();
        let bytes = range_rewritten(&bytes, &format!("[0 {other} {} {}]", other + 6, bytes.len() - other - 6));
        assert_eq!(only(bytes).outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange });
    }

    #[test]
    fn unsigned_fields_and_usage_rights_arent_signatures() {
        let doc = |catalog: &str, objects: &[&str]| {
            Document::open(pdf_bytes_with(catalog, objects, &[] as &[&str], 0)).unwrap().signatures(&[])
        };
        let fields = "/AcroForm << /Fields [7 0 R 8 0 R] >>";
        assert!(doc(fields, &["<< /FT /Sig /T (Empty) >>", "<< /FT /Sig /T (Null) /V null >>"]).is_empty());
        let usage_rights = "<< /Type /Sig /SubFilter /adbe.pkcs7.detached /Reference [<< /TransformMethod /UR3 >>] >>";
        assert!(doc("/Perms << /UR3 7 0 R >>", &[usage_rights]).is_empty());
        let named = doc(
            "/Perms << /UR3 7 0 R >> /AcroForm << /Fields [8 0 R] >>",
            &[usage_rights, "<< /FT /Sig /T (U) /V 7 0 R >>"],
        );
        assert_eq!(named.len(), 1, "a field names them");
        assert_eq!(named[0].outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange });
        assert_eq!((named[0].page, named[0].rect), (None, None), "no widget");
    }

    /// The empty signature fields of a document with catalog entries `catalog`, objects 7, 8...
    /// `objects` and then page 1's annotations `annots`.
    fn empty(catalog: &str, objects: &[&str], annots: &[&str]) -> Vec<EmptySignatureField> {
        Document::open(pdf_bytes_with(catalog, objects, annots, 0)).unwrap().empty_signature_fields()
    }

    /// An empty signature field with these details, on page 1 if `order` (its place there) is given.
    fn empty_field(field: &str, field_order: usize, rect: Option<Rect>, order: Option<usize>) -> EmptySignatureField {
        let spot = SignatureSpot { field: field.into(), field_order, page: order.map(|_| 0), rect, order };
        EmptySignatureField { spot, has_lock: false }
    }

    #[test]
    fn empty_signature_fields_are_found_with_their_spots() {
        let annots = [
            "/Subtype /Widget /FT /Sig /T (Seen) /Rect [72 700 200 715]",
            "/Subtype /Widget /FT /Sig /T (Zero) /Rect [0 0 0 0] /V null",
            "/Subtype /Widget /FT /Sig /T (Hidden) /F 2 /V 99 0 R",
            "/Subtype /Widget /FT /Sig /T (Signed) /V << /Type /Sig >>",
            "/Subtype /Widget /FT /Tx /T (Text)",
            "/Subtype /Widget /FT /Sig /T (Locks) /Lock << /Type /SigFieldLock /Action /All >>",
        ];
        let fields = "/AcroForm << /Fields [8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R 7 0 R] >>";
        let found = empty(fields, &["<< /FT /Sig /T (Nowhere) >>"], &annots);
        let spot = Some(Rect::new(72.0, 77.0, 200.0, 92.0));
        let locks = EmptySignatureField { has_lock: true, ..empty_field("Locks", 3, spot, Some(5)) };
        assert_eq!(
            found,
            [
                empty_field("Seen", 0, spot, Some(0)),
                empty_field("Zero", 1, None, Some(1)),
                empty_field("Hidden", 2, None, Some(2)),
                locks,
                empty_field("Nowhere", 4, None, None),
            ]
        );
    }

    #[test]
    fn a_field_with_widgets_of_its_own_is_told_apart_from_a_parent_of_fields() {
        let widget = "/Subtype /Widget /Parent 7 0 R";
        let of = |parent: &str, annots: &[&str]| {
            let found = empty("/AcroForm << /Fields [7 0 R] >>", &[parent], annots);
            found.into_iter().map(|f| (f.spot.field, f.spot.order)).collect::<Vec<_>>()
        };
        let parent = "<< /FT /Sig /T (Sigs) /Kids [null 8 0 R 9 0 R] >>";
        assert_eq!(of(parent, &[widget, widget]), [("Sigs".to_string(), Some(0))], "one field, not two");
        let named = |name: &str| format!("{widget} /T ({name})");
        let kids = [named("One"), named("Two")];
        let kids: Vec<&str> = kids.iter().map(String::as_str).collect();
        assert_eq!(of(parent, &kids), [("Sigs.One".to_string(), Some(0)), ("Sigs.Two".to_string(), Some(1))]);
        // A kid that says it's a text field, and one that was signed without the field saying so.
        assert_eq!(of(parent, &["/Subtype /Widget /T (Text) /FT /Tx", kids[1]]), [("Sigs.Two".to_string(), Some(1))]);
        assert_eq!(of(parent, &["/Subtype /Widget /V << /Type /Sig >>"]), []);
        assert_eq!(of("<< /FT /Sig /T (Sigs) /V << /Type /Sig >> /Kids [8 0 R] >>", &[widget]), []);
    }

    #[test]
    fn fields_that_share_their_kids_are_gone_through_at_once() {
        // Each level names the next one's array twice, from fields that aren't objects: 2^31 ways.
        let levels: Vec<String> =
            (8..39).map(|next| format!("[<< /T (a) /Kids {next} 0 R >> << /T (b) /Kids {next} 0 R >>]")).collect();
        let levels: Vec<&str> = levels.iter().map(String::as_str).chain(["[40 0 R]"]).collect();
        let field = ["null", "<< /FT /Sig /T (S) >>"];
        let objects: Vec<&str> = levels.into_iter().chain(field).collect();
        let doc = Document::open(pdf_bytes_with("/AcroForm << /Fields 7 0 R >>", &objects, &[] as &[&str], 0)).unwrap();
        let started = std::time::Instant::now();
        let found = doc.empty_signature_fields();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(doc.signatures(&[]).is_empty());
        let xref = doc.pdf.xref();
        let names = field_names(&xref.get::<Dict<'_>>(xref.root_id()).unwrap(), xref);
        assert!(names.contains(&found[0].spot.field));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_rect_past_any_number_is_no_spot() {
        let huge = format!("/Subtype /Widget /FT /Sig /T (S) /Rect [0 0 100 4{}]", "0".repeat(38));
        assert_eq!(empty("/AcroForm << /Fields [7 0 R] >>", &[], &[&huge]), [empty_field("S", 0, None, Some(0))]);
    }

    #[test]
    fn a_lock_without_an_action_the_standard_has_locks_nothing() {
        let has_lock = |lock: &str| {
            let field = format!("<< /FT /Sig /T (S) /Lock << {lock} >> >>");
            empty("/AcroForm << /Fields [7 0 R] >>", &[&field], &[])[0].has_lock
        };
        assert!(has_lock("/Action /All") && has_lock("/Action /Exclude /Fields []"));
        assert!(!has_lock("/Fields [(Name)]") && !has_lock("/Action /Other"));
    }

    #[test]
    fn fields_that_arent_objects_cant_be_signed_so_they_arent_empty_fields() {
        assert_eq!(empty("/AcroForm << /Fields [<< /FT /Sig /T (Inline) >>] >>", &[], &[]), []);
        let inline_widget = "<< /FT /Sig /T (S) /Kids [<< /Subtype /Widget /Rect [0 0 9 9] >>] >>";
        assert_eq!(empty("/AcroForm << /Fields [7 0 R] >>", &[inline_widget], &[]), []);
        assert_eq!(empty("", &[], &[]), [], "no form");
    }

    #[test]
    fn a_signature_field_under_a_parent_is_named_after_both_and_found_on_its_widgets_page() {
        // Field "Sigs" (7) gives its kid "One" (8) the type; "One"'s widget (9) names page 2 by
        // /P only (no page lists it), is hidden, and its signature is 10.
        let objects = [
            "<< /FT /Sig /T (Sigs) /Kids [8 0 R] >>".to_string(),
            "<< /T (One) /Parent 7 0 R /V 10 0 R /Kids [9 0 R] >>".to_string(),
            "<< /Type /Annot /Subtype /Widget /Parent 8 0 R /Rect [10 10 50 30] /F 2 /P 6 0 R >>".to_string(),
            detached(),
        ];
        let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
        let mut bytes = pdf_bytes_with("/AcroForm << /Fields [7 0 R] >>", &objects, &[] as &[&str], 0).to_vec();
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        let s = only(bytes.clone());
        assert_eq!(
            (s.outcome, s.field.as_str(), s.page, s.rect),
            (SignatureOutcome::Intact, "Sigs.One", Some(1), None)
        );
        let shown = replaced(&bytes, b"/F 2 /P", b"/F 4 /P");
        assert_eq!(only(shown).rect, Some(Rect::new(10.0, 762.0, 50.0, 782.0)), "printable, shown");
        let empty = replaced(&bytes, b"/Rect [10 10 50 30]", b"/Rect [10 10 10 30]");
        assert_eq!(only(replaced(&empty, b"/F 2 /P", b"/F 4 /P")).rect, None, "zero-sized");
    }

    #[test]
    fn the_signature_perms_docmdp_names_certifies() {
        let catalog = "/AcroForm << /Fields [8 0 R] >> /Perms << /DocMDP 7 0 R >>";
        let mut bytes = pdf_bytes_with(catalog, &[&detached()], &[FIELD], 0).to_vec();
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        let s = only(bytes);
        assert!(s.certifying && s.outcome == SignatureOutcome::Intact);
    }

    #[test]
    fn a_gap_at_a_contents_in_a_string_a_comment_or_a_dictionary_inside_isnt_the_signatures() {
        let extra = " /Reason (see /Contents <ABCD>) /Prop_Build << /Contents <ABCD> >> % /Contents <ABCD>\n";
        let mut bytes = unsigned(&signature_dict("adbe.pkcs7.detached", extra));
        sign_last(&mut bytes, &Cms::new(Signer::Rsa, Digest::Sha256));
        assert_eq!(only(bytes.clone()).outcome, SignatureOutcome::Intact, "its own /Contents");
        let fakes: Vec<usize> = (0..bytes.len() - 6).filter(|&i| &bytes[i..i + 6] == b"<ABCD>").collect();
        assert_eq!(fakes.len(), 3);
        for at in fakes {
            let range = format!("[0 {at} {} {}]", at + 6, bytes.len() - at - 6);
            let s = only(range_rewritten(&bytes, &range));
            assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange }, "{range}");
        }
        let twice = signature_dict("adbe.pkcs7.detached", " /Contents <00>");
        let s = signed_with(&twice, &Cms::new(Signer::Rsa, Digest::Sha256));
        assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange }, "two /Contents");
    }

    #[test]
    fn a_byte_range_that_stops_short_of_its_revisions_end_is_broken() {
        let (gap, after, _) = written_range();
        let bytes = signed_bytes();
        let endobj = after + bytes[after..].windows(6).position(|w| w == b"endobj").unwrap();
        let eof = bytes.windows(5).rposition(|w| w == b"%%EOF").unwrap();
        for range in [
            format!("[0 {gap} {after} 0]"),
            format!("[0 {gap} {after} {}]", endobj - after),
            format!("[0 {gap} {after} {}]", eof - after),
        ] {
            let s = only(with_range(&range));
            assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange }, "{range}");
        }
    }

    /// A document timestamp by the test service, signed with `cms` (a timestamp token unless
    /// it says otherwise) in sub-filter `sub_filter`.
    fn timestamped(sub_filter: &str, cms: Cms) -> Vec<u8> {
        let dict = signature_dict(sub_filter, "").replace("/Type /Sig", "/Type /DocTimeStamp");
        let mut bytes = unsigned(&dict);
        sign_last(&mut bytes, &cms);
        bytes
    }

    fn token() -> Cms {
        Cms { content: super::test_signing::Content::Timestamp, ..Cms::new(Signer::Tsa, Digest::Sha384) }
    }

    #[test]
    fn a_document_timestamp_is_a_timestamp_token_or_cant_be_checked() {
        let s = only(timestamped("adbe.pkcs7.detached", Cms::new(Signer::Tsa, Digest::Sha384)));
        assert_eq!(s.kind, SignatureKind::DocumentTimestamp);
        let reason = CantCheckReason::UnsupportedFormat("adbe.pkcs7.detached".into());
        assert_eq!(s.outcome, SignatureOutcome::CantCheck { reason });
        assert_eq!(s.time, None, "no service's time: its signer's clock isn't one");
    }

    #[test]
    fn a_timestamp_with_a_broken_byte_range_still_tells_its_services_time() {
        let s = only(range_rewritten(&timestamped("ETSI.RFC3161", token()), "null"));
        assert_eq!(s.outcome, SignatureOutcome::Broken { reason: BrokenReason::ByteRange });
        let at = LocalTime { time: UNIX_EPOCH + Duration::from_secs(SIGNING_TIME), utc_offset_minutes: 0 };
        assert_eq!(s.time, Some(SigningTime { at, source: TimeSource::TimestampService }));
    }

    #[test]
    fn a_timestamp_with_a_fraction_of_a_second_is_read() {
        let s = only(timestamped("ETSI.RFC3161", Cms { fractional_gen_time: true, ..token() }));
        assert_eq!(s.outcome, SignatureOutcome::Intact);
        let at = LocalTime { time: UNIX_EPOCH + Duration::from_secs(SIGNING_TIME), utc_offset_minutes: 0 };
        assert_eq!(s.time, Some(SigningTime { at, source: TimeSource::TimestampService }));
    }

    #[test]
    fn a_cms_in_ber_or_with_an_ocsp_response_or_unsorted_attributes_checks_intact() {
        let mut ber = unsigned(&detached());
        let cms = Cms::new(Signer::Rsa, Digest::Sha256);
        super::test_signing::sign_last_with(&mut ber, |signed| super::test_signing::indefinite(&cms.build(signed), 3));
        assert_eq!(only(ber).outcome, SignatureOutcome::Intact, "indefinite lengths");
        let s = signed_with(&detached(), &Cms { ocsp_in_crls: true, ..Cms::new(Signer::Rsa, Digest::Sha256) });
        assert_eq!(s.outcome, SignatureOutcome::Intact, "an OCSP response in crls");
        // Signed as written: re-sorting them, as DER would, gives other bytes than were signed.
        let s = signed_with(&detached(), &Cms { unsorted_attrs: true, ..Cms::new(Signer::Ec, Digest::Sha256) });
        assert_eq!(s.outcome, SignatureOutcome::Intact, "unsorted signed attributes");
    }

    #[test]
    fn signed_attributes_without_a_content_type_or_an_algorithm_naming_another_digest_cant_be_checked() {
        let malformed = SignatureOutcome::CantCheck { reason: CantCheckReason::Malformed };
        let s = signed_with(&detached(), &Cms { without_content_type: true, ..Cms::new(Signer::Rsa, Digest::Sha256) });
        assert_eq!(s.outcome, malformed);
        // ecdsa-with-SHA384 for a SHA-256 signature.
        let mut bytes = unsigned(&detached());
        super::test_signing::sign_last_with(&mut bytes, |signed| {
            let mut der = Cms::new(Signer::Ec, Digest::Sha256).build(signed);
            let with_sha256 = [0x2A, 0x86, 0x48, 0xCE, 0x3D, 4, 3, 2];
            let at = der.windows(8).rposition(|w| w == with_sha256).unwrap();
            der[at + 7] = 3;
            der
        });
        assert_eq!(only(bytes).outcome, malformed);
    }
}
