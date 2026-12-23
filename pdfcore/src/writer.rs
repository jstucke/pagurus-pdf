//! Our own incremental PDF writer on hayro-syntax (ADR 0003): owned PDF objects ([`Value`],
//! [`Obj`]) that edits build, and [`append`], which writes them after the original bytes as
//! one incremental update.
//!
//! The update holds new objects and new versions of changed ones, then an xref section of the
//! base file's kind: after a traditional xref table, another table and a trailer; after an xref
//! stream, another xref stream. Either points back to the base's last xref with `/Prev`, carries
//! its `/Root` and `/Info`, and writes an `/ID` keeping the base's first element (or minting one
//! from the base bytes) with a fresh deterministic second element hashed from the update's
//! objects. A changed object that lived in a compressed object
//! stream (`/ObjStm`) is written as a plain object, whose entry shadows the old one; the object
//! stream itself stays as it was. Everything not in the update stays byte for byte. New objects
//! that nothing written names aren't written ([`Update::drop_unreferenced`]).
//!
//! [`append`] encrypts the strings and streams of an encrypted base's update as the base's are
//! (see `encrypt`); [`append_plain`] takes one whose objects hold none and so need no
//! encrypting. Its trailer carries the base's `/Encrypt` over, and its `/ID` (which the file key
//! comes from) exactly as it was, or none if it had none; the xref stream, if any, isn't
//! encrypted.
//!
//! [`write_whole`] writes a whole file instead, for a compacted rewrite (see `compact`, ADR 0007).

use std::cell::OnceCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::hash::Hasher as _;

use hayro::hayro_syntax::object::{self, FromBytes, MaybeRef, Object, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

use crate::encrypt::Encryption;
use crate::xref_check;

/// A PDF value, owned, so edits can change it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// A name's bytes, without the slash and with `#xx` escapes resolved.
    Name(Vec<u8>),
    /// A string's bytes, written as a literal string `(...)`.
    String(Vec<u8>),
    /// A byte string written in hex `<...>`, as PDF `/ID` entries are.
    HexString(Vec<u8>),
    Array(Vec<Value>),
    Dict(Dict),
    Ref(ObjectIdentifier),
}

/// A dictionary, keeping its entries in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Dict(Vec<(Vec<u8>, Value)>);

/// An indirect object's content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Obj {
    Value(Value),
    /// A stream: its dictionary (`/Length` is written from the data) and its data, encoded as
    /// the dictionary's `/Filter` says.
    Stream {
        dict: Dict,
        data: Vec<u8>,
    },
}

impl Dict {
    /// Sets `key` to `value`, in its place if it's there, else at the end.
    pub(crate) fn set(&mut self, key: &[u8], value: Value) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key.to_vec(), value)),
        }
    }

    /// Removes `key`, if it's there.
    pub(crate) fn remove(&mut self, key: &[u8]) {
        self.0.retain(|(k, _)| k != key);
    }

    /// Removes every entry whose key isn't one of `keys`.
    pub(crate) fn keep_only(&mut self, keys: &[&[u8]]) {
        self.0.retain(|(k, _)| keys.contains(&k.as_slice()));
    }

    /// The value of `key`, if it's there.
    pub(crate) fn get(&self, key: &[u8]) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Every entry's value.
    pub(crate) fn values(&self) -> impl Iterator<Item = &Value> {
        self.0.iter().map(|(_, v)| v)
    }

    /// Every entry's value, to change in place.
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        self.0.iter_mut().map(|(_, v)| v)
    }

    /// A copy of hayro's dictionary `dict`, with references kept as references.
    pub(crate) fn from_hayro(dict: &object::Dict<'_>) -> Dict {
        // `entries` sorts and drops duplicate keys; the order of a dictionary doesn't matter.
        Dict(dict.entries().map(|(k, v)| (k.as_ref().to_vec(), Value::from_hayro(&v))).collect())
    }
}

impl Value {
    /// A copy of hayro's value `v`, with references kept as references. A stream (which can
    /// only be an indirect object, never inside another value) becomes its dictionary.
    pub(crate) fn from_hayro(v: &MaybeRef<Object<'_>>) -> Value {
        match v {
            MaybeRef::Ref(r) => Value::Ref(ObjectIdentifier::new(r.obj_number, r.gen_number)),
            MaybeRef::NotRef(o) => Value::from_object(o),
        }
    }

