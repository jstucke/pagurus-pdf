//! Whether a file's cross-reference data leads to its objects. hayro opens a file whose data
//! doesn't by looking for the objects itself, and doesn't tell; but an update appended to such a
//! file points back to the wrong data, so whoever reads the result has to rebuild it as well.

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::object::{Array, Dict, FromBytes, ObjectIdentifier, Stream};

use crate::writer::skip_ws;

/// Where the cross-reference data says that objects are: the plain ones' offsets. Those in object
/// streams are left out (the streams themselves are plain objects), as are free ones.
type Offsets = HashMap<ObjectIdentifier, usize>;

/// Does the cross-reference data of `file`, whose last section starts at `last`, lead to its
/// objects? A wrong entry for an object that isn't in the file at all does no harm: it's missing
/// either way.
pub(crate) fn leads_to_objects(file: &[u8], last: usize) -> bool {
    let Some(offsets) = offsets(file, last) else { return false };
    let mut astray: HashSet<ObjectIdentifier> =
        offsets.into_iter().filter(|&(id, at)| object_at(file, at) != Some(id)).map(|(id, _)| id).collect();
    if !astray.is_empty() {
        let there: HashSet<ObjectIdentifier> = objects(file).collect();
        astray.retain(|id| there.contains(id));
    }
    astray.is_empty()
}

/// The identifier of the object that starts at `at` in `file`, if one does.
fn object_at(file: &[u8], at: usize) -> Option<ObjectIdentifier> {
    ObjectIdentifier::from_bytes(file.get(skip_ws(file, at)..)?)
}

/// What looks like an object's start (`N G obj`), anywhere in `file`.
fn objects(file: &[u8]) -> impl Iterator<Item = ObjectIdentifier> {
    let back_over = |end: usize, is: fn(&u8) -> bool| file[..end].iter().rposition(|b| !is(b)).map_or(0, |i| i + 1);
    let ends = file.windows(3).enumerate().filter(|(_, w)| w == b"obj").map(|(i, _)| i);
    ends.filter_map(move |end| {
        let generation = back_over(back_over(end, u8::is_ascii_whitespace), u8::is_ascii_digit);
        let number = back_over(back_over(generation, u8::is_ascii_whitespace), u8::is_ascii_digit);
        object_at(file, number)
    })
}

/// The offsets that the sections of `file` from the one at `last` back give, each object's newest
/// one; None if one of them can't be read.
fn offsets(file: &[u8], last: usize) -> Option<Offsets> {
    let mut offsets = Offsets::new();
    let mut read = HashSet::new();
    let mut next = Some(last);
    while let Some(at) = next {
        if !read.insert(at) {
            return None;
        }
        let start = skip_ws(file, at);
        let previous = if file.get(start..)?.starts_with(b"xref") {
            let trailer = read_table(file, start + b"xref".len(), &mut offsets)?;
            // In a file for old and new readers alike, objects the old ones don't see.
            if let Some(at) = trailer.get::<i64>(b"XRefStm") {
                read_stream(file, usize::try_from(at).ok()?, &mut offsets)?;
            }
            trailer.get::<i64>(b"Prev")
        } else {
            read_stream(file, at, &mut offsets)?.get::<i64>(b"Prev")
        };
        next = previous.map(usize::try_from).transpose().ok()?;
    }
    Some(offsets)
}

/// Adds what the table whose subsections start at `at` says to `offsets`, where they don't have
/// the object yet; the table's trailer.
fn read_table<'a>(file: &'a [u8], at: usize, offsets: &mut Offsets) -> Option<Dict<'a>> {
    let mut at = skip_ws(file, at);
    while !file.get(at..)?.starts_with(b"trailer") {
        let first: u32 = number(file, &mut at)?;
        let count: u32 = number(file, &mut at)?;
        for i in 0..count {
            // `oooooooooo ggggg n` and an end of line of two bytes.
            let entry = file.get(at..at + 20)?;
            let (mut offset_at, mut generation_at) = (0, 11);
            let (offset, generation) = (number(entry, &mut offset_at)?, number(entry, &mut generation_at)?);
            if entry[17] == b'n' {
                offsets.entry(ObjectIdentifier::new(first.checked_add(i)?, generation)).or_insert(offset);
            }
            at += 20;
        }
        at = skip_ws(file, at);
    }
    Dict::from_bytes(&file[skip_ws(file, at + b"trailer".len())..])
}

/// The decimal number at `at` in `data`, which moves on to what follows it and white space.
fn number<T: std::str::FromStr>(data: &[u8], at: &mut usize) -> Option<T> {
    let digits = data.get(*at..)?.iter().take_while(|b| b.is_ascii_digit()).count();
    let number = std::str::from_utf8(&data[*at..*at + digits]).ok()?.parse().ok()?;
    *at = skip_ws(data, *at + digits);
    Some(number)
}

/// Adds what the xref stream at `at` says to `offsets`, where they don't have the object yet; the
/// stream's dictionary.
fn read_stream<'a>(file: &'a [u8], at: usize, offsets: &mut Offsets) -> Option<Dict<'a>> {
    let at = skip_ws(file, at);
    object_at(file, at)?;
    let dict_at = at + file[at..].windows(3).position(|w| w == b"obj")? + 3;
    let stream = Stream::from_bytes(&file[skip_ws(file, dict_at)..])?;
    let dict = stream.dict().clone();
    let widths = dict.get::<[u8; 3]>(b"W")?.map(usize::from);
    let subsections: Vec<(u32, u32)> = match dict.get::<Array<'_>>(b"Index") {
        Some(index) => index.iter::<(u32, u32)>().collect(),
        None => vec![(0, dict.get::<u32>(b"Size")?)],
    };
    let data = stream.decoded().ok()?;
    let width = widths.iter().sum::<usize>();
    if width == 0 || widths.iter().any(|&w| w > 8) {
        return None;
    }
    let mut entries = data.chunks_exact(width);
    for (first, count) in subsections {
        for i in 0..count {
            let mut entry = entries.next()?;
            let [kind, offset, generation] = widths.map(|w| {
                let (field, rest) = entry.split_at(w);
                entry = rest;
                (w > 0).then(|| field.iter().fold(0u64, |n, &b| n << 8 | u64::from(b)))
            });
            if kind.unwrap_or(1) == 1 {
                let generation = i32::try_from(generation.unwrap_or(0)).ok()?;
                let id = ObjectIdentifier::new(first.checked_add(i)?, generation);
                offsets.entry(id).or_insert(usize::try_from(offset?).ok()?);
            }
        }
    }
    Some(dict)
}
