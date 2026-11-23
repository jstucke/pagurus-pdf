//! Attaching files to a document and removing them (see the glossary: Attached file), for
//! [`Edit::AttachFiles`] and [`Edit::RemoveAttachedFile`], which replay through one model of
//! the name tree ([`FileTree`]) so that a file's place means what the document listed.
//!
//! A file to attach ([`NewFile`]) is compressed once, when it's made, so replaying the edit list
//! doesn't compress it again. The update writes each file as an embedded file stream (`/Params`
//! `/Size` and `/ModDate`, no `/Subtype`) and a file specification (`/F`, `/UF`), and the
//! document's `/EmbeddedFiles` name tree anew, flat: the entries already there (kept as they
//! were written, references and all), then the new ones, sorted by key, each new file under a
//! key of its own (`report.pdf (2)` when `report.pdf` is taken), so a second file of a name
//! goes in alongside the first: neither its bytes nor what they read as are taken. The catalog
//! gets `/Names` if it has none.
//!
//! Removing a file writes the tree anew without its entry, and takes its file specification out
//! of the catalog's `/AF` if it's listed there. Its bytes stay in the earlier revision.
//!
//! [`Edit::AttachFiles`]: crate::Edit::AttachFiles
//! [`Edit::RemoveAttachedFile`]: crate::Edit::RemoveAttachedFile

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use hayro::hayro_syntax::object::{MaybeRef, Object, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

use crate::attached_files::{each_entry, listed};
use crate::edit::EditError;
use crate::text_string::{one_line, text_bytes, text_string};
use crate::writer::{Dict, Obj, Update, Value, alloc, current_dict};

/// A file to attach to a document: its name, and its data, compressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    name: String,
    /// Its data, Flate-compressed (zlib).
    compressed: Arc<Vec<u8>>,
    /// Its data's size, in bytes.
    size: u64,
    /// When it was last changed, as a PDF date in UTC.
    modified: Option<String>,
}

impl NewFile {
    /// The file `name` holding `data`, last changed at `modified` if that's known. The name
    /// goes on one line, as attached files are listed; `attachment` if nothing's left. Compresses
    /// `data`, which takes a while for a large file.
    pub fn new(name: &str, data: &[u8], modified: Option<SystemTime>) -> NewFile {
        let name = Some(one_line(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "attachment".into());
        NewFile {
            name,
            compressed: Arc::new(miniz_oxide::deflate::compress_to_vec_zlib(data, 6)),
            size: data.len() as u64,
            modified: modified.and_then(pdf_date),
        }
    }
}

impl NewFile {
    /// The name it's attached under, as the document's attached files list it.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// `time` as a PDF date in UTC (`D:YYYYMMDDHHmmSSZ`); None before 1970 or after 9999.
fn pdf_date(time: SystemTime) -> Option<String> {
    let secs = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's `civil_from_days`).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    if year > 9999 {
        return None;
    }
    let (h, m, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    Some(format!("D:{year:04}{month:02}{day:02}{h:02}{m:02}{s:02}Z"))
}

/// What an entry of the name tree holds.
enum Held<'e> {
    /// A value already in the document, as written there (a reference stays one).
    Written(Value),
    /// A file to attach, written with the update.
    New(&'e NewFile),
}

/// An entry of the `/EmbeddedFiles` name tree as the edits leave it.
struct Entry<'e> {
    /// Its key, as written.
    key: Vec<u8>,
    /// What it names.
    held: Held<'e>,
    /// Is it an attached file the document lists ([`crate::Document::attached_files`])?
    listed: bool,
}

/// The document's `/EmbeddedFiles` name tree as the edits so far leave it: its entries in the
/// order the document lists them, which is the tree's own until an edit changes it, and after
/// that by key, as [`FileTree::write`] writes it.
pub(crate) struct FileTree<'e> {
    entries: Vec<Entry<'e>>,
    /// The file specifications taken out, to take out of the catalog's `/AF` too unless an
    /// entry left still names them.
    removed: HashSet<ObjectIdentifier>,
}