    /// A copy of hayro's object `o` (see [`Value::from_hayro`]).
    pub(crate) fn from_object(o: &Object<'_>) -> Value {
        match o {
            Object::Null(_) => Value::Null,
            Object::Boolean(b) => Value::Bool(*b),
            // hayro keeps whether a number was written as an integer; its `Display` shows it.
            Object::Number(n) => n.to_string().parse().map_or(Value::Real(n.as_f64()), Value::Int),
            Object::String(s) => Value::String(s.as_bytes().to_vec()),
            Object::Name(n) => Value::Name(n.as_ref().to_vec()),
            Object::Dict(d) => Value::Dict(Dict::from_hayro(d)),
            Object::Array(a) => Value::Array(a.raw_iter().map(|v| Value::from_hayro(&v)).collect()),
            Object::Stream(s) => Value::Dict(Dict::from_hayro(s.dict())),
        }
    }
}

/// What an update holds: changed objects by their identifier, and new ones.
#[derive(Debug, Default)]
pub(crate) struct Update {
    objects: BTreeMap<ObjectIdentifier, Obj>,
    /// The appearance forms written for text marks (see `mark`), each one's own, which a later
    /// change of its mark's color writes over rather than leaving it unreferenced.
    pub(crate) mark_appearances: BTreeSet<ObjectIdentifier>,
}

impl Update {
    /// Object `id` becomes `obj` (a changed object keeps its identifier).
    pub(crate) fn set(&mut self, id: ObjectIdentifier, obj: Obj) {
        self.objects.insert(id, obj);
    }

    /// Drops the new objects (numbered from `first`) that nothing written names, through other
    /// new ones, and numbers those left from `first` on without gaps: what an edit made and a
    /// later one took away again (a mark added then deleted, with its appearance) isn't written.
    pub(crate) fn drop_unreferenced(&mut self, first: u32) {
        let mut kept: BTreeSet<ObjectIdentifier> = BTreeSet::new();
        let mut todo: Vec<ObjectIdentifier> = self.objects.keys().copied().filter(|id| id.obj_number < first).collect();
        while let Some(id) = todo.pop() {
            let Some(obj) = self.objects.get(&id) else { continue };
            let mut named = Vec::new();
            match obj {
                Obj::Value(v) => refs(v, &mut named),
                Obj::Stream { dict, .. } => dict.0.iter().for_each(|(_, v)| refs(v, &mut named)),
            }
            for r in named {
                if r.obj_number >= first && self.objects.contains_key(&r) && kept.insert(r) {
                    todo.push(r);
                }
            }
        }
        self.objects.retain(|id, _| id.obj_number < first || kept.contains(id));
        self.mark_appearances.retain(|id| kept.contains(id));
        let new: HashMap<ObjectIdentifier, ObjectIdentifier> =
            kept.iter().enumerate().map(|(i, &id)| (id, ObjectIdentifier::new(first + i as u32, 0))).collect();
        if new.iter().all(|(a, b)| a == b) {
            return;
        }
        let objects = std::mem::take(&mut self.objects);
        for (id, mut obj) in objects {
            match &mut obj {
                Obj::Value(v) => renumber(v, &new),
                Obj::Stream { dict, .. } => dict.0.iter_mut().for_each(|(_, v)| renumber(v, &new)),
            }
            self.objects.insert(new.get(&id).copied().unwrap_or(id), obj);
        }
        self.mark_appearances = self.mark_appearances.iter().map(|id| new[id]).collect();
    }

    /// The new version of object `id` the update holds so far, if any.
    pub(crate) fn get(&self, id: ObjectIdentifier) -> Option<&Obj> {
        self.objects.get(&id)
    }
}

/// Adds the objects `v` names, at any depth, to `out`.
pub(crate) fn refs(v: &Value, out: &mut Vec<ObjectIdentifier>) {
    match v {
        &Value::Ref(id) => out.push(id),
        Value::Array(items) => items.iter().for_each(|v| refs(v, out)),
        Value::Dict(d) => d.0.iter().for_each(|(_, v)| refs(v, out)),
        _ => {}
    }
}

/// Renames the objects `v` names, at any depth, as `new` says.
fn renumber(v: &mut Value, new: &HashMap<ObjectIdentifier, ObjectIdentifier>) {
    match v {
        Value::Ref(id) => *id = new.get(id).copied().unwrap_or(*id),
        Value::Array(items) => items.iter_mut().for_each(|v| renumber(v, new)),
        Value::Dict(d) => d.0.iter_mut().for_each(|(_, v)| renumber(v, new)),
        _ => {}
    }
}

/// A new object's identifier: number `next`, which moves on.
pub(crate) fn alloc(next: &mut u32) -> ObjectIdentifier {
    let id = ObjectIdentifier::new(*next, 0);
    *next += 1;
    id
}

/// The new version of object `id` of `xref`'s document: as `update` has it so far, else as the
/// document has it. None if it's no dictionary.
pub(crate) fn current_dict(update: &Update, xref: &XRef, id: ObjectIdentifier) -> Option<Dict> {
    match update.get(id) {
        Some(Obj::Value(Value::Dict(d))) => Some(d.clone()),
        Some(_) => None,
        None => xref.get::<object::Dict<'_>>(id).map(|d| Dict::from_hayro(&d)),
    }
}

