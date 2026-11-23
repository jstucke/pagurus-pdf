//! Attached files (see the glossary): the files the document as a whole carries, listed in the
//! catalog's `/Names /EmbeddedFiles` name tree. Only what describes them is read (name,
//! description, size, date), never their bytes.

use std::collections::HashSet;
use std::fmt;

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Object, ObjectIdentifier, Stream, String as PdfString};
use hayro::hayro_syntax::xref::XRef;

use crate::comments::Date;
use crate::links::MAX_TREE_DEPTH;
use crate::restrictions::dicts;
use crate::text_string::{one_line, text_entry, text_string};

/// A file the document carries, as its file specification describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct AttachedFile {
    /// Its name, on one line: the file specification's `/UF`, else its `/F`, else its key in the
    /// name tree.
    pub name: String,
    /// What the document says about it (`/Desc`), on one line, if anything.
    pub description: Option<String>,
    /// Its size, if the document says (the embedded file's `/Params /Size`).
    pub size: Option<FileSize>,
    /// When it was last changed (the embedded file's `/Params /ModDate`), if the document says.
    pub modified: Option<Date>,
}

/// A file's size in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileSize(pub u64);

impl fmt::Display for FileSize {
    /// Rounded, in B, KB or MB (1024 to the next): "12 KB".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const KB: u64 = 1024;
        const MB: u64 = KB * KB;
        // Kilobytes up to what rounds to 1023 KB: 1024 KB is 1 MB.
        let (unit, name) = match self.0 {
            0..KB => (1, "B"),
            size if size < MB - KB / 2 => (KB, "KB"),
            _ => (MB, "MB"),
        };
        write!(f, "{} {name}", (self.0 as f64 / unit as f64).round())
    }
}

/// Every attached file of the document whose cross-reference table is `xref`, in the name
/// tree's order.
pub(crate) fn read(xref: &XRef) -> Vec<AttachedFile> {
    let mut out = Vec::new();
    let names = xref.get::<Dict<'_>>(xref.root_id()).and_then(|c| c.get::<Dict<'_>>(b"Names"));
    if let Some(names) = names
        && let Some(root) = names.get::<Dict<'_>>(b"EmbeddedFiles")
    {
        let id = names.get_ref(b"EmbeddedFiles").map(|r| ObjectIdentifier::new(r.obj_number, r.gen_number));
        leaves(&root, id, xref, 0, &mut HashSet::new(), &mut out);
    }
    out
}

/// The files in the name tree under `node` (object `id`, if it's an object of its own), `depth`
/// levels down, added to `out`: a leaf's `/Names` pairs, then its `/Kids`' in order, skipping
/// entries that lead nowhere. `seen` holds the nodes already read, so a tree that loops ends.
/// (A node inside another has its enclosing object's `obj_id`, so only references count.)
fn leaves(
    node: &Dict<'_>,
    id: Option<ObjectIdentifier>,
    xref: &XRef,
    depth: usize,
    seen: &mut HashSet<ObjectIdentifier>,
    out: &mut Vec<AttachedFile>,
) {
    if depth > MAX_TREE_DEPTH || id.is_some_and(|id| !seen.insert(id)) {
        return;
    }
    if let Some(names) = node.get::<Array<'_>>(b"Names") {
        // Raw, as hayro's resolving iterator ends at a reference to nothing.
        let mut pairs = names.raw_iter();
        while let (Some(key), Some(value)) = (pairs.next(), pairs.next()) {
            let MaybeRef::NotRef(Object::String(key)) = key else { continue };
            let value = match value {
                MaybeRef::Ref(r) => xref.get::<Object<'_>>(r.into()),
                MaybeRef::NotRef(v) => Some(v),
            };
            out.extend(value.and_then(|v| attached_file(v, text_string(key.as_bytes()))));
        }
    }
    if let Some(kids) = node.get::<Array<'_>>(b"Kids") {
        for (id, kid) in dicts(kids, xref) {
            leaves(&kid, id, xref, depth + 1, seen, out);
        }
    }
}

