//! Whether a file's cross-reference data leads to its objects. hayro opens a file whose data
//! doesn't, or that it can't read, by looking for the objects itself, and doesn't tell; but an
//! update appended to such a file points back to the wrong data, so whoever reads the result has
//! to rebuild it as well. Also which object numbers are free, whatever the trailer's `/Size` says,
//! and whether the document uses objects that have no entry ([`leaves_out_used_objects`]).

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, FromBytes, Object, ObjectIdentifier, Stream};

use crate::writer::{self, BaseXref, Value, skip_ws};

/// The most sections hayro follows back.
const MAX_SECTIONS: usize = 256;

/// The highest number a new object may start from: far more than any real file has, and as many
/// again left before the highest `/Size` that readers take (`i32::MAX`).
const MAX_NEXT: u32 = 1 << 30;

/// Where the cross-reference data says that an object is.
#[derive(Clone, Copy)]
enum Entry {
    Free,
    /// At `offset`, with this generation.
    Plain {
        generation: i32,
        offset: usize,
    },
    /// In this object stream.
    Packed {
        stream: u32,
    },
}

/// The cross-reference data of a file.
#[derive(Default)]
struct Xref {
    /// Each object's newest entry, by its number.
    entries: HashMap<u32, Entry>,
    /// The objects with an entry in use, each with its newest one: what hayro goes by, which
    /// passes over free entries, also where they're newer.
    in_use: HashMap<ObjectIdentifier, Entry>,
    /// One more than the highest number that any entry is for.
    end: u32,
    /// Does an xref stream have an object's entry that its `/Size` or `/Index` leaves out, so that
    /// no reader goes by it?
    hides_objects: bool,
    /// Where the sections start.
    sections: HashSet<usize>,
    /// Where the xref streams that supplement a table start.
    supplements: HashSet<usize>,
}

/// Does the cross-reference data of `file`, whose last section is `last`, lead to its objects,
/// without hiding any, and leave numbers for new ones ([`next_object_number`])? A wrong entry for
/// an object that isn't in the file at all does no harm: it's missing either way. Whether an object stream holds the objects said to be in it isn't
/// looked at.
pub(crate) fn leads_to_objects(file: &[u8], last: &BaseXref) -> bool {
    let Some(xref) = Xref::read(file, last.offset()) else { return false };
    if next_after(file, last, Some(&xref)).is_none() {
        return false;
    }
    let mut astray = HashSet::new();
    for (&number, entry) in &xref.entries {
        let (id, found) = match *entry {
            Entry::Free => continue,
            Entry::Plain { generation, offset } => {
                let id = ObjectIdentifier::new(number, generation);
                (id, object_at(file, offset) == Some(id))
            }
            Entry::Packed { stream } => {
                let found = matches!(xref.entries.get(&stream), Some(Entry::Plain { .. }));
                (ObjectIdentifier::new(number, 0), found)
            }
        };
        if !found {
            astray.insert(id);
        }
    }
    astray.is_empty() || !objects(file).any(|id| astray.contains(&id))
}