/// Why an update can't be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WriteError {
    /// The base file's last xref section or trailer can't be read: it's damaged (hayro may
    /// still open it by rebuilding its xref, but an update can't point back to it). Or the
    /// cross-reference data hides objects or leaves no numbers for new ones
    /// ([`BaseXref::next_object_number`]).
    NoXref,
    /// The base file is encrypted, and the update holds strings or streams but isn't to be
    /// encrypted; or the base isn't encrypted and the update is to be; or an object
    /// can't be encrypted (a stream with a `/Crypt` filter of its own).
    Encrypted,
}

/// The kind of the base file's last xref section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XrefKind {
    Table,
    Stream,
}

/// The base file's last xref section and its trailer, read once ([`BaseXref::read`]) for all
/// that an update or a rewrite takes from them: what the update's xref section carries over, and
/// the encryption and file identifier that an encrypted base's key comes from.
pub(crate) struct BaseXref {
    kind: XrefKind,
    /// Where the base's last xref section starts (the update's `/Prev`).
    offset: usize,
    /// The trailer's `/Size`, which may be too low ([`BaseXref::next_object_number`]).
    size: u32,
    /// [`BaseXref::next_object_number`], worked out when first needed.
    next: OnceCell<Option<u32>>,
    root: ObjectIdentifier,
    info: Option<ObjectIdentifier>,
    /// The base's `/ID` strings: the permanent first element and optional previous second element.
    id: Option<(Vec<u8>, Option<Vec<u8>>)>,
    /// The base's `/Encrypt`, if it's encrypted.
    encrypt: Option<Value>,
    /// The base's `/ID` as written (also a reference, or none), which an encrypted file's key
    /// comes from.
    raw_id: Option<Value>,
}

impl BaseXref {
    /// Reads `base`'s last xref section: where `startxref` says it is, and its trailer (a
    /// table's `trailer` dictionary, or the xref stream's own dictionary).
    pub(crate) fn read(base: &[u8]) -> Result<BaseXref, WriteError> {
        let at = rfind(base, b"startxref").ok_or(WriteError::NoXref)?;
        let digits = skip_ws(base, at + b"startxref".len());
        let end = (digits..base.len()).find(|&i| !base[i].is_ascii_digit()).unwrap_or(base.len());
        let offset: usize =
            std::str::from_utf8(&base[digits..end]).ok().and_then(|s| s.parse().ok()).ok_or(WriteError::NoXref)?;
        if offset >= base.len() {
            return Err(WriteError::NoXref);
        }
        let start = skip_ws(base, offset);
        let (kind, dict_at) = if base[start..].starts_with(b"xref") {
            let trailer = find(&base[start..], b"trailer").ok_or(WriteError::NoXref)? + start;
            (XrefKind::Table, skip_ws(base, trailer + b"trailer".len()))
        } else {
            // `N G obj` and then the stream's dictionary.
            let head = &base[start..base.len().min(start + 64)];
            let obj = find(head, b"obj")
                .filter(|&i| head[..i].iter().all(|b| b.is_ascii_digit() || b.is_ascii_whitespace()))
                .ok_or(WriteError::NoXref)?;
            (XrefKind::Stream, skip_ws(base, start + obj + 3))
        };
        let dict = object::Dict::from_bytes(base.get(dict_at..).unwrap_or_default()).ok_or(WriteError::NoXref)?;
        if kind == XrefKind::Stream && dict.get::<object::Name<'_>>(b"Type").as_deref() != Some(b"XRef".as_slice()) {
            return Err(WriteError::NoXref);
        }
        // `/Encrypt null` is no `/Encrypt`.
        let encrypt = dict
            .get_raw::<Object<'_>>(b"Encrypt")
            .filter(|e| !matches!(e, MaybeRef::NotRef(Object::Null(_))))
            .map(|e| Value::from_hayro(&e));
        // Room for new objects' numbers, whatever it says.
        let size = dict.get::<i64>(b"Size").and_then(|s| i32::try_from(s).ok()?.try_into().ok());
        let size = size.ok_or(WriteError::NoXref)?;
        let id_of = |r: object::ObjRef| ObjectIdentifier::new(r.obj_number, r.gen_number);
        let root = dict.get_ref(b"Root").map(id_of).ok_or(WriteError::NoXref)?;
        let info = dict.get_ref(b"Info").map(id_of);
        let id = dict.get::<object::Array<'_>>(b"ID").and_then(|a| {
            let mut strings = a.iter::<object::String<'_>>();
            let first = strings.next()?.as_bytes().to_vec();
            let second = strings.next().map(|s| s.as_bytes().to_vec());
            Some((first, second))
        });
        let raw_id = dict.get_raw::<Object<'_>>(b"ID").map(|v| Value::from_hayro(&v));
        Ok(BaseXref { kind, offset, size, next: OnceCell::new(), root, info, id, encrypt, raw_id })
    }

    /// Where the section starts.
    pub(crate) fn offset(&self) -> usize {
        self.offset
    }

    /// The trailer's `/Encrypt` (a reference to the encryption dictionary, or the dictionary
    /// itself). None if the base isn't encrypted.
    pub(crate) fn encrypt(&self) -> Option<&Value> {
        self.encrypt.as_ref()
    }

    /// The first element of the trailer's `/ID`, which an encrypted file's key comes from: empty
    /// if it has none (or `null`). None if it can't be read as written: a reference (which hayro
    /// resolves), or no array of strings.
    pub(crate) fn file_id(&self) -> Option<Vec<u8>> {
        match (&self.raw_id, &self.id) {
            (None | Some(Value::Null), _) => Some(Vec::new()),
            (Some(_), id) => id.as_ref().map(|(first, _)| first.clone()),
        }
    }

    /// The trailer's `/Size`: one more than the highest object number, if it's right.
    pub(crate) fn size(&self) -> u32 {
        self.size
    }

    /// The first object number an update can give a new object of `base`, which this was read
    /// from: its `/Size`, or past all objects where that's too low
    /// ([`xref_check::next_object_number`], which says when there's none).
    pub(crate) fn next_object_number(&self, base: &[u8]) -> Result<u32, WriteError> {
        self.next.get_or_init(|| xref_check::next_object_number(base, self)).ok_or(WriteError::NoXref)
    }

    /// The trailer's `/Root` and `/Info`, for [`write_whole`].
    pub(crate) fn root_and_info(&self) -> (ObjectIdentifier, Option<ObjectIdentifier>) {
        (self.root, self.info)
    }
}

