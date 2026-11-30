# Own incremental PDF writer on hayro-syntax

Status: accepted (2026-11-21)

Editing PDFs (page operations in step 5, comments in step 7, and later forms and signatures)
needs a way to write changes without disturbing untouched objects or breaking existing
signatures. Rather than adding `lopdf` or `hayro-write`, `pdfcore` implements its own
incremental writer directly on `hayro-syntax`: it appends new objects and new versions of
modified objects, followed by an xref section matching the base file's kind (traditional xref
table after a table, xref stream after a stream) with `/Prev` pointing to the prior xref.

## Considered Options

- **`lopdf`:** brings a second PDF parser and object model alongside `hayro-syntax`, rewrites
  objects on save, and has historically struggled with incremental updates and modern xref
  streams.
- **`hayro-write`:** copies pages cleanly, but drops forms and annotations and is lossy for
  document-level structures.

## Consequences

- Every edit builds the original file bytes plus one incremental update in memory, so `hayro`
  renders the exact bytes other viewers will see, and saving writes one revision per save.
- Untouched objects (content streams, fonts, images, existing signatures) stay byte-for-byte
  intact.
- Deleted pages and comments remain in the earlier revision's bytes on disk (unreferenced from
  `/Pages` or `/Annots`). For unsigned documents, a save writes a compacted rewrite instead
  (ADR 0007), so this holds only for signed ones.
- Merging/inserting another PDF imports each copied page's reachable object graph with
  renumbered object IDs into the incremental update.
- Encrypted documents take no edits (writing encrypted objects isn't supported). The one
  exception is printing (ADR 0005): the update that cuts out the chosen pages holds only page
  tree nodes, with no strings or streams, so nothing in it needs encrypting. The writer takes it
  on an encrypted base (`append_plain`, which refuses an update holding either) and carries the
  base's `/Encrypt`, and its `/ID` (which the file key comes from) exactly as it was, into its
  trailer.
