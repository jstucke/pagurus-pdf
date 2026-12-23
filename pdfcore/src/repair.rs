//! Damaged documents ([`Damage`]): whether an edit or a save could lose objects that the
//! cross-reference data has no entry for, and the [`repair`], which finds them.
//!
//! hayro looks for the objects itself where it can't read the data or comes to a wrong entry. Its
//! search isn't used here: it takes objects of PDFs attached uncompressed for the document's, and
//! older versions of an object for the newer one in an object stream. The search here passes over
//! comments, strings and what streams hold ([`Search`]), and a repair goes by every entry that's right, so what those
//! lead to stays as it is; only an object without one, or with a wrong one, is taken from where it
//! was found, its last version in the file that can be read.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict, FromBytes, MaybeRef, Name, Object, ObjectIdentifier, Stream};

use crate::compact;
use crate::writer::{self, BaseXref, Value, skip_ws};
use crate::xref_check::{Entry, Xref, number, object_at, objects};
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

/// Where a version of an object was found.
enum Found {
    /// Here, from its identifier up to its `endobj`.
    Plain(Range<usize>),
    /// In an object stream: its bytes.
    Packed(Vec<u8>),
}

impl Found {
    /// Can it be read?
    fn is_readable(&self, file: &[u8]) -> bool {
        match self {
            Found::Plain(range) => body_at(&file[range.clone()], 0).is_some_and(reads),
            Found::Packed(object) => reads(object),
        }
    }
}

fn reads(object: &[u8]) -> bool {
    Object::from_bytes(object).is_some()
}

/// The objects found in a file by going through it, passing over comments, strings and what
/// streams hold (an attached PDF has objects of its own), but for object streams.
#[derive(Default)]
struct Search {
    /// The versions of each, in the file's order.
    objects: HashMap<ObjectIdentifier, Vec<Found>>,
    /// The number of the object at each place in each object stream looked into, by where that
    /// starts; None for one that has no data of its own.
    streams: HashMap<usize, Vec<Option<u32>>>,
    /// The numbers of all object streams, also those not looked into.
    containers: HashSet<u32>,
    /// Was there an object stream without an entry that can't be read (in an encrypted file)?
    unread: bool,
}

/// How many strings without an end are looked through to the end of the file. Past them a `(` is
/// taken for any other character, or a file full of them would take forever.
const UNCLOSED_STRINGS: usize = 16;