/// A file with an update appended, and where the update's objects are.
pub(crate) struct Appended {
    pub(crate) bytes: Vec<u8>,
    /// Where each object of the update starts, by number.
    offsets: Vec<(ObjectIdentifier, usize)>,
}

impl Appended {
    /// Where object `id` of the update starts; None if it isn't in the update.
    pub(crate) fn offset(&self, id: ObjectIdentifier) -> Option<usize> {
        self.offsets.iter().find(|(i, _)| *i == id).map(|&(_, offset)| offset)
    }
}

/// `base`, whose last xref section is `xref`, with `update` appended as one incremental update. If
/// `base` is encrypted, `encryption` says how, and the strings and streams of the update's objects
/// are encrypted likewise; an error if only one of them is.
pub(crate) fn append(
    base: &[u8],
    xref: &BaseXref,
    update: &Update,
    encryption: Option<&Encryption>,
) -> Result<Appended, WriteError> {
    if xref.encrypt.is_some() != encryption.is_some() {
        return Err(WriteError::Encrypted);
    }
    let Some(encryption) = encryption else { return write_update(base, xref, update) };
    let objects = update
        .objects
        .iter()
        .map(|(&id, obj)| Some((id, encryption.seal(id, obj)?)))
        .collect::<Option<_>>()
        .ok_or(WriteError::Encrypted)?;
    write_update(base, xref, &Update { objects, mark_appearances: BTreeSet::new() })
}

/// `base`, whose last xref section is `xref`, with `update` appended as one incremental update,
/// `base` encrypted or not: on an encrypted one, an error if any object of `update` holds a
/// string or is a stream, as those would need encrypting.
pub(crate) fn append_plain(base: &[u8], xref: &BaseXref, update: &Update) -> Result<Vec<u8>, WriteError> {
    let needs_encrypting = update.objects.values().any(|o| match o {
        Obj::Stream { .. } => true,
        Obj::Value(v) => holds_string(v),
    });
    if xref.encrypt.is_some() && needs_encrypting {
        return Err(WriteError::Encrypted);
    }
    Ok(write_update(base, xref, update)?.bytes)
}

/// Does `v` hold a string, at any depth?
fn holds_string(v: &Value) -> bool {
    match v {
        Value::String(_) | Value::HexString(_) => true,
        Value::Array(items) => items.iter().any(holds_string),
        Value::Dict(d) => d.0.iter().any(|(_, v)| holds_string(v)),
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Real(_) | Value::Name(_) | Value::Ref(_) => false,
    }
}

