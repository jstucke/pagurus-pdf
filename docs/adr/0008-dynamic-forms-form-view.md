# Dynamic forms: a form view, form scripts in Boa, and saving beside unchanged usage rights

Status: accepted (2026-12-04)

The roadmap said dynamic XFA forms (`/NeedsRendering true`) would not be supported: we'd show a
message instead of the stored "Please wait…" placeholder page. This ADR reverses that for forms
that stay within a known subset of XFA: the one used by the travel-expense form analyzed in
`sample-PDFs/XFA-test/` and by `Beispiel_Projekt_2018.pdf`. We support them in three parts:

- **A form view instead of pages.** We build the view from the form's template with our own
  controls. It follows the template's flow (`tb`, `lr-tb`, `table`/`row`, fixed boxes with
  x/y children) and widths, but has no page breaks and no borders. (Since 2026-12-07 text
  takes its font's color, fields and buttons their fill, and fields that can be filled in
  Reader's light blue.) It doesn't try to match what Adobe Reader draws, because the people
  the form goes to open it in Reader, and Reader lays it out itself.
- **The form's own JavaScript, run in Boa** (a pure-Rust engine, so it meets the Rust-only
  rule). Boa gets a minimal XFA object model with only the API these forms call. An unknown
  call fails that script alone, and the error goes to the log.
- **FormCalc arithmetic, evaluated in Rust** (since 2026-12-07): numbers, strings, `+ - * /`,
  unary minus, parentheses, references and assignments to them, with FormCalc's rule that an
  empty field counts as 0. That's what Designer writes for calculated totals. A FormCalc script
  that doesn't parse into this subset puts the form outside the subset, so no form shows wrong
  totals silently.
- **Saving writes only the `datasets` and `form` packets** in an incremental update on the
  unchanged original. The form packet's checksum is Base64(SHA-1(N(template) || N(datasets))),
  where N is PDFium's XML normalization. We worked it out by experiment and checked it on
  three forms from two template versions. Adobe Reader accepts it. The template, the catalog and
  the usage-rights signature (`/Perms /UR3`) are never changed. A document with usage rights
  counts as signed, so it is never compacted (ADR 0007).

A form that uses anything outside the subset gets the "not supported" message, as before. We
don't fill it partly, because that could save wrong data or a form state Reader rejects.

## Considered Options

- **Our own XFA layout engine that draws Reader-like pages:** this is the costliest part of XFA,
  and since the fonts aren't embedded, the page breaks would never match Reader's.
- **Implementing the rules of one form in Rust:** cheaper for the first form, but it helps no
  other form, and it duplicates logic the file already carries.
- **Translating FormCalc to JavaScript:** their rules differ (an empty operand counts as 0, `+`
  never joins strings, `;` starts a comment), so the translation would need a runtime of its
  own; a small evaluator for the subset is simpler.
- **No scripts (the reader shows and hides sections by hand):** sections and table rows would
  be wrong whenever the reader forgets one, and Reader would then show a different form.
- **Changing the template (for example, binding fields or adding a script that sets
  visibility):** Reader then either refuses to save (when the usage rights are removed) or
  turns off the form's scripts (when they're kept). We tested both.

## Consequences

- A document with usage rights is saved incrementally from now on, also outside forms. Before
  this, a compacted rewrite broke its usage rights.
- A form shown in the form view can be filled in, and files can be attached to it and removed,
  saved with its data in the same incremental update. Its pages and comments are read-only, and
  printing is disabled, because it would print only the placeholder page. (Attached files were
  read-only too at first; the forms people get to fill in may ask for receipts to be attached,
  and with usage rights Reader checks later revisions against what `/EF` grants.)
- An encrypted form (as `Beispiel_Projekt_2018.pdf`, with an empty user password) can be filled
  in where its permissions allow it (`/P` bit 6, or bit 9 from revision 3) or its owner password
  opened it. The packets are encrypted as the rest of the file, with the key from the password
  that opened it (ADR 0003), and it is never compacted. Files can be attached to and removed
  from an encrypted document likewise, where its permissions allow changing it (`/P` bit 4) or
  its owner password opened it: the embedded file streams are encrypted with the `/EFF` crypt
  filter where the encryption names one, and their strings as any other. Where `/EFF` encrypts
  otherwise than `/StmF`, files stay read-only: hayro reads every stream by `/StmF`, so it
  couldn't read a file written back.
- The checksum normalization isn't documented by Adobe. If Reader rejects a checksum, it
  silently drops the form state (visibility, table rows, fields without a data binding), but
  the data is kept.
- Boa adds to the binary size and compile time.
