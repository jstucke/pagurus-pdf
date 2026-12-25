# pdfcore

The viewer's PDF backend: `Document` (open, with a password if need be, page sizes, render via `Renderer`, text layer, links
and where they lead in `links`: destinations, or http, https and mailto web addresses; the
outline in `outline`, and whether the document asks to show it; what it allows to change,
`EditRestrictions`: only filling in forms and attaching or removing files if encrypted, where its
permissions allow it, little if certified by a signature; and
whether it may be printed: both from its encryption and `/P` permissions, which `encrypt.rs` reads
once as it opens), `apply_edits`
(the edit list: rotating, deleting, reordering and inserting pages from other PDFs, written as one
incremental update by our own writer in `writer.rs`, ADR 0003; `apply_edits_with_password` for an
encrypted document, whose update `encrypt.rs` encrypts; structural edits flatten the page
tree, `page_tree.rs`; inserted pages' object graphs are copied by `insert.rs`), `prepare_save`
(what a save writes: the document written anew with only what it still uses, as one revision,
once it reads back the same, ADR 0007, or as given if signed, certified, encrypted, carrying
usage rights or damaged; `compact.rs`), `repair` (a damaged document written anew with the objects
its cross-reference data doesn't lead to, before it takes edits, where `Document::damage` says so;
`repair.rs`),
`sign` (signs a document in a new signature field, visible or not, or in an
empty one it has, `Document::empty_signature_fields`, with a `SigningIdentity`, such as `signing::p12::open` reads
from a .p12 file, ADR 0010, as one incremental update; `identity_signer` says who signs with one, `Document::may_sign` says which signatures
the document allows; `signing.rs`),
`Document::form_packets` (a dynamic form's XML packets, which the `xfa` crate reads;
`form_packets.rs`) and `text::TextPage` (glyph boxes → lines → blocks → reading order (XY-cut) →
carets, words, lines, highlight quads, text). The only crate that depends on hayro.

## Checking the text layer: `inspect`

```sh
cargo run --release -p pdfcore --example inspect -- FILE.pdf --compare
cargo run --release -p pdfcore --example inspect -- FILE.pdf --pages 2 --select 2:150,575:560,580
cargo run --release -p pdfcore --example inspect -- FILE.pdf --no-render --compare   # stats, all pages
```

Writes `target/inspect/<file>/page-NNN.png` (render + overlay) and `page-NNN.txt`. Overlay:
light blue = glyph boxes, red = glyphs without Unicode, green = invisible OCR text, thin blue =
lines, orange = numbered blocks, magenta = reading order, yellow = selection (`--select` takes
page points, origin top-left).

`--compare` scores each page against poppler's `pdftotext` (a reference, not ground truth):
*words* = F1 of the word multisets, *order* = longest common word subsequence.

## Checking edits: `check_edits`

```sh
cargo run -p pdfcore --example check_edits
cargo run -p pdfcore --example check_edits -- path/to/saved.pdf ...
```

Without arguments, applies page edits and comment edits (text marks of every kind, set text,
set color, delete, and a combined session) to `fixtures/viewer-test.pdf`,
`fixtures/viewer-test-comments.pdf`, `fixtures/viewer-test-xref-stream.pdf`,
`fixtures/viewer-test-signed.pdf` and `fixtures/viewer-test-certified-comments.pdf`, writes the
results to `target/edits/` (ready to open in other viewers), and runs `qpdf --check` on each: it
must report no errors and no warnings (requires `qpdf` on `PATH`). With file paths, runs
`qpdf --check` on those files (for example, files saved by the viewer). The round-trip tests in
`tests/` run the same check when qpdf is installed.

## Checking signatures: `signatures`

```sh
cargo run -p pdfcore --example signatures -- fixtures/viewer-test-signed*.pdf sample-PDFs/crypto/*.pdf
```

Prints what `Document::signatures` finds in each file: outcome, changed after, signer, whether
the signer is verified, time, certificate, format, page and spot, then its empty signature fields
(`PDF_PASSWORD` opens encrypted ones). `TRUSTED_ISSUERS` and `TRUSTED_SIGNERS` name the files of
trusted certificates, separated by colons. Compare with
`pdfsig FILE` (poppler): "Signature is Valid" is intact, "Digest Mismatch" broken, and "Total
document signed" no change after. pdfsig doesn't check `ETSI.RFC3161` document timestamps, and
accepts a byte range whose gap is wider than `/Contents` (`viewer-test-signed-byterange.pdf`),
which we call broken.

## Results (2026-11-14, local sample PDFs)

| Document | Pages | Unmapped glyphs | Words vs pdftotext | Order vs pdftotext | Text ms/page (median) |
|---|---|---|---|---|---|
| Prince paper, 2 columns | 3 | 0% | 99.9% | 86.5% | 3.3 |
| LaTeX book | 353 | 0% | 99.8% | 98.3% | 2.9 |
| InDesign manual, tables | 48 | 1.85% | 99.1% | 94.4% | 3.0 |
| InDesign manual | 182 | 0.07% | 98.5% | 88.4% | 2.9 |
| Flattened scan | 5 | – | no text layer (needs OCR) | | |

No panics on 591 pages. Rendering at 2x: about 5–45 ms per page.

## Known gaps

- **Tables** are ordered by XY-cut, which splits a two-column table into columns. hayro also
  reports the ruled lines (`draw_path`); using them as row separators should fix it.
- **CFF fonts with a custom encoding and no ToUnicode** come out as U+FFFD; pdftotext recovers
  some via glyph names. The fix belongs in hayro.
- Monospace runs of several spaces collapse to one; letter-spaced headings may gain spaces.
- Glyph boxes use a fixed em box (0.2 descent / 0.8 ascent), not the font's real metrics.