/// An object the search is in.
struct Current {
    id: ObjectIdentifier,
    /// Where its identifier starts.
    at: usize,
    /// Where what follows `obj` does.
    body: usize,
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
        let mut lengths = Lengths::default();
        let mut current: Option<Current> = None;
        // In an object or a trailer, where a `(` starts a string.
        let mut inside = false;
        let mut unclosed = 0;
        // Where the last two tokens start, if they're whole numbers.
        let mut numbers = [None; 2];
        let mut at = 0;
        while let Some(&byte) = file.get(at) {
            let rest = &file[at..];
            if is_space(byte) {
                at += 1;
                continue;
            }
            if byte == b'%' {
                // An update may follow the marker without a line break.
                let to_line_end = || rest.iter().take_while(|b| !matches!(b, b'\r' | b'\n')).count();
                at += if rest.starts_with(b"%%EOF") { 5 } else { to_line_end() };
                continue;
            }
            let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 {
                numbers = [numbers[1], Some(at)];
                at += digits;
                continue;
            }
            let [number, _] = std::mem::take(&mut numbers);
            if rest.starts_with(b"obj") {
                if let Some((start, id)) = number.and_then(|start| Some((start, object_at(file, start)?))) {
                    search.add(current.take(), start);
                    current = Some(Current { id, at: start, body: at + 3 });
                    inside = true;
                }
                at += 3;
            } else if rest.starts_with(b"endobj") {
                search.add(current.take(), at);
                inside = false;
                at += 6;
            } else if rest.starts_with(b"trailer") || rest.starts_with(b"startxref") {
                search.add(current.take(), at);
                inside = byte == b't';
                at += 7;
            } else if rest.starts_with(b"stream")
                && let Some(object) = &current
                && let dict_at = skip_ws(file, object.body)
                && file[..at].get(dict_at..).is_some_and(|d| d.starts_with(b"<<"))
            {
                let dict = Dict::from_bytes(&file[dict_at..at]);
                if let Some(dict) = &dict
                    && is_object_stream(dict)
                {
                    search.containers.insert(object.id.obj_number);
                    let listed = packed.get(&object.id.obj_number).copied().unwrap_or(0);
                    // One that says how many it has in another object is looked into.
                    if every || dict.get::<usize>(b"N").is_none_or(|count| listed < count) {
                        search.look_into(pdf, object, dict_at, xref);
                    }
                }
                at = stream_end(pdf, dict.as_ref(), at + 6, &mut lengths);
            } else if byte == b'(' && inside && unclosed < UNCLOSED_STRINGS {
                match string_end(rest) {
                    Some(len) => at += len,
                    None => {
                        unclosed += 1;
                        at += 1;
                    }
                }
            } else if byte == b'/' || is_regular(byte) {
                at += 1 + rest[1..].iter().take_while(|&&b| is_regular(b)).count();
            } else {
                at += 1;
            }
        }
        search.add(current, file.len());
        search
    }

    /// Adds `object`, if there's one, which ends at `end`.
    fn add(&mut self, object: Option<Current>, end: usize) {
        if let Some(Current { id, at, .. }) = object {
            self.objects.entry(id).or_default().push(Found::Plain(at..end));
        }
    }

    /// Adds the objects in object stream `stream`, whose dictionary starts at `dict_at`.
    fn look_into(&mut self, pdf: &Pdf, stream: &Current, dict_at: usize, xref: Option<&Xref>) {
        let file = pdf.data().as_ref();
        let encrypted = pdf.password_kind().is_some();
        // Through hayro where it has this very stream: it then knows the objects that the
        // dictionary names, and decrypts.
        let known = pdf.xref().get::<Stream<'_>>(stream.id);
        let known = known.filter(|s| std::ptr::eq(s.dict().data().as_ptr(), &raw const file[dict_at]));
        let stream_data = known.or_else(|| if encrypted { None } else { Stream::from_bytes(&file[dict_at..]) });
        let Some((data, members)) = stream_data.and_then(|s| {
            let data = s.decoded().ok()?.into_owned();
            let members = members(s.dict(), &data)?;
            Some((data, members))
        }) else {
            self.unread |= encrypted && xref.is_some_and(|x| x.misses(file, stream.id));
            return;
        };
        self.streams.insert(stream.at, members.iter().map(|(n, range)| range.as_ref().map(|_| *n)).collect());
        for (number, range) in members {
            if let Some(range) = range {
                let versions = self.objects.entry(ObjectIdentifier::new(number, 0)).or_default();
                versions.push(Found::Packed(data[range].to_vec()));
            }
        }
    }

    /// Is object `id` lost to who goes by `xref`, the cross-reference data of `pdf`'s file?
    fn is_lost(&self, pdf: &Pdf, xref: &Xref, id: ObjectIdentifier) -> bool {
        let elsewhere = |stream| !self.containers.contains(&stream) && pdf.xref().get::<Object<'_>>(id).is_none();
        xref.misses(pdf.data().as_ref(), id)
            || matches!(xref.in_use.get(&id), Some(&Entry::Packed { stream, .. }) if elsewhere(stream))
    }
}

impl Xref {
    /// Does it lead nowhere for object `id` in `file`, without hayro noticing: has it no entry for
    /// it, or one in an object stream that has none itself? A freed object was taken out on
    /// purpose, as was one with a newer generation; what still names it names nothing.
    fn misses(&self, file: &[u8], id: ObjectIdentifier) -> bool {
        match (self.in_use.get(&id), self.entries.get(&id.obj_number)) {
            (Some(Entry::Packed { stream, .. }), _) => {
                !matches!(self.in_use.get(&ObjectIdentifier::new(*stream, 0)), Some(Entry::Plain { .. }))
            }
            (Some(_), _) => false,
            (None, None) => true,
            // Another generation, if it's there: else the entry has it wrong.
            (None, Some(&Entry::Plain { generation, offset })) => {
                object_at(file, offset) != Some(ObjectIdentifier::new(id.obj_number, generation))
            }
            (None, Some(_)) => false,
        }
    }
}

fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == 0
}

/// Is `byte` part of a name, a number or a keyword?
fn is_regular(byte: u8) -> bool {
    !is_space(byte) && !b"()<>[]{}/%".contains(&byte)
}

/// Has the stream with dictionary `dict` objects in it?
fn is_object_stream(dict: &Dict<'_>) -> bool {
    dict.get::<Name<'_>>(b"Type").as_deref() == Some(b"ObjStm")
        || (dict.contains_key(b"N") && dict.contains_key(b"First"))
}