/// `base`, whose last xref section is `xref`, with `update` appended.
fn write_update(base: &[u8], xref: &BaseXref, update: &Update) -> Result<Appended, WriteError> {
    // An xref table needs a subsection; with nothing to write there's no update.
    if update.objects.is_empty() {
        return Ok(Appended { bytes: base.to_vec(), offsets: Vec::new() });
    }
    let mut out = base.to_vec();
    if !matches!(out.last(), Some(b'\n' | b'\r')) {
        out.push(b'\n');
    }
    let update_start = out.len();
    let mut entries: Vec<(ObjectIdentifier, usize)> = Vec::new();
    for (&id, obj) in &update.objects {
        entries.push((id, out.len()));
        write_indirect(&mut out, id, obj);
    }
    let max = entries.iter().map(|(id, _)| id.obj_number + 1).max().unwrap_or(0);
    let xref_at = out.len();
    let file_id = next_id(base, xref, &out[update_start..xref_at]);
    match xref.kind {
        XrefKind::Table => {
            // Whoever adds objects has asked for the number already; an update that only changes
            // some (a print copy's) needs none.
            let size = xref.next_object_number(base).unwrap_or(xref.size).max(max);
            let mut s = String::from("xref\n");
            for run in runs(&entries) {
                writeln!(s, "{} {}", run[0].0.obj_number, run.len()).unwrap();
                for (id, offset) in run {
                    // Each entry 20 bytes, its end of line two.
                    write!(s, "{offset:010} {:05} n\r\n", id.gen_number).unwrap();
                }
            }
            out.extend_from_slice(s.as_bytes());
            out.extend_from_slice(b"trailer\n");
            let mut trailer = trailer_dict(xref, size, &file_id);
            trailer.set(b"Prev", Value::Int(xref.offset as i64));
            write_value(&mut out, &Value::Dict(trailer));
            out.push(b'\n');
        }
        XrefKind::Stream => {
            // The xref stream is an object of its own, the last one.
            let own = ObjectIdentifier::new(xref.next_object_number(base)?.max(max), 0);
            entries.push((own, xref_at));
            let size = own.obj_number + 1;
            let width = field_width(xref_at);
            let mut data = Vec::new();
            let mut index = Vec::new();
            for run in runs(&entries) {
                index.extend([Value::Int(i64::from(run[0].0.obj_number)), Value::Int(run.len() as i64)]);
                for (id, offset) in run {
                    data.push(1);
                    push_field(&mut data, *offset, width);
                    data.extend_from_slice(&(id.gen_number as u16).to_be_bytes());
                }
            }
            let mut dict = Dict::default();
            dict.set(b"Type", Value::Name(b"XRef".to_vec()));
            let mut dict = Dict(dict.0.into_iter().chain(trailer_dict(xref, size, &file_id).0).collect());
            dict.set(b"W", Value::Array(vec![Value::Int(1), Value::Int(width as i64), Value::Int(2)]));
            dict.set(b"Index", Value::Array(index));
            dict.set(b"Prev", Value::Int(xref.offset as i64));
            write_indirect(&mut out, own, &Obj::Stream { dict, data });
        }
    }
    out.extend_from_slice(format!("startxref\n{xref_at}\n%%EOF\n").as_bytes());
    Ok(Appended { bytes: out, offsets: entries })
}