impl<'e> FileTree<'e> {
    /// The name tree of the document whose cross-reference table is `xref`, without entries
    /// that refer to an object the document doesn't have: the update could give a new object
    /// that number, and the entry would lead to it.
    pub(crate) fn read(xref: &XRef) -> FileTree<'e> {
        let mut entries = Vec::new();
        each_entry(xref, |key, value| {
            if let MaybeRef::Ref(r) = &value
                && xref.get::<Object<'_>>((*r).into()).is_none()
            {
                return true;
            }
            let listed = listed(&value, key.as_bytes(), xref);
            entries.push(Entry {
                key: key.as_bytes().to_vec(),
                held: Held::Written(Value::from_hayro(&value)),
                listed,
            });
            true
        });
        FileTree { entries, removed: HashSet::new() }
    }

    /// Adds files `files`, in order, each under a key of its own (see the module's doc).
    /// Nothing changes, not even the order, without any.
    pub(crate) fn attach(&mut self, files: &'e [NewFile]) {
        if files.is_empty() {
            return;
        }
        // A key is taken if its bytes or what they read as are.
        let mut taken: HashSet<String> = self.entries.iter().map(|e| text_string(&e.key)).collect();
        let mut taken_bytes: HashSet<Vec<u8>> = self.entries.iter().map(|e| e.key.clone()).collect();
        for file in files {
            let key = (1..)
                .map(|n| if n == 1 { file.name.clone() } else { format!("{} ({n})", file.name) })
                .find(|k| !taken.contains(k) && !taken_bytes.contains(&text_bytes(k)))
                .expect("a free key");
            taken.insert(key.clone());
            taken_bytes.insert(text_bytes(&key));
            self.entries.push(Entry { key: text_bytes(&key), held: Held::New(file), listed: true });
        }
        self.sort();
    }

    /// Takes out the attached file at `index` in the order the document lists them.
    /// [`EditError::NoSuchFile`] if there's none.
    pub(crate) fn remove(&mut self, index: usize) -> Result<(), EditError> {
        let at = (self.entries.iter().enumerate().filter(|(_, e)| e.listed).nth(index))
            .ok_or(EditError::NoSuchFile(index))?
            .0;
        if let Held::Written(Value::Ref(id)) = self.entries.remove(at).held {
            self.removed.insert(id);
        }
        self.sort();
        Ok(())
    }

    /// In the order the update writes them: by key, entries of the same key in their order.
    fn sort(&mut self) {
        self.entries.sort_by(|a, b| a.key.cmp(&b.key));
    }

    /// Writes the tree into `update`, flat, for the document whose cross-reference table is
    /// `xref`, numbering new objects from `next`, with the new files and without the files taken
    /// out (out of the catalog's `/AF` too). [`EditError::Damaged`] if the document has no
    /// catalog to name them in.
    pub(crate) fn write(mut self, xref: &XRef, next: &mut u32, update: &mut Update) -> Result<(), EditError> {
        for entry in &self.entries {
            if let Held::Written(Value::Ref(id)) = &entry.held {
                self.removed.remove(id);
            }
        }
        let mut names = Vec::new();
        for entry in self.entries {
            let value = match entry.held {
                Held::Written(value) => value,
                Held::New(file) => Value::Ref(write_file(file, next, update)),
            };
            names.extend([Value::String(entry.key), value]);
        }
        let mut tree = Dict::default();
        tree.set(b"Names", Value::Array(names));
        let tree_id = alloc(next);
        update.set(tree_id, Obj::Value(Value::Dict(tree)));
        set_embedded_files(xref, tree_id, update)?;
        drop_from_af(xref, &self.removed, update)
    }
}

/// Writes file `file` into `update` as an embedded file stream and a file specification,
/// numbering them from `next`. Returns the file specification's identifier.
fn write_file(file: &NewFile, next: &mut u32, update: &mut Update) -> ObjectIdentifier {
    let mut params = Dict::default();
    params.set(b"Size", Value::Int(file.size as i64));
    if let Some(date) = &file.modified {
        params.set(b"ModDate", Value::String(date.as_bytes().to_vec()));
    }
    let mut stream = Dict::default();
    stream.set(b"Type", Value::Name(b"EmbeddedFile".to_vec()));
    stream.set(b"Filter", Value::Name(b"FlateDecode".to_vec()));
    stream.set(b"Params", Value::Dict(params));
    let stream_id = alloc(next);
    update.set(stream_id, Obj::Stream { dict: stream, data: file.compressed.to_vec() });
    let mut ef = Dict::default();
    ef.set(b"F", Value::Ref(stream_id));
    ef.set(b"UF", Value::Ref(stream_id));
    let mut spec = Dict::default();
    spec.set(b"Type", Value::Name(b"Filespec".to_vec()));
    // `/F` for readers that only know it: the name, with what isn't ASCII as `_`.
    let ascii: String =
        file.name.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '_' }).collect();
    spec.set(b"F", Value::String(ascii.into_bytes()));
    spec.set(b"UF", Value::String(text_bytes(&file.name)));
    spec.set(b"EF", Value::Dict(ef));
    let spec_id = alloc(next);
    update.set(spec_id, Obj::Value(Value::Dict(spec)));
    spec_id
}