/// Does `pdf`, whose last cross-reference section is `last`, use an object that its
/// cross-reference data has no entry for? Such an object either doesn't show, and a save would
/// drop it, or shows only because hayro rebuilt the data over a wrong entry elsewhere: an edit may
/// mend that one, and then the object is gone from the result. Wrong entries alone lose nothing,
/// nor does data that can't be read at all: whoever reads the result rebuilds it again.
pub(crate) fn leaves_out_used_objects(pdf: &Pdf, last: &BaseXref) -> bool {
    let file = pdf.data().as_ref();
    let Some(xref) = Xref::read(file, last.offset()) else { return false };
    // Freed ones were taken out on purpose; what still names one names nothing.
    let without_entry: HashSet<ObjectIdentifier> = objects(file)
        .filter(|id| !xref.in_use.contains_key(id) && !xref.entries.contains_key(&id.obj_number))
        .collect();
    let rebuilds = xref
        .in_use
        .iter()
        .any(|(&id, entry)| matches!(*entry, Entry::Plain { offset, .. } if object_at(file, offset) != Some(id)));
    if without_entry.is_empty() && !rebuilds {
        return false;
    }
    let (root, info) = last.root_and_info();
    let mut todo: Vec<ObjectIdentifier> = [Some(root), info].into_iter().flatten().collect();
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        if without_entry.contains(&id) {
            return true;
        }
        match pdf.xref().get::<Object<'_>>(id) {
            Some(_) if !xref.in_use.contains_key(&id) => return true,
            Some(Object::Stream(s)) => {
                writer::Dict::from_hayro(s.dict()).values().for_each(|v| writer::refs(v, &mut todo));
            }
            Some(object) => writer::refs(&Value::from_object(&object), &mut todo),
            None => missing.push(id),
        }
    }
    // hayro rebuilds the data when it comes to a wrong entry, which may have been after these.
    missing.into_iter().any(|id| !xref.in_use.contains_key(&id) && pdf.xref().get::<Object<'_>>(id).is_some())
}

/// The first number free for a new object in `file`, whose last cross-reference section is `last`:
/// its `/Size`, or past all entries and all objects in the file where that's too low (hayro reads
/// the objects from `/Size` on all the same, and finds those without an entry if it has to look
/// for them). None if the data hides objects (which an update would lose), if it can't be read and
/// there may be objects that the search doesn't find, or if no numbers are left.
pub(crate) fn next_object_number(file: &[u8], last: &BaseXref) -> Option<u32> {
    next_after(file, last, Xref::read(file, last.offset()).as_ref())
}

/// [`next_object_number`] of `file`, whose cross-reference data is `xref` (None if it can't be read).
fn next_after(file: &[u8], last: &BaseXref, xref: Option<&Xref>) -> Option<u32> {
    let end = match xref {
        Some(xref) if xref.hides_objects => return None,
        Some(xref) => xref.end,
        // The numbers of those in object streams aren't looked for.
        None if file.windows(7).any(|w| w == b"/ObjStm") => return None,
        None => 0,
    };
    let found = objects(file).map(|id| id.obj_number.saturating_add(1)).max();
    let next = last.size().max(end).max(found.unwrap_or(0));
    (next <= MAX_NEXT).then_some(next)
}

/// The identifier of the object that starts at `at` in `file`, if one does.
fn object_at(file: &[u8], at: usize) -> Option<ObjectIdentifier> {
    ObjectIdentifier::from_bytes(file.get(skip_ws(file, at)..)?)
}

/// What looks like an object's start (`N G obj`), anywhere in `file`.
fn objects(file: &[u8]) -> impl Iterator<Item = ObjectIdentifier> {
    let back_over = |end: usize, is: fn(&u8) -> bool| file[..end].iter().rposition(|b| !is(b)).map_or(0, |i| i + 1);
    let is_space = |b: &u8| b.is_ascii_whitespace() || *b == 0;
    let ends = file.windows(3).enumerate().filter(|(_, w)| w == b"obj").map(|(i, _)| i);
    ends.filter_map(move |end| {
        let generation = back_over(back_over(end, is_space), u8::is_ascii_digit);
        let number = back_over(back_over(generation, is_space), u8::is_ascii_digit);
        object_at(file, number)
    })
}

impl Xref {
    /// The sections of `file` from the one at `last` back; None if hayro can't read one of them.
    fn read(file: &[u8], last: usize) -> Option<Xref> {
        let mut xref = Xref::default();
        let mut next = Some(last);
        while let Some(at) = next {
            let start = skip_ws(file, at);
            if xref.sections.len() == MAX_SECTIONS || !xref.sections.insert(start) {
                return None;
            }
            let previous = if file.get(start..)?.starts_with(b"xref") {
                let (trailer, free) = xref.read_table(file, start + b"xref".len())?;
                // In a file for old and new readers alike: objects the table calls free, as the
                // old ones wouldn't find them.
                if let Some(at) = trailer.get::<i64>(b"XRefStm") {
                    let at = skip_ws(file, usize::try_from(at).ok()?);
                    if xref.supplements.insert(at) {
                        xref.read_stream(file, at)?;
                    }
                }
                free.into_iter().for_each(|number| xref.add(number, Entry::Free));
                trailer.get::<i64>(b"Prev")
            } else {
                xref.read_stream(file, start)?.get::<i64>(b"Prev")
            };
            next = previous.map(usize::try_from).transpose().ok()?;
        }
        Some(xref)
    }