/// How long the string that `data` starts with is, with its parentheses; None if it has no end.
fn string_end(data: &[u8]) -> Option<usize> {
    let mut depth = 0;
    let mut at = 0;
    loop {
        match data.get(at)? {
            b'\\' => at += 1,
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        at += 1;
        if depth == 0 {
            return Some(at);
        }
    }
}

/// The objects of a file that are whole numbers, wherever they are in it (also in an attached PDF):
/// what a stream may name as its `/Length` without an entry leading there. Read when needed.
#[derive(Default)]
struct Lengths(Option<HashMap<ObjectIdentifier, Vec<usize>>>);

impl Lengths {
    /// How many of them with the same identifier are looked at.
    const MAX: usize = 16;

    fn of(&mut self, file: &[u8], id: ObjectIdentifier) -> &[usize] {
        let all = self.0.get_or_insert_with(|| {
            let mut all: HashMap<_, Vec<_>> = HashMap::new();
            for (id, _, body) in objects(file) {
                let start = body + file[body..].iter().take_while(|&&b| is_space(b)).count();
                let digits = file[start..].iter().take(20).take_while(|b| b.is_ascii_digit()).count();
                let length = std::str::from_utf8(&file[start..start + digits]).ok().and_then(|n| n.parse().ok());
                let versions = all.entry(id).or_default();
                if let Some(length) = length
                    && versions.len() < Lengths::MAX
                {
                    versions.push(length);
                }
            }
            all
        });
        all.get(&id).map_or(&[], Vec::as_slice)
    }
}

/// Where the data of a stream with dictionary `dict` (None if that can't be read) ends, its
/// `stream` ending at `start` in `pdf`'s file: as its `/Length` says, if `endstream` follows there,
/// else at the next one.
fn stream_end(pdf: &Pdf, dict: Option<&Dict<'_>>, start: usize, lengths: &mut Lengths) -> usize {
    let file = pdf.data().as_ref();
    let mut start = start + file[start..].iter().take_while(|b| matches!(b, b' ' | b'\t')).count();
    start += match file.get(start..start + 2) {
        Some(b"\r\n") => 2,
        _ => 1,
    };
    let ends_after = |length: usize| {
        let end = start.checked_add(length)?;
        // An end of line, and some more.
        let space = file.get(end..)?.iter().take(64).take_while(|&&b| is_space(b)).count();
        file[end + space..].starts_with(b"endstream").then_some(end)
    };
    let as_said = dict.and_then(|dict| match dict.get_raw::<Object<'_>>(b"Length")? {
        MaybeRef::Ref(r) => {
            let id = r.into();
            let known = pdf.xref().get::<usize>(id).and_then(ends_after);
            known.or_else(|| lengths.of(file, id).iter().copied().find_map(ends_after))
        }
        MaybeRef::NotRef(_) => dict.get::<usize>(b"Length").and_then(ends_after),
    });
    // Without one, all the rest is its data.
    let next = || file.get(start..)?.windows(9).position(|w| w == b"endstream").map(|i| start + i);
    as_said.or_else(next).unwrap_or(file.len())
}

/// The number of the object at each place in the object stream with dictionary `dict`, and where it
/// is in its decoded `data`. As hayro reads them: one that doesn't start after those before is
/// nowhere, but keeps its place.
fn members(dict: &Dict<'_>, data: &[u8]) -> Option<Vec<(u32, Option<Range<usize>>)>> {
    let (count, first) = (dict.get::<usize>(b"N")?, dict.get::<usize>(b"First")?);
    let head = data.get(..first)?;
    let mut at = skip_ws(head, 0);
    let mut members: Vec<(u32, Option<Range<usize>>)> = Vec::new();
    // The last one with a place in the data.
    let mut last: Option<usize> = None;
    for _ in 0..count {
        let object: u32 = number(head, &mut at)?;
        let start = first.checked_add(number(head, &mut at)?)?;
        let before = last.and_then(|i| members[i].1.as_mut());
        let has_place = start < data.len() && before.as_ref().is_none_or(|b| start > b.start);
        if has_place {
            if let Some(before) = before {
                before.end = start;
            }
            last = Some(members.len());
        }
        members.push((object, has_place.then_some(start..data.len())));
    }
    Some(members)
}

