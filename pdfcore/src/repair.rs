//! Damaged documents ([`Damage`]): whether an edit or a save could lose objects that the
//! cross-reference data has no entry for, and the [`repair`], which finds them.
//!
//! hayro looks for the objects itself where it can't read the data or comes to a wrong entry. Its
//! search isn't used here: it takes objects of PDFs attached uncompressed for the document's, and
//! older versions of an object for the newer one in an object stream. The search here passes over
//! what streams hold ([`Search`]), and a repair goes by every entry that's right, so what those
//! lead to stays as it is; only an object without one, or with a wrong one, is taken from where it
//! was found, its last version in the file.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict, FromBytes, MaybeRef, Name, Object, ObjectIdentifier, Stream};

use crate::compact;
use crate::writer::{self, BaseXref, Value, skip_ws};
use crate::xref_check::{Entry, Xref, number, object_at, objects_from};
use crate::{Bytes, Document, EditError};

/// How damaged a document is ([`Document::damage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// Not in a way that keeps it from being changed (wrong offsets, say, which a save mends).
    None,
    /// An edit or a save could lose some of its objects, as its cross-reference data has no entry
    /// for them, hides them or can't be read; [`repair`] writes it anew with all that's found.
    Repairable,
    /// Likewise, but it can't be written anew: it's signed, encrypted or carries usage rights, or
    /// its last cross-reference section can't be found. It takes no edits.
    Beyond,
}

/// Where the last version of an object was found.
enum Found {
    /// At this offset.
    Plain(usize),
    /// In an object stream: its bytes.
    Packed(Vec<u8>),
}

/// The objects found in a file by going through it, passing over what streams hold (an attached
/// PDF has objects of its own), but for object streams.
#[derive(Default)]
struct Search {
    /// The last version of each.
    objects: HashMap<ObjectIdentifier, Found>,
    /// The numbers of the objects in each object stream looked into, by where that starts.
    streams: HashMap<usize, Vec<u32>>,
    /// Was there an object stream without an entry that can't be read (in an encrypted file)?
    unread: bool,
}

impl Search {
    /// Goes through `pdf`'s file, whose cross-reference data is `xref` (None if it can't be read).
    /// Unless `every`, object streams whose objects all have entries aren't looked into.
    fn of(pdf: &Pdf, xref: Option<&Xref>, every: bool) -> Search {
        let file = pdf.data().as_ref();
        let mut packed: HashMap<u32, usize> = HashMap::new();
        for entry in xref.iter().flat_map(|x| x.in_use.values()) {
            if let Entry::Packed { stream, .. } = entry {
                *packed.entry(*stream).or_default() += 1;
            }
        }
        let mut search = Search::default();
        let mut from = 0;
        while let Some((id, at, body)) = objects_from(file, from).next() {
            from = body;
            let start = skip_ws(file, body);
            if let Some(dict) = file.get(start..).filter(|f| f.starts_with(b"<<")).and_then(Dict::from_bytes) {
                from = start + dict.data().len();
                if let Some(end) = stream_end(pdf, &dict, from) {
                    from = end;
                }
                let listed = packed.get(&id.obj_number).copied().unwrap_or(0);
                let count = dict.get::<usize>(b"N").unwrap_or(0);
                if dict.get::<Name<'_>>(b"Type").as_deref() == Some(b"ObjStm") && (every || listed < count) {
                    search.look_into(pdf, id, at, start, xref);
                }
            }
            search.objects.insert(id, Found::Plain(at));
        }
        search
    }

    /// Adds the objects in object stream `id`, which starts at `at`, its dictionary at `start`.
    fn look_into(&mut self, pdf: &Pdf, id: ObjectIdentifier, at: usize, start: usize, xref: Option<&Xref>) {
        let encrypted = pdf.password_kind().is_some();
        let stream = match encrypted {
            true => pdf.xref().get::<Stream<'_>>(id),
            false => Stream::from_bytes(&pdf.data().as_ref()[start..]),
        };
        let Some((data, members)) = stream.and_then(|s| {
            let data = s.decoded().ok()?.into_owned();
            let members = members(s.dict(), &data)?;
            Some((data, members))
        }) else {
            self.unread |= encrypted && xref.is_some_and(|x| !x.names(id));
            return;
        };
        self.streams.insert(at, members.iter().map(|(n, _)| *n).collect());
        for (number, range) in members {
            self.objects.insert(ObjectIdentifier::new(number, 0), Found::Packed(data[range].to_vec()));
        }
    }
}

impl Xref {
    /// Does it have an entry for object `id`, or for another generation of it, also a free one? A
    /// freed object was taken out on purpose; what still names it names nothing.
    fn names(&self, id: ObjectIdentifier) -> bool {
        self.in_use.contains_key(&id) || self.entries.contains_key(&id.obj_number)
    }
}