/// The file the name tree's value `value` describes, under key `key`: a file specification, or
/// just a file's name. None if it has no name, nor a key that isn't blank.
fn attached_file(value: Object<'_>, key: String) -> Option<AttachedFile> {
    let key = Some(key.trim().to_string()).filter(|k| !k.is_empty());
    let fs = match value {
        Object::Dict(fs) => fs,
        Object::String(name) => {
            let name = text_string(name.as_bytes()).trim().to_string();
            let name = Some(name).filter(|n| !n.is_empty()).or(key)?;
            return Some(AttachedFile { name: one_line(&name), description: None, size: None, modified: None });
        }
        _ => return None,
    };
    let params = embedded_file(&fs).and_then(|f| f.dict().get::<Dict<'_>>(b"Params"));
    let modified = params.and_then(|p| Date::parse(&text_string(p.get::<PdfString<'_>>(b"ModDate")?.as_bytes())));
    Some(AttachedFile {
        name: one_line(&file_name(&fs).or(key)?),
        description: text_entry(&fs, b"Desc").map(|d| one_line(&d)),
        size: file_size(&fs),
        modified,
    })
}

/// The name file specification `fs` gives its file: its `/UF`, else its `/F`.
pub(crate) fn file_name(fs: &Dict<'_>) -> Option<String> {
    text_entry(fs, b"UF").or_else(|| text_entry(fs, b"F"))
}

/// The size of the file file specification `fs` carries, if it says (`/Params /Size`). Only the
/// embedded file's dictionary is read, never its data.
pub(crate) fn file_size(fs: &Dict<'_>) -> Option<FileSize> {
    let size = embedded_file(fs)?.dict().get::<Dict<'_>>(b"Params")?.get::<i64>(b"Size")?;
    u64::try_from(size).ok().map(FileSize)
}

/// The embedded file stream of file specification `fs` (`/EF /F`, else `/EF /UF`).
fn embedded_file<'a>(fs: &Dict<'a>) -> Option<Stream<'a>> {
    let ef = fs.get::<Dict<'a>>(b"EF")?;
    ef.get::<Stream<'a>>(b"F").or_else(|| ef.get::<Stream<'a>>(b"UF"))
}

#[cfg(test)]
mod tests {
    use super::FileSize;
    use crate::Document;
    use crate::links::tests::{pdf_with, utf16};

    /// A document whose `/EmbeddedFiles` name tree's root is object 7, `objects` being objects
    /// 7, 8, ...; `catalog` adds entries to the catalog.
    fn with_tree(catalog: &str, objects: &[&str]) -> Document {
        pdf_with(&format!("/Names << /EmbeddedFiles 7 0 R >> {catalog}"), objects, &[] as &[&str], 0)
    }

    /// Each file as "name | size | description | date", "-" for what it lacks.
    fn rows(doc: &Document) -> Vec<String> {
        let opt = |v: Option<String>| v.unwrap_or_else(|| "-".into());
        doc.attached_files()
            .iter()
            .map(|f| {
                format!(
                    "{} | {} | {} | {}",
                    f.name,
                    opt(f.size.map(|s| s.to_string())),
                    opt(f.description.clone()),
                    opt(f.modified.map(|d| d.to_string()))
                )
            })
            .collect()
    }

    #[test]
    fn a_flat_tree_gives_each_files_name_size_description_and_date() {
        let zoe = utf16("Zoë.txt");
        let doc = with_tree(
            "",
            &[
                "<< /Names [(b) 8 0 R (a) 10 0 R] >>",
                "<< /Type /Filespec /F (budget.xlsx) /Desc (Next year's budget) /EF << /F 9 0 R >> >>",
                "<< /Type /EmbeddedFile /Params << /Size 12345 /ModDate (D:20261116140300+01'00') >> /Length 0 >>\nstream\n\nendstream",
                &format!("<< /Type /Filespec /F (Zoe.txt) /UF {zoe} >>"),
            ],
        );
        assert_eq!(
            rows(&doc),
            ["budget.xlsx | 12 KB | Next year's budget | 2026-11-16 14:03", "Zoë.txt | - | - | -"],
            "in the tree's order; /UF before /F"
        );
    }

    #[test]
    fn a_nested_tree_gives_its_leaves_files_in_order_and_ends_if_it_loops() {
        let doc = with_tree(
            "",
            &[
                "<< /Kids [8 0 R 9 0 R] >>",
                "<< /Limits [(a) (b)] /Names [(a) << /F (one.txt) >> (b) << /F (two.txt) >>] >>",
                "<< /Limits [(c) (d)] /Kids [10 0 R 7 0 R] >>",
                // Two files of the same name, under different keys.
                "<< /Limits [(c) (d)] /Names [(c) << /F (two.txt) >> (d) << /F (three.txt) >>] >>",
            ],
        );
        let names: Vec<String> = doc.attached_files().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["one.txt", "two.txt", "two.txt", "three.txt"]);
    }

    #[test]
    fn a_file_without_a_name_takes_its_key_and_a_bare_name_is_a_file() {
        let doc = with_tree(
            "",
            &["<< /Names [(key.txt) << /Desc (No name) >> (other) (bare.txt) 42 << /F (skipped.txt) >> (none) 5] >>"],
        );
        let names: Vec<String> = doc.attached_files().into_iter().map(|f| f.name).collect();
        // A key that isn't a string, and a value that isn't a file, are skipped.
        assert_eq!(names, ["key.txt", "bare.txt"]);
    }

    #[test]
    fn a_size_or_date_the_document_gets_wrong_is_left_out() {
        let file = |params: &str| {
            let stream = format!("<< /Params << {params} >> /Length 0 >>\nstream\n\nendstream");
            let doc = with_tree("", &["<< /Names [(a) << /F (a.txt) /EF << /F 8 0 R >> >>] >>", &stream]);
            doc.attached_files().remove(0)
        };
        assert_eq!(file("/Size -1 /ModDate (yesterday)").size, None);
        assert_eq!(file("/Size -1 /ModDate (yesterday)").modified, None);
        assert_eq!(file("/Size 1536").size, Some(FileSize(1536)));
        assert_eq!(FileSize(1536).to_string(), "2 KB");
    }

    #[test]
    fn a_document_without_attached_files_has_none_and_page_mode_use_attachments_asks_for_them() {
        let none = pdf_with("", &[], &[] as &[&str], 0);
        assert!(none.attached_files().is_empty());
        assert!(!none.opens_with_attached_files());
        assert!(pdf_with("/PageMode /UseAttachments", &[], &[] as &[&str], 0).opens_with_attached_files());
        assert!(!pdf_with("/PageMode /UseOutlines", &[], &[] as &[&str], 0).opens_with_attached_files());
    }

    #[test]
    fn direct_kids_are_read_and_entries_that_lead_nowhere_skipped() {
        let doc = with_tree(
            "",
            &[
                // Kids written inside their parent, one leading nowhere, one not a node.
                "<< /Kids [<< /Names [(a) << /F (one.txt) >>] >> 99 0 R 5 << /Names [(b) << /F (two.txt) >>] >> 8 0 R] >>",
                // A pair whose file leads nowhere, and a key that's blank.
                "<< /Names [(c) 99 0 R (d) << /F (three.txt) >> (  ) << /Desc (No name at all) >> (e) << /F (four.txt) >>] >>",
            ],
        );
        let names: Vec<String> = doc.attached_files().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["one.txt", "two.txt", "three.txt", "four.txt"]);
    }

    #[test]
    fn names_and_descriptions_are_on_one_line() {
        let doc = with_tree("", &["<< /Names [(a) << /F (two\\nparts.txt) /Desc (Two\r\nlines\tand a tab) >>] >>"]);
        let file = doc.attached_files().remove(0);
        assert_eq!((file.name.as_str(), file.description.as_deref()), ("two parts.txt", Some("Two lines and a tab")));
    }

    /// The fixture document `name`, made by `make_fixture`.
    fn fixture(name: &str) -> Document {
        let bytes =
            std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name)).unwrap();
        Document::open(std::sync::Arc::new(bytes)).unwrap()
    }

    #[test]
    fn the_fixtures_files_come_from_its_whole_tree_and_nothing_else() {
        let doc = fixture("viewer-test-attached-files.pdf");
        assert_eq!(
            rows(&doc),
            [
                "Summary.txt | - | What the report found, in one page. | -",
                "broken.bin | 64 B | Its data can't be decoded. | -",
                "budget.xlsx | 2 KB | Next year's budget, for the meeting. | 2026-11-16 14:03",
                "Zoë's notes.txt | - | - | -",
                "report.pdf | 14 B | First draft | 2026-11-01",
                "report.pdf | 14 B | Final | 2026-11-20",
            ],
            "not the page's own file, nor the related files"
        );
        assert!(!doc.opens_with_attached_files());
        let asks = fixture("viewer-test-attached-files-open.pdf");
        assert!(asks.opens_with_attached_files());
        assert_eq!(rows(&asks), ["readme.txt | 14 B | - | -"]);
        assert!(fixture("viewer-test.pdf").attached_files().is_empty());
    }
}
