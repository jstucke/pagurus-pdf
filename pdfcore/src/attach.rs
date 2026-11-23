//! Attaching files to a document (see the glossary: Attached file), for [`Edit::AttachFiles`].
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
//! [`Edit::AttachFiles`]: crate::Edit::AttachFiles

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::hayro_syntax::xref::XRef;

use crate::attached_files::each_entry;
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

/// Writes into `update` files `files`, in order, attached to the document whose
/// cross-reference table is `xref`, numbering new objects from `next` (see the module's doc).
/// [`EditError::Damaged`] if the document has no catalog to name them in.
pub(crate) fn attach(xref: &XRef, files: &[&NewFile], next: &mut u32, update: &mut Update) -> Result<(), EditError> {
    if files.is_empty() {
        return Ok(());
    }
    let mut entries: Vec<(Vec<u8>, Value)> = Vec::new();
    each_entry(xref, |key, value| {
        entries.push((key.as_bytes().to_vec(), Value::from_hayro(&value)));
        true
    });
    // A key is taken if its bytes or what they read as are.
    let mut taken: HashSet<String> = entries.iter().map(|(k, _)| text_string(k)).collect();
    let mut taken_bytes: HashSet<Vec<u8>> = entries.iter().map(|(k, _)| k.clone()).collect();
    for file in files {
        let key = (1..)
            .map(|n| if n == 1 { file.name.clone() } else { format!("{} ({n})", file.name) })
            .find(|k| !taken.contains(k) && !taken_bytes.contains(&text_bytes(k)))
            .expect("a free key");
        taken.insert(key.clone());
        taken_bytes.insert(text_bytes(&key));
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
        entries.push((text_bytes(&key), Value::Ref(spec_id)));
    }
    // Stable, so entries of the same key keep their order.
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let names = entries.into_iter().flat_map(|(k, v)| [Value::String(k), v]).collect();
    let mut tree = Dict::default();
    tree.set(b"Names", Value::Array(names));
    let tree_id = alloc(next);
    update.set(tree_id, Obj::Value(Value::Dict(tree)));
    set_embedded_files(xref, tree_id, update)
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