/// Does `pdf`, whose last cross-reference section is `last`, use an object that its
/// cross-reference data doesn't lead to, unnoticed by hayro, though it's in the file (one without an
/// entry, mostly: [`Search::is_lost`])? Such an object either doesn't show, and a save would drop
/// it, or shows only because hayro rebuilt the data over a wrong entry elsewhere: an edit may mend
/// that one, and then the object is gone from the result. Wrong offsets alone lose nothing, nor
/// does data that can't be read at all: whoever reads the result rebuilds it again.
pub(crate) fn leaves_out_used_objects(pdf: &Pdf, last: &BaseXref) -> bool {
    let file = pdf.data().as_ref();
    let Some(xref) = Xref::read(file, last.offset()) else { return false };
    let search = Search::of(pdf, Some(&xref), false);
    // An xref stream needs no entry of its own.
    let is_section = |found: &Found| matches!(found, Found::Plain(range) if xref.is_section(range.start));
    let lost: HashSet<ObjectIdentifier> = search
        .objects
        .iter()
        .filter(|&(&id, versions)| search.is_lost(pdf, &xref, id) && !versions.iter().all(is_section))
        .map(|(&id, _)| id)
        .collect();
    if search.unread || lost.is_empty() {
        return search.unread;
    }
    let (root, info) = last.root_and_info();
    let mut todo: Vec<ObjectIdentifier> = [Some(root), info].into_iter().flatten().collect();
    let mut seen = HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        if lost.contains(&id) && search.objects[&id].iter().any(|f| f.is_readable(file)) {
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
/// all. [`EditError::Damaged`] if that doesn't work, or loses a page that showed.
pub fn repair(bytes: &Bytes) -> Result<Bytes, EditError> {
    let doc = Document::open(bytes.clone()).map_err(EditError::Open)?;
    match doc.damage() {
        Damage::None => return Ok(bytes.clone()),
        Damage::Repairable => {}
        Damage::Beyond => return Err(EditError::Damaged),
    }
    let (mut found, count) = with_all_objects(&doc).ok_or(EditError::Damaged)?;
    found.last_xref = doc.last_xref;
    let repaired = compact::rewrite_checked(bytes, &found).map_err(|_| EditError::Damaged)?;
    // hayro would have looked for the objects itself, after all, if an entry were wrong.
    if found.pdf.len() != count {
        return Err(EditError::Damaged);
    }
    Ok(repaired)
}

/// Can `doc`, which leaves out objects, be repaired? Not if that would break a signature or usage
/// rights, also where these are among the objects left out, so that they don't show.
pub(crate) fn can_be_repaired(doc: &Document) -> bool {
    doc.can_be_rewritten() && with_all_objects(doc).is_some_and(|(found, _)| found.can_be_rewritten())
}

/// `doc` with a new cross-reference section that leads to every object found in its file, only for
/// reading, and how many it leads to. None if a page that `doc` shows isn't there then.
fn with_all_objects(doc: &Document) -> Option<(Document, usize)> {
    let (indexed, count) = with_new_xref(&doc.pdf, doc.last_xref.as_ref().ok()?);
    let found = Document::open(Arc::new(indexed)).ok()?;
    let pages = |doc: &Document| -> HashSet<_> { doc.pdf.pages().iter().filter_map(|p| p.raw().obj_id()).collect() };
    let all_there = found.page_count() >= doc.page_count() && pages(&found).is_superset(&pages(doc));
    all_there.then_some((found, count))
}

/// `pdf`'s file, whose last cross-reference section is `last`, with one more section at its end
/// that has all entries, and how many: those that are right, and the objects found for the others.
/// Only for reading: the new section is an xref stream whatever the file has.
fn with_new_xref(pdf: &Pdf, last: &BaseXref) -> (Vec<u8>, usize) {
    let file = pdf.data().as_ref();
    let xref = Xref::read(file, last.offset());
    let Search { objects, streams, containers, .. } = Search::of(pdf, xref.as_ref(), true);
    let ends: HashMap<usize, usize> = (objects.values().flatten())
        .filter_map(|found| if let Found::Plain(range) = found { Some((range.start, range.end)) } else { None })
        .collect();
    let mut out = file.to_vec();
    out.push(b'\n');
    let in_use = xref.iter().flat_map(|x| &x.in_use);
    let is_right = |id: ObjectIdentifier, entry: &Entry| match *entry {
        Entry::Free => false,
        Entry::Plain { offset, .. } => {
            let at = skip_ws(file, offset);
            let end = ends.get(&at).copied().unwrap_or(file.len());
            // hayro looks for the objects itself at one that it can't read.
            object_at(file, offset) == Some(id) && body_at(&file[..end], at).is_some_and(reads)
        }
        Entry::Packed { stream, index } => {
            let id_of_stream = ObjectIdentifier::new(stream, 0);
            let at = match xref.as_ref().and_then(|x| x.in_use.get(&id_of_stream)) {
                Some(&Entry::Plain { offset, .. }) if object_at(file, offset) == Some(id_of_stream) => {
                    skip_ws(file, offset)
                }
                _ => return false,
            };
            match streams.get(&at) {
                Some(numbers) => numbers.get(index as usize) == Some(&Some(id.obj_number)),
                // One that only hayro may read: it looks for the objects itself if this is wrong.
                None => containers.contains(&stream),
            }
        }
    };
    let mut entries: Vec<(ObjectIdentifier, Entry)> = Vec::new();
    let mut wrong = Vec::new();
    for (&id, &entry) in in_use {
        if is_right(id, &entry) { entries.push((id, entry)) } else { wrong.push(id) }
    }
    let unnamed = objects
        .keys()
        .copied()
        .filter(|id| xref.as_ref().is_none_or(|x| !x.in_use.contains_key(id) && x.misses(file, *id)));
    for id in wrong.into_iter().chain(unnamed) {
        let versions = objects.get(&id).into_iter().flatten().rev();
        let offset = match versions.into_iter().find(|found| found.is_readable(file)) {
            None => continue,
            Some(Found::Plain(range)) => range.start,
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