/// Where the data of the stream with dictionary `dict`, which ends at `dict_end` in `pdf`'s file,
/// ends: as its `/Length` says, if `endstream` follows there, else at the next one. None if it's no
/// stream.
fn stream_end(pdf: &Pdf, dict: &Dict<'_>, dict_end: usize) -> Option<usize> {
    let file = pdf.data().as_ref();
    let keyword = skip_ws(file, dict_end);
    if !file.get(keyword..)?.starts_with(b"stream") {
        return None;
    }
    let mut start = keyword + b"stream".len();
    start += file[start..].iter().take_while(|b| matches!(b, b' ' | b'\t')).count();
    start += match file.get(start..start + 2) {
        Some(b"\r\n") => 2,
        _ => 1,
    };
    let length = match dict.get_raw::<Object<'_>>(b"Length") {
        Some(MaybeRef::Ref(r)) => pdf.xref().get::<i64>(r.into()),
        _ => dict.get::<i64>(b"Length"),
    };
    let as_said = length.and_then(|l| start.checked_add(usize::try_from(l).ok()?)).filter(|&end| {
        let space = file.get(end..).unwrap_or_default().iter().take_while(|b| b.is_ascii_whitespace()).count();
        file.get(end + space..).is_some_and(|f| f.starts_with(b"endstream"))
    });
    // Without one, all the rest is its data.
    let next = || file.get(start..)?.windows(9).position(|w| w == b"endstream").map(|i| start + i);
    Some(as_said.or_else(next).unwrap_or(file.len()))
}

/// The numbers of the objects in the object stream with dictionary `dict`, and where each is in
/// its decoded `data`. As hayro reads them: one that doesn't start after the one before is left out.
fn members(dict: &Dict<'_>, data: &[u8]) -> Option<Vec<(u32, Range<usize>)>> {
    let (count, first) = (dict.get::<usize>(b"N")?, dict.get::<usize>(b"First")?);
    let head = data.get(..first)?;
    let mut at = skip_ws(head, 0);
    let mut members: Vec<(u32, Range<usize>)> = Vec::new();
    for _ in 0..count {
        let object: u32 = number(head, &mut at)?;
        let start = first.checked_add(number(head, &mut at)?)?;
        let last = members.last_mut();
        if start < data.len() && last.as_ref().is_none_or(|(_, l)| start > l.start) {
            if let Some((_, last)) = last {
                last.end = start;
            }
            members.push((object, start..data.len()));
        }
    }
    Some(members)
}

/// Does `pdf`, whose last cross-reference section is `last`, use an object that its
/// cross-reference data has no entry for, though it's in the file? Such an object either doesn't
/// show, and a save would drop it, or shows only because hayro rebuilt the data over a wrong entry
/// elsewhere: an edit may mend that one, and then the object is gone from the result. Wrong entries
/// alone lose nothing, nor does data that can't be read at all: whoever reads the result rebuilds
/// it again.
pub(crate) fn leaves_out_used_objects(pdf: &Pdf, last: &BaseXref) -> bool {
    let Some(xref) = Xref::read(pdf.data().as_ref(), last.offset()) else { return false };
    let Search { mut objects, unread, .. } = Search::of(pdf, Some(&xref), false);
    // An xref stream needs no entry of its own.
    objects.retain(|id, found| !xref.names(*id) && !matches!(found, Found::Plain(at) if xref.is_section(*at)));
    if unread || objects.is_empty() {
        return unread;
    }
    let (root, info) = last.root_and_info();
    let mut todo: Vec<ObjectIdentifier> = [Some(root), info].into_iter().flatten().collect();
    let mut seen = HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        if objects.contains_key(&id) {
            return true;
        }
        match pdf.xref().get::<Object<'_>>(id) {
            Some(Object::Stream(s)) => {
                writer::Dict::from_hayro(s.dict()).values().for_each(|v| writer::refs(v, &mut todo));
            }
            Some(object) => writer::refs(&Value::from_object(&object), &mut todo),
            None => {}
        }
    }
    false
}