/// A whole file holding `objects`, numbered from 1 in order, after `base`'s header line, with
/// one xref section of the kind of `base`'s last one, `xref`, and a trailer naming `root` and
/// `info` (see `compact`): no `/Prev`, and an `/ID` keeping `base`'s first element (or deriving
/// one as [`append`] does) with a second one hashed from the objects. After an xref table, every
/// object is written as it is, then a table; after an xref stream, the objects that aren't
/// streams are packed into Flate object streams of [`OBJECTS_PER_STREAM`] (numbered after
/// `objects`), and an xref stream ends the file. It isn't encrypted, whether or not `base` is:
/// `objects` are written as they are.
pub(crate) fn write_whole(
    base: &[u8],
    xref: &BaseXref,
    objects: &[Obj],
    root: ObjectIdentifier,
    info: Option<ObjectIdentifier>,
) -> Vec<u8> {
    let mut out = header(base);
    // Bytes above 127 in a comment, so that tools treat the file as binary.
    out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");
    let objects_start = out.len();
    // Each object's entry, by its number (0 the free list's head).
    let mut entries = vec![Entry::Free];
    match xref.kind {
        XrefKind::Table => {
            for (i, obj) in objects.iter().enumerate() {
                entries.push(Entry::At(out.len()));
                write_indirect(&mut out, ObjectIdentifier::new(i as u32 + 1, 0), obj);
            }
        }
        XrefKind::Stream => entries.extend(write_packed(&mut out, objects)),
    }
    let xref_at = out.len();
    let first = first_id(base, xref);
    let mut second =
        hash_id(b"pagurus-pdf:id:whole:0", b"pagurus-pdf:id:whole:1", &[&first, &out[objects_start..xref_at]]);
    if xref.id.as_ref().and_then(|(_, s)| s.as_deref()) == Some(second.as_slice()) {
        second[0] ^= 0xFF;
    }
    let mut trailer = Dict::default();
    if xref.kind == XrefKind::Stream {
        trailer.set(b"Type", Value::Name(b"XRef".to_vec()));
        // The xref stream is an object of its own, the last one.
        entries.push(Entry::At(xref_at));
    }
    let size = entries.len();
    trailer.set(b"Size", Value::Int(size as i64));
    trailer.set(b"Root", Value::Ref(root));
    if let Some(info) = info {
        trailer.set(b"Info", Value::Ref(info));
    }
    trailer.set(b"ID", Value::Array(vec![Value::HexString(first), Value::HexString(second)]));
    match xref.kind {
        XrefKind::Table => {
            let mut s = format!("xref\n0 {size}\n");
            for entry in &entries {
                // Each entry 20 bytes, its end of line two.
                match entry {
                    Entry::Free => s.push_str("0000000000 65535 f\r\n"),
                    Entry::At(offset) => write!(s, "{offset:010} 00000 n\r\n").unwrap(),
                    Entry::Packed { .. } => unreachable!("an xref table's objects aren't packed"),
                }
            }
            out.extend_from_slice(s.as_bytes());
            out.extend_from_slice(b"trailer\n");
            write_value(&mut out, &Value::Dict(trailer));
            out.push(b'\n');
        }
        XrefKind::Stream => {
            // Field 2 is an offset or an object stream's number, whichever needs more bytes.
            let width = field_width(xref_at.max(size));
            let mut data = Vec::with_capacity(entries.len() * (width + 3));
            for entry in &entries {
                let (kind, field2, field3) = match *entry {
                    Entry::Free => (0, 0, 65535),
                    Entry::At(offset) => (1, offset, 0),
                    Entry::Packed { stream, index } => (2, stream as usize, index),
                };
                data.push(kind);
                push_field(&mut data, field2, width);
                data.extend_from_slice(&field3.to_be_bytes());
            }
            trailer.set(b"W", Value::Array(vec![Value::Int(1), Value::Int(width as i64), Value::Int(2)]));
            trailer.set(b"Filter", Value::Name(b"FlateDecode".to_vec()));
            let data = miniz_oxide::deflate::compress_to_vec_zlib(&data, 6);
            write_indirect(&mut out, ObjectIdentifier::new(size as u32 - 1, 0), &Obj::Stream { dict: trailer, data });
        }
    }
    out.extend_from_slice(format!("startxref\n{xref_at}\n%%EOF\n").as_bytes());
    out
}

/// How many bytes an xref stream's field takes to hold numbers up to `max`.
fn field_width(max: usize) -> usize {
    (usize::BITS - max.leading_zeros()).div_ceil(8).max(1) as usize
}

/// Appends `value` to `data` as an xref stream's field of `width` bytes, big-endian.
fn push_field(data: &mut Vec<u8>, value: usize, width: usize) {
    data.extend_from_slice(&value.to_be_bytes()[size_of::<usize>() - width..]);
}

/// How many objects an object stream of [`write_whole`] holds, at most.
const OBJECTS_PER_STREAM: usize = 100;
// An object's index in its object stream is an xref stream's 2-byte field.
const _: () = assert!(OBJECTS_PER_STREAM <= u16::MAX as usize);

/// Where an object of [`write_whole`] is.
#[derive(Clone, Copy)]
enum Entry {
    /// Object 0, the head of the (empty) list of free objects.
    Free,
    /// A plain object, at this offset.
    At(usize),
    /// The `index`th object of object stream number `stream`.
    Packed { stream: u32, index: u16 },
}

/// Writes `objects` (numbered from 1 in order) to `out`: the streams as plain objects, and the
/// others packed into Flate object streams numbered after them. Their entries, by number from 1,
/// and then the object streams'.
fn write_packed(out: &mut Vec<u8>, objects: &[Obj]) -> Vec<Entry> {
    let mut entries = vec![Entry::Free; objects.len()];
    let mut packed = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        match obj {
            Obj::Stream { .. } => {
                entries[i] = Entry::At(out.len());
                write_indirect(out, ObjectIdentifier::new(i as u32 + 1, 0), obj);
            }
            Obj::Value(v) => packed.push((i, v)),
        }
    }
    for (nth, chunk) in packed.chunks(OBJECTS_PER_STREAM).enumerate() {
        let stream = (objects.len() + 1 + nth) as u32;
        // The objects' numbers and offsets, then the objects.
        let mut numbers = String::new();
        let mut body = Vec::new();
        for (index, &(i, v)) in chunk.iter().enumerate() {
            write!(numbers, "{} {} ", i + 1, body.len()).unwrap();
            write_value(&mut body, v);
            body.push(b'\n');
            entries[i] = Entry::Packed { stream, index: index as u16 };
        }
        numbers.push('\n');
        let mut dict = Dict::default();
        dict.set(b"Type", Value::Name(b"ObjStm".to_vec()));
        dict.set(b"N", Value::Int(chunk.len() as i64));
        dict.set(b"First", Value::Int(numbers.len() as i64));
        dict.set(b"Filter", Value::Name(b"FlateDecode".to_vec()));
        let data = miniz_oxide::deflate::compress_to_vec_zlib(&[numbers.as_bytes(), &body].concat(), 6);
        entries.push(Entry::At(out.len()));
        write_indirect(out, ObjectIdentifier::new(stream, 0), &Obj::Stream { dict, data });
    }
    entries
}