/// Takes file specifications `removed` out of the catalog's `/AF` (associated files), whether
/// the array is in the catalog or an object of its own, as `update` has them so far. An array
/// left empty goes, as `/AF` holds at least one; one of its own stays as it is, in case
/// something else uses it.
fn drop_from_af(xref: &XRef, removed: &HashSet<ObjectIdentifier>, update: &mut Update) -> Result<(), EditError> {
    if removed.is_empty() {
        return Ok(());
    }
    let keep = |items: &[Value]| -> Option<Vec<Value>> {
        let kept: Vec<Value> =
            items.iter().filter(|v| !matches!(v, Value::Ref(id) if removed.contains(id))).cloned().collect();
        (kept.len() != items.len()).then_some(kept)
    };
    let root = xref.root_id();
    let mut catalog = current_dict(update, xref, root).ok_or(EditError::Damaged)?;
    let (kept, own) = match catalog.get(b"AF") {
        Some(Value::Array(items)) => (keep(items), None),
        Some(&Value::Ref(id)) => {
            let current = match update.get(id) {
                Some(Obj::Value(v)) => Some(v.clone()),
                Some(_) => None,
                None => xref.get::<Object<'_>>(id).map(|o| Value::from_object(&o)),
            };
            match current {
                Some(Value::Array(items)) => (keep(&items), Some(id)),
                _ => (None, None),
            }
        }
        _ => (None, None),
    };
    match (kept, own) {
        (None, _) => {}
        (Some(kept), Some(id)) if !kept.is_empty() => update.set(id, Obj::Value(Value::Array(kept))),
        (Some(kept), None) if !kept.is_empty() => {
            catalog.set(b"AF", Value::Array(kept));
            update.set(root, Obj::Value(Value::Dict(catalog)));
        }
        (Some(_), _) => {
            catalog.remove(b"AF");
            update.set(root, Obj::Value(Value::Dict(catalog)));
        }
    }
    Ok(())
}

/// Points the catalog's `/Names /EmbeddedFiles` at `tree`: in the `/Names` object if it's one
/// of its own, else in the catalog, which gets `/Names` if it has none. The catalog and `/Names`
/// as `update` has them so far, if it has them.
fn set_embedded_files(xref: &XRef, tree: ObjectIdentifier, update: &mut Update) -> Result<(), EditError> {
    let root = xref.root_id();
    let mut catalog = current_dict(update, xref, root).ok_or(EditError::Damaged)?;
    if let Some(&Value::Ref(id)) = catalog.get(b"Names")
        && let Some(mut names) = current_dict(update, xref, id)
    {
        names.set(b"EmbeddedFiles", Value::Ref(tree));
        update.set(id, Obj::Value(Value::Dict(names)));
        return Ok(());
    }
    let mut names = match catalog.get(b"Names") {
        Some(Value::Dict(d)) => d.clone(),
        _ => Dict::default(),
    };
    names.set(b"EmbeddedFiles", Value::Ref(tree));
    catalog.set(b"Names", Value::Dict(names));
    update.set(root, Obj::Value(Value::Dict(catalog)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pdf_dates_are_utc_civil_dates() {
        let at = |secs| pdf_date(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0).as_deref(), Some("D:19700101000000Z"));
        assert_eq!(at(1_794_834_180).as_deref(), Some("D:20261116130300Z"));
        assert_eq!(at(951_782_400).as_deref(), Some("D:20000229000000Z"), "a leap day");
        assert_eq!(pdf_date(UNIX_EPOCH - Duration::from_secs(1)), None);
        assert_eq!(at(253_402_300_799).as_deref(), Some("D:99991231235959Z"));
        assert_eq!(at(253_402_300_800), None, "a year of five digits isn't a PDF date");
    }

    #[test]
    fn a_file_is_written_with_the_data_compressed_when_it_was_made() {
        let data = b"the same data, the same data, the same data";
        let mut file = NewFile::new("a.txt", data, None);
        // Another compression of the same data: replaying the edit must write this one.
        let other = miniz_oxide::deflate::compress_to_vec_zlib(data, 1);
        assert_ne!(*file.compressed, other);
        file.compressed = Arc::new(other.clone());
        let base = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf")).unwrap();
        let out = crate::apply_edits(&Arc::new(base), &[crate::Edit::AttachFiles { files: vec![file] }]).unwrap();
        assert!(out.windows(other.len()).any(|w| w == other), "the bytes the edit holds");
        let doc = crate::Document::open(out).unwrap();
        assert_eq!(doc.attached_file_data(0).as_deref(), Some(&data[..]));
    }

    #[test]
    fn the_embedded_file_is_named_under_ef_by_both_f_and_uf() {
        let base = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test.pdf")).unwrap();
        let file = NewFile::new("Zoë.txt", b"z", None);
        let out =
            crate::apply_edits(&Arc::new(base.clone()), &[crate::Edit::AttachFiles { files: vec![file] }]).unwrap();
        let tail = String::from_utf8_lossy(&out[base.len()..]).into_owned();
        let ef = &tail[tail.find("/EF").expect("an /EF")..];
        let ef = &ef[..ef.find(">>").unwrap()];
        assert!(ef.contains("/F ") && ef.contains("/UF "), "{ef}");
    }
}