/// `bytes`, a document that needs a repair before it takes edits ([`Damage::Repairable`]), written
/// anew with the objects found in the file that its cross-reference data doesn't lead to; `bytes`
/// itself if it needs none. It may have more pages than before, which didn't show. An object found
/// that way is as its last version in the file, so some content may be outdated, or not found at
/// all. [`EditError::Damaged`] if that doesn't work, or finds fewer pages than showed.
pub fn repair(bytes: &Bytes) -> Result<Bytes, EditError> {
    let doc = Document::open(bytes.clone()).map_err(EditError::Open)?;
    match doc.damage() {
        Damage::None => return Ok(bytes.clone()),
        Damage::Repairable => {}
        Damage::Beyond => return Err(EditError::Damaged),
    }
    let last = doc.last_xref.as_ref().map_err(|_| EditError::Damaged)?;
    let (indexed, count) = with_new_xref(&doc.pdf, last);
    let mut found = Document::open(Arc::new(indexed)).map_err(|_| EditError::Damaged)?;
    if found.page_count() < doc.page_count() {
        return Err(EditError::Damaged);
    }
    found.last_xref = doc.last_xref;
    let repaired = compact::rewrite_checked(bytes, &found).map_err(|_| EditError::Damaged)?;
    // hayro would have looked for the objects itself, after all, if an entry were wrong.
    if found.pdf.len() != count {
        return Err(EditError::Damaged);
    }
    Ok(repaired)
}

/// `pdf`'s file, whose last cross-reference section is `last`, with one more section at its end
/// that has all entries, and how many: those that are right, and the objects found for the others.
/// Only for reading: the new section is an xref stream whatever the file has.
fn with_new_xref(pdf: &Pdf, last: &BaseXref) -> (Vec<u8>, usize) {
    let file = pdf.data().as_ref();
    let xref = Xref::read(file, last.offset());
    let Search { objects, streams, .. } = Search::of(pdf, xref.as_ref(), true);
    let mut out = file.to_vec();
    out.push(b'\n');
    let in_use = xref.iter().flat_map(|x| &x.in_use);
    let is_right = |id: ObjectIdentifier, entry: &Entry| match *entry {
        Entry::Free => false,
        Entry::Plain { offset, .. } => object_at(file, offset) == Some(id),
        Entry::Packed { stream, index } => {
            let stream = ObjectIdentifier::new(stream, 0);
            let at = match xref.as_ref().and_then(|x| x.in_use.get(&stream)) {
                Some(&Entry::Plain { offset, .. }) if object_at(file, offset) == Some(stream) => skip_ws(file, offset),
                _ => return false,
            };
            streams.get(&at).and_then(|numbers| numbers.get(index as usize)) == Some(&id.obj_number)
        }
    };
    let mut entries: Vec<(ObjectIdentifier, Entry)> = Vec::new();
    let mut wrong = Vec::new();
    for (&id, &entry) in in_use {
        if is_right(id, &entry) { entries.push((id, entry)) } else { wrong.push(id) }
    }
    let unnamed = objects.keys().copied().filter(|&id| !xref.as_ref().is_some_and(|x| x.names(id)));
    for id in wrong.into_iter().chain(unnamed) {
        let offset = match objects.get(&id) {
            None => continue,
            Some(&Found::Plain(at)) => at,
            Some(Found::Packed(object)) => {
                let at = out.len();
                out.extend_from_slice(format!("{} 0 obj\n", id.obj_number).as_bytes());
                out.extend_from_slice(object);
                out.extend_from_slice(b"\nendobj\n");
                at
            }
        };
        entries.push((id, Entry::Plain { generation: id.gen_number, offset }));
    }
    // hayro looks for the objects itself at one that it can't read.
    entries.retain(|(_, entry)| match *entry {
        Entry::Plain { offset, .. } => body_at(&out, offset).is_some_and(|b| Object::from_bytes(b).is_some()),
        _ => true,
    });
    entries.sort_by_key(|(id, _)| (id.obj_number, id.gen_number));
    let mut index = String::new();
    let mut data = Vec::new();
    for (id, entry) in &entries {
        index.push_str(&format!("{} 1 ", id.obj_number));
        let (kind, second, third) = match *entry {
            Entry::Free => continue,
            Entry::Plain { generation, offset } => (1, offset as u64, generation as u32),
            Entry::Packed { stream, index } => (2, u64::from(stream), index),
        };
        data.push(kind);
        data.extend_from_slice(&second.to_be_bytes());
        data.extend_from_slice(&third.to_be_bytes());
    }
    let (root, _) = last.root_and_info();
    let at = out.len();
    out.extend_from_slice(
        format!(
            "0 0 obj\n<< /Type /XRef /Size {} /W [1 8 4] /Index [{index}] /Root {} {} R /Length {} >>\nstream\n",
            last.size(),
            root.obj_number,
            root.gen_number,
            data.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&data);
    out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
    (out, entries.len())
}

/// What follows `N G obj` at `at` in `file`.
fn body_at(file: &[u8], at: usize) -> Option<&[u8]> {
    let start = skip_ws(file, at);
    let head = file.get(start..)?.windows(3).position(|w| w == b"obj")?;
    file.get(skip_ws(file, start + head + 3)..)
}