/// `base`'s header line, `%PDF-x.y` and an end of line, or `%PDF-1.7` if it has none in its
/// first kilobyte.
fn header(base: &[u8]) -> Vec<u8> {
    let head = &base[..base.len().min(1024)];
    let version = head
        .windows(8)
        .find(|w| w.starts_with(b"%PDF-") && w[5].is_ascii_digit() && w[6] == b'.' && w[7].is_ascii_digit());
    let mut line = version.unwrap_or(b"%PDF-1.7").to_vec();
    line.push(b'\n');
    line
}

/// A deterministic (per build) 16-byte file identifier element built from two `DefaultHasher`
/// runs with distinct prefixes.
fn hash_id(tag_a: &[u8], tag_b: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let run = |tag: &[u8]| {
        let mut h = DefaultHasher::new();
        h.write(tag);
        for part in parts {
            h.write_usize(part.len());
            h.write(part);
        }
        h.finish().to_be_bytes()
    };
    let mut id = Vec::with_capacity(16);
    id.extend_from_slice(&run(tag_a));
    id.extend_from_slice(&run(tag_b));
    id
}

/// The permanent first `/ID` element of a file written from `base`: `base`'s, or one derived
/// deterministically from `base` if it has none.
fn first_id(base: &[u8], xref: &BaseXref) -> Vec<u8> {
    match &xref.id {
        Some((first, _)) => first.clone(),
        None => hash_id(b"pagurus-pdf:id:base:0", b"pagurus-pdf:id:base:1", &[base]),
    }
}

/// The update's `/ID` pair (ISO 32000-1 §14.4): keeps the base's permanent first element (or
/// derives one deterministically from `base` if it had none) and hashes the base revision
/// identity together with `update_bytes` for a fresh second element.
fn next_id(base: &[u8], xref: &BaseXref, update_bytes: &[u8]) -> [Vec<u8>; 2] {
    let first = first_id(base, xref);
    let prev_second = xref.id.as_ref().and_then(|(_, s)| s.as_deref());
    let base_len = (base.len() as u64).to_be_bytes();
    let prev_offset = (xref.offset as u64).to_be_bytes();
    let mut second = hash_id(
        b"pagurus-pdf:id:update:0",
        b"pagurus-pdf:id:update:1",
        &[&first, prev_second.unwrap_or(&[]), &base_len, &prev_offset, update_bytes],
    );
    if prev_second == Some(second.as_slice()) {
        second[0] ^= 0xFF;
    }
    [first, second]
}

/// The trailer entries an update carries: `/Size`, the base's `/Root`, `/Info` and `/Encrypt`,
/// and the updated `/ID`. An encrypted base's file key comes from its `/ID` (from nothing if it
/// has none), so its update carries the `/ID` exactly as it was.
fn trailer_dict(xref: &BaseXref, size: u32, file_id: &[Vec<u8>; 2]) -> Dict {
    let mut d = Dict::default();
    d.set(b"Size", Value::Int(i64::from(size)));
    d.set(b"Root", Value::Ref(xref.root));
    if let Some(info) = xref.info {
        d.set(b"Info", Value::Ref(info));
    }
    match (&xref.encrypt, &xref.raw_id) {
        (Some(encrypt), id) => {
            d.set(b"Encrypt", encrypt.clone());
            if let Some(id) = id {
                d.set(b"ID", id.clone());
            }
        }
        (None, _) => {
            d.set(b"ID", Value::Array(vec![Value::HexString(file_id[0].clone()), Value::HexString(file_id[1].clone())]))
        }
    }
    d
}

/// `entries` (sorted by object number) in runs of consecutive numbers, as xref subsections.
fn runs(entries: &[(ObjectIdentifier, usize)]) -> Vec<&[(ObjectIdentifier, usize)]> {
    let mut runs = Vec::new();
    let mut start = 0;
    for i in 1..=entries.len() {
        if i == entries.len() || entries[i].0.obj_number != entries[i - 1].0.obj_number + 1 {
            runs.push(&entries[start..i]);
            start = i;
        }
    }
    runs.retain(|r| !r.is_empty());
    runs
}