    /// Adds object `number`'s entry, unless a newer section gave it one.
    fn add(&mut self, number: u32, entry: Entry) {
        self.end = self.end.max(number.saturating_add(1));
        let generation = match entry {
            Entry::Free => None,
            Entry::Plain { generation, .. } => Some(generation),
            Entry::Packed { .. } => Some(0),
        };
        if let Some(generation) = generation {
            self.in_use.entry(ObjectIdentifier::new(number, generation)).or_insert(entry);
        }
        self.entries.entry(number).or_insert(entry);
    }

    /// Adds the entries of the table whose subsections start at `at`, but for the free ones; its
    /// trailer and the numbers of those.
    fn read_table<'a>(&mut self, file: &'a [u8], at: usize) -> Option<(Dict<'a>, Vec<u32>)> {
        let mut at = skip_ws(file, at);
        let mut free = Vec::new();
        while !file.get(at..)?.starts_with(b"trailer") {
            let first: u32 = number(file, &mut at)?;
            let count: u32 = number(file, &mut at)?;
            for i in 0..count {
                // `oooooooooo ggggg n` and an end of line of two bytes.
                let entry = file.get(at..at + 20)?;
                let number_of =
                    |digits: &[u8]| digits.iter().all(u8::is_ascii_digit).then(|| number(digits, &mut 0))?;
                let (offset, generation) = (number_of(&entry[..10])?, number_of(&entry[11..16])?);
                let object = first.checked_add(i)?;
                match entry[17] {
                    b'n' => self.add(object, Entry::Plain { generation: i32::try_from(generation).ok()?, offset }),
                    _ => free.push(object),
                }
                at += 20;
            }
            at = skip_ws(file, at);
        }
        Some((Dict::from_bytes(&file[skip_ws(file, at + b"trailer".len())..])?, free))
    }

    /// Adds the entries of the xref stream that starts at `at`; its dictionary.
    fn read_stream<'a>(&mut self, file: &'a [u8], at: usize) -> Option<Dict<'a>> {
        object_at(file, at)?;
        let dict_at = at + file[at..].windows(3).position(|w| w == b"obj")? + 3;
        let stream = Stream::from_bytes(&file[skip_ws(file, dict_at)..])?;
        let dict = stream.dict().clone();
        // Also with an `/Index`: hayro rebuilds the data without one.
        let size = dict.get::<u32>(b"Size")?;
        let widths = dict.get::<[u8; 3]>(b"W")?.map(usize::from);
        // The widths hayro reads; with any others it rebuilds the data.
        if widths[0] > 1 || widths[1] == 0 || widths[1..].iter().any(|w| !matches!(w, 0..=4 | 8)) {
            return None;
        }
        let subsections: Vec<(u32, u32)> = match dict.get::<Array<'_>>(b"Index") {
            Some(index) => {
                let pairs: Vec<_> = index.iter::<(u32, u32)>().collect();
                // Reading them ends at the first that isn't one.
                (2 * pairs.len() == index.raw_iter().count()).then_some(pairs)?
            }
            None => vec![(0, size)],
        };
        let data = stream.decoded().ok()?;
        let mut entries = data.chunks_exact(widths.iter().sum());
        for (first, count) in subsections {
            for i in 0..count {
                self.add(first.checked_add(i)?, stream_entry(entries.next()?, widths)?);
            }
        }
        self.hides_objects |= entries.any(|entry| match stream_entry(entry, widths) {
            None | Some(Entry::Free) => false,
            // Not its own, which is found by its offset, nor what only pads the data. At the
            // start of a file an object would seem to follow, past the header's comment.
            Some(Entry::Plain { offset, .. }) => {
                skip_ws(file, offset) != skip_ws(file, at)
                    && file.get(offset) != Some(&b'%')
                    && object_at(file, offset).is_some()
            }
            Some(Entry::Packed { .. }) => true,
        });
        Some(dict)
    }
}

