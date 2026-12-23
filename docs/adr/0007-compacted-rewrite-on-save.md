# Compacted rewrite on save for unsigned documents

Status: accepted (2026-11-30)

The incremental writer (ADR 0003) only appends, so deleted pages, removed attached files and
deleted comments stay readable in the earlier revision's bytes, along with any older revisions
and leftover objects the file already had. From now on, every save (Ctrl+S or Save As, with or
without edits) of a document that is neither signed nor encrypted writes a full **compacted
rewrite** instead. That rewrite holds only the objects reachable from the trailer's `/Root` and
`/Info`, renumbered 1..n, with each stream's data copied byte for byte. It uses the original's xref kind: plain objects and a
table after a table, and Flate object streams with an xref stream after an xref stream.
`/Info` and the XMP metadata are carried over unchanged, `/ID[0]` is kept, and `/ID[1]` is new.
Signed documents keep the incremental writer, since rewriting them would break their signatures.
Encrypted documents are never compacted: what they take (a filled-in form, attached files, a
signature) is saved as an incremental update (ADR 0003).

Compaction happens only at save time. Each edit still rebuilds the original bytes plus one
incremental update in memory, so edits stay fast and undo across saves keeps working from the
original bytes. Before writing, Save opens the compacted bytes with hayro and compares the page
count, the comment count on each page and the attached file names with the in-memory document.
If they differ, Save writes the incremental bytes instead and says that removed content may
still be recoverable.

## Considered Options

- **Compact only when an edit removed something:** this leaves a file's history alone when a
  comment is only added, but whether removed content really goes would then depend on which
  edits the list holds. One rule is easier to explain and to test.
- **An explicit "Save compacted" command:** readers who delete a page expect it gone, so they
  shouldn't have to know they need a second command for that.
- **Compact on every rebuild:** this would keep "hayro draws exactly the bytes on disk", but
  every edit would pay the cost of a full rewrite on large documents. The check before writing
  covers that gap instead.
- **Always write a plain xref table:** this is simpler, but files whose dictionaries live in
  object streams would grow, sometimes noticeably.

## Consequences

- For unsigned documents, ADR 0003's "untouched objects stay byte for byte" now means their
  stream data only: objects are renumbered, and dictionaries may move into or out of object
  streams.
- The bytes saved for an unsigned document differ from the bytes hayro draws in memory. The
  check before writing, and qpdf in the tests, guard that difference.
- A file's earlier revisions, including those from other tools, are gone after a save. This is
  what makes removal real.
- In an approval-signed document, removed content stays in the signed revision. When the edits
  removed something, the save note says so.
- Files that hayro opens only by rebuilding their xref still take no edits. A compacted rewrite
  could repair them, but that is left for later.
  - 2026-12-23: only those whose last xref section can't be found or read take none, and those whose
    objects an update would lose or replace (`xref_check::next_object_number`). The others do: whoever
    reads the result rebuilds it again, and the rewrite on save repairs it.
  - 2026-12-23: a compacted rewrite now does repair them (`pdfcore::repair`), also of objects that
    the data doesn't lead to, found by a search of our own, once the reader agrees, before the first edit. Asked for where an edit or a save could
    lose objects: the document uses some that no entry names, or that the data hides, or the data
    can't be read and there are object streams. Not for wrong offsets alone, which lose nothing. A
    signed or encrypted document, or one with usage rights, can't be rewritten, so it takes no edits
    then. Without edits, a file that needs a repair is saved as it is.
- 2026-12-02: the rewrite also makes the decrypted copy handed to the print service for an
  encrypted document it couldn't print (`compact::decrypt_to_print`). It is never saved; saving an encrypted
  document still writes its own bytes.