fn write_indirect(out: &mut Vec<u8>, id: ObjectIdentifier, obj: &Obj) {
    out.extend_from_slice(format!("{} {} obj\n", id.obj_number, id.gen_number).as_bytes());
    match obj {
        Obj::Value(v) => write_value(out, v),
        Obj::Stream { dict, data } => {
            let mut dict = dict.clone();
            dict.set(b"Length", Value::Int(data.len() as i64));
            write_value(out, &Value::Dict(dict));
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(data);
            out.extend_from_slice(b"\nendstream");
        }
    }
    out.extend_from_slice(b"\nendobj\n");
}

/// Writes `v` in PDF syntax.
pub(crate) fn write_value(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
        Value::Real(r) => out.extend_from_slice(real(*r).as_bytes()),
        Value::Name(n) => write_name(out, n),
        Value::String(s) => {
            out.push(b'(');
            for &b in s {
                match b {
                    b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', b]),
                    b'\r' => out.extend_from_slice(b"\\r"),
                    b'\n' => out.extend_from_slice(b"\\n"),
                    0x20..=0x7e => out.push(b),
                    _ => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
                }
            }
            out.push(b')');
        }
        Value::HexString(s) => {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.push(b'<');
            for &b in s {
                out.push(HEX[(b >> 4) as usize]);
                out.push(HEX[(b & 0x0f) as usize]);
            }
            out.push(b'>');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                write_value(out, item);
            }
            out.push(b']');
        }
        Value::Dict(d) => {
            out.extend_from_slice(b"<<");
            for (k, v) in &d.0 {
                write_name(out, k);
                out.push(b' ');
                write_value(out, v);
            }
            out.extend_from_slice(b">>");
        }
        Value::Ref(id) => out.extend_from_slice(format!("{} {} R", id.obj_number, id.gen_number).as_bytes()),
    }
}

/// A real number as the shortest decimal that reads back as it, without an exponent (PDF has
/// none; Rust's `Display` never writes one).
fn real(r: f64) -> String {
    if !r.is_finite() || r == 0.0 {
        return "0".into();
    }
    r.to_string()
}

/// Writes name `n` with a slash, escaping as `#xx` what can't stand in a name.
fn write_name(out: &mut Vec<u8>, n: &[u8]) {
    out.push(b'/');
    for &b in n {
        if (0x21..=0x7e).contains(&b) && !b"()<>[]{}/%#".contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("#{b:02X}").as_bytes());
        }
    }
}

/// The first byte at or after `i` that isn't white space or in a comment (`%` to the line's end).
pub(crate) fn skip_ws(data: &[u8], mut i: usize) -> usize {
    loop {
        match data.get(i) {
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0') => i += 1,
            Some(b'%') => {
                while data.get(i).is_some_and(|b| !matches!(b, b'\r' | b'\n')) {
                    i += 1;
                }
            }
            _ => return i,
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(v: &Value) -> String {
        let mut out = Vec::new();
        write_value(&mut out, v);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn values_are_written_in_pdf_syntax() {
        let mut d = Dict::default();
        d.set(b"A b", Value::String(b"(x)\\\n\x01".to_vec()));
        d.set(
            b"R",
            Value::Array(vec![
                Value::Real(0.5),
                Value::Real(-2.0),
                Value::Real(1e20),
                Value::Real(1.5e-7),
                Value::Ref(ObjectIdentifier::new(4, 0)),
            ]),
        );
        assert_eq!(
            written(&Value::Dict(d)),
            r"<</A#20b (\(x\)\\\n\001)/R [0.5 -2 100000000000000000000 0.00000015 4 0 R]>>"
        );
    }

    #[test]
    fn hayro_values_copy_with_integers_reals_and_references_kept() {
        let src = b"<< /I 3 /F 3.5 /N /Na#20me /R 7 0 R /A [1 (s) << /K true >>] /Z null >>";
        let d = Dict::from_hayro(&object::Dict::from_bytes(src).unwrap());
        assert_eq!(written(&Value::Dict(d)), "<</A [1 (s) <</K true>>]/F 3.5/I 3/N /Na#20me/R 7 0 R/Z null>>");
    }

    #[test]
    fn an_xref_stream_field_is_as_wide_as_its_largest_number_needs() {
        for (max, width) in [(0, 1), (1, 1), (255, 1), (256, 2), (65535, 2), (65536, 3), (u32::MAX as usize, 4)] {
            assert_eq!(field_width(max), width, "{max}");
        }
        #[cfg(target_pointer_width = "64")]
        assert_eq!(field_width(1 << 32), 5);
        let mut data = Vec::new();
        push_field(&mut data, 0x01_02_03, 3);
        assert_eq!(data, [1, 2, 3]);
    }
}