/// The entry `entry` of an xref stream, whose fields are `widths` wide.
fn stream_entry(mut entry: &[u8], widths: [usize; 3]) -> Option<Entry> {
    let [kind, second, third] = widths.map(|w| {
        let (field, rest) = entry.split_at(w);
        entry = rest;
        (w > 0).then(|| field.iter().fold(0u64, |n, &b| n << 8 | u64::from(b)))
    });
    let (second, third) = (second?, third.unwrap_or(0));
    Some(match kind.unwrap_or(1) {
        0 => Entry::Free,
        1 => Entry::Plain { generation: i32::try_from(third).ok()?, offset: usize::try_from(second).ok()? },
        2 => Entry::Packed { stream: u32::try_from(second).ok()? },
        _ => return None,
    })
}

/// The decimal number at `at` in `data`, which moves on to what follows it and white space.
fn number<T: std::str::FromStr>(data: &[u8], at: &mut usize) -> Option<T> {
    let digits = data.get(*at..)?.iter().take_while(|b| b.is_ascii_digit()).count();
    let number = std::str::from_utf8(&data[*at..*at + digits]).ok()?.parse().ok()?;
    *at = skip_ws(data, *at + digits);
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file put together piece by piece, which names the offsets its sections need.
    #[derive(Default)]
    struct File(Vec<u8>);

    impl File {
        /// Adds `text`; where it starts.
        fn add(&mut self, text: &str) -> usize {
            self.0.extend_from_slice(text.as_bytes());
            self.0.len() - text.len()
        }

        /// Adds a table with `entries` (number, offset, generation, `n` or `f`) and a trailer
        /// with `/Size` `size` and `rest`.
        fn table(&mut self, entries: &[(u32, usize, u32, char)], size: u32, rest: &str) -> usize {
            let entries: String =
                entries.iter().map(|(n, o, g, kind)| format!("{n} 1\n{o:010} {g:05} {kind} \n")).collect();
            self.add(&format!("xref\n{entries}trailer\n<< /Size {size} /Root 1 0 R {rest} >>\n"))
        }

        /// Adds xref stream `number` with `/W` `w`, `data` and what else `rest` says.
        fn stream(&mut self, number: u32, w: &str, data: &[u8], rest: &str) -> usize {
            let dict = format!("/Type /XRef /Root 1 0 R /W {w} /Length {} {rest}", data.len());
            let at = self.add(&format!("{number} 0 obj\n<< {dict} >>\nstream\n"));
            self.0.extend_from_slice(data);
            self.add("\nendstream\nendobj\n");
            at
        }

        /// The whole file, with the last section at `at`, and that section.
        fn end(&self, at: usize) -> (Vec<u8>, BaseXref) {
            let file = [&self.0, format!("startxref\n{at}\n%%EOF\n").as_bytes()].concat();
            let last = BaseXref::read(&file).expect("a last section");
            (file, last)
        }

        /// Does it lead to its objects, with the last section at `at`?
        fn leads(&self, at: usize) -> bool {
            let (file, last) = self.end(at);
            leads_to_objects(&file, &last)
        }

        /// The first number for a new object, with the last section at `at`.
        fn next(&self, at: usize) -> Option<u32> {
            let (file, last) = self.end(at);
            next_object_number(&file, &last)
        }
    }

    /// A file with object 1, and object 5 at an offset its first section gets wrong.
    fn with_5_astray() -> (File, usize, usize) {
        let mut file = File::default();
        let one = file.add("1 0 obj\n<< >>\nendobj\n");
        file.add("5 0 obj\n(old)\nendobj\n");
        let first = file.table(&[(1, one, 0, 'n'), (5, 3, 0, 'n')], 6, "");
        (file, one, first)
    }

    #[test]
    fn a_newer_entry_of_any_kind_stands_in_for_a_wrong_one() {
        let (file, _, first) = with_5_astray();
        assert!(!file.leads(first));
        let prev = format!("/Prev {first}");

        let (mut file, ..) = with_5_astray();
        let last = file.table(&[(5, 0, 1, 'f')], 6, &prev);
        assert!(file.leads(last), "freed");

        let (mut file, ..) = with_5_astray();
        let five = file.add("5 1 obj\n(new)\nendobj\n");
        let last = file.table(&[(5, five, 1, 'n')], 6, &prev);
        assert!(file.leads(last), "another generation");

        let (mut file, ..) = with_5_astray();
        let six = file.add("6 0 obj\n<< /Type /ObjStm >>\nendobj\n") as u8;
        let data = [2, 6, 0, 1, six, 0];
        let last = file.stream(7, "[1 1 1]", &data, &format!("/Size 8 /Index [5 2] {prev}"));
        assert!(file.leads(last), "in an object stream");
    }

    #[test]
    fn a_table_s_supplement_has_the_objects_it_calls_free() {
        let hybrid = |offset: usize| {
            let mut file = File::default();
            let one = file.add("1 0 obj\n<< >>\nendobj\n");
            let two = file.add("2 0 obj\n()\nendobj\n");
            let data = [1, (two + offset) as u8, 0];
            let supplement = file.stream(3, "[1 1 1]", &data, "/Size 4 /Index [2 1]");
            let entries = [(1, one, 0, 'n'), (2, 0, 0, 'f')];
            let first = file.table(&entries, 4, &format!("/XRefStm {supplement}"));
            // Named again by a later one.
            let last = file.table(&[(1, one, 0, 'n')], 4, &format!("/XRefStm {supplement} /Prev {first}"));
            file.leads(last)
        };
        assert!(hybrid(0));
        assert!(!hybrid(1));
    }

    #[test]
    fn new_objects_are_numbered_past_all_entries_whatever_the_size() {
        let table = |highest, size| {
            let mut file = File::default();
            let entries = [1, 2, highest].map(|n| (n, file.add(&format!("{n} 0 obj\n<< >>\nendobj\n")), 0, 'n'));
            let last = file.table(&entries, size, "");
            assert_eq!(file.leads(last), file.next(last).is_some());
            file.next(last)
        };
        assert_eq!(table(3, 4), Some(4));
        assert_eq!(table(3, 2), Some(4), "too low");
        assert_eq!(table(3, 9), Some(9), "numbers left out");
        assert_eq!(table(MAX_NEXT - 1, 4), Some(MAX_NEXT));
        assert_eq!(table(MAX_NEXT, 4), None, "too few numbers left");
        assert_eq!(table(3, MAX_NEXT + 1), None);

        let mut file = File::default();
        let one = file.add("1 0 obj\n<< >>\nendobj\n");
        file.add("7 0 obj\n(no entry)\nendobj\n8\0 0 obj\n(nor this)\nendobj\n");
        let last = file.table(&[(1, one, 0, 'n')], 2, "");
        assert_eq!(file.next(last), Some(9), "past those in the file");

        // An older section's entries count too.
        let mut file = File::default();
        let one = file.add("1 0 obj\n<< >>\nendobj\n");
        let first = file.table(&[(1, one, 0, 'n'), (7, one, 0, 'f')], 8, "");
        let last = file.table(&[(1, one, 0, 'n')], 2, &format!("/Prev {first}"));
        assert_eq!(file.next(last), Some(8));

        let stream = |rest: &str| {
            let mut file = File::default();
            assert_eq!(file.add("1 0 obj\n<< >>\nendobj\n"), 0);
            let last = file.stream(2, "[1 1 1]", &[0, 0, 0, 1, 0, 0, 1, 21, 0], rest);
            assert_eq!(last, 21);
            file.next(last)
        };
        assert_eq!(stream("/Size 3"), Some(3));
        assert_eq!(stream("/Size 1 /Index [0 3]"), Some(3));
        assert_eq!(stream("/Size 2"), Some(3), "without its own entry");
        assert_eq!(stream("/Size 1"), None, "which hides object 1's entry");
        assert_eq!(stream("/Size 3 /Index [0 1]"), None, "as this does");
        assert_eq!(stream("/Size 4"), Some(4), "more entries than there are, so the objects count");
        assert_eq!(stream("/Size 4 /Of /ObjStm"), None, "nor are all objects found that way");
    }

    #[test]
    fn xref_streams_that_hayro_cant_read_are_damaged() {
        let leads = |w: &str, data: &[u8], rest: &str| {
            let mut file = File::default();
            assert_eq!(file.add("1 0 obj\n<< >>\nendobj\n"), 0);
            let last = file.stream(2, w, data, &format!("/Size 3 {rest}"));
            file.leads(last)
        };
        assert!(leads("[1 1 1]", &[1, 0, 0], "/Index [1 1]"));
        assert!(leads("[0 2 0]", &[0, 0], "/Index [1 1]"), "plain unless it says otherwise");
        assert!(!leads("[1 1 1]", &[3, 0, 0], "/Index [1 1]"), "of an unknown kind");
        assert!(!leads("[1 1 1]", &[1, 0, 0], "/Index [1 1 (bad) 1]"));
        assert!(!leads("[1 1 1]", &[1, 0, 0], "/Index [1 2]"), "more entries than there are");
        assert!(!leads("[1 1 1]", &[2, 9, 0], "/Index [1 1]"), "in an object stream that isn't there");
        assert!(!leads("[1 5 0]", &[1, 0, 0, 0, 0, 0], "/Index [1 1]"));
        assert!(!leads("[2 1 0]", &[0, 1, 0], "/Index [1 1]"));
    }

    #[test]
    fn what_pads_an_xref_stream_hides_nothing() {
        let next = |w: &str, data: &[u8], rest: &str| {
            let mut file = File::default();
            file.add("%PDF-1.7\n");
            assert_eq!(file.add("1 0 obj\n<< >>\nendobj\n"), 9);
            let last = file.stream(2, w, data, rest);
            file.next(last)
        };
        assert_eq!(next("[0 2 0]", b"\0\x09\r\n", "/Size 3 /Index [1 1]"), Some(3));
        assert_eq!(next("[0 2 0]", b"\0\x09\0\0", "/Size 3 /Index [1 1]"), Some(3));
        assert_eq!(next("[0 2 0]", b"\0\x09\0\x09", "/Size 3 /Index [1 1]"), None, "an object's entry");
    }

    #[test]
    fn data_that_hayro_cant_read_isnt_read() {
        let mut file = File::default();
        let one = file.add("1 0 obj\n<< >>\nendobj\n");
        let last = file.table(&[(1, one, 0, 'n')], 2, "");
        assert!(file.leads(last));
        let digit = file.0.windows(10).position(|w| w == b"0000000000").unwrap() + 9;
        file.0[digit] = b'X';
        assert!(!file.leads(last), "an offset that isn't a number");

        let mut file = File::default();
        file.add("1 0 obj\n<< >>\nendobj\n");
        let first = file.stream(2, "[1 1 1]", &[1, 0, 0], "/Index [1 1]");
        let last = file.table(&[(1, 0, 0, 'n')], 3, &format!("/Prev {first}"));
        assert!(!file.leads(last), "an older xref stream without a /Size");
    }

    #[test]
    fn sections_in_a_circle_are_damaged() {
        let mut file = File::default();
        let one = file.add("1 0 obj\n<< >>\nendobj\n");
        let at = file.0.len();
        file.table(&[(1, one, 0, 'n')], 2, &format!("/Prev {at}"));
        assert!(!file.leads(at));
    }
}
