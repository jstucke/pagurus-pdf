# A hayro fork with an annotation filter, until upstream has one

Status: accepted (2026-11-16)

hayro draws every annotation that has an appearance stream, and its form-drawing code is
crate-private, so pdfcore can't leave single annotations out. Acrobat saves each reply as a note
with its own appearance stream and no hidden flag, so its replies would show as stray note icons
on the page (a reply to a highlight sits at the highlight's start), while the viewer shows
replies only in the comment card. We add a small setting to hayro that decides per annotation
whether it's drawn, on a branch from hayro's `main` that is also the upstream PR, and depend on
that branch of our fork through `[patch.crates-io]` until a release has it. pdfcore's filter
leaves replies out.

## Considered Options

- **Patch hayro locally only:** the same change without offering it upstream; we'd carry it
  through every hayro update.
- **Accept the stray icons:** they don't react and the reply still shows in its card, but every
  Acrobat-reviewed file would show icons Acrobat itself doesn't draw.

## Consequences

- While the patch is in place, we build on unreleased hayro: `main`'s API can change under us
  (moving from 0.9.0 to `main` on 2026-11-16 changed one `Device` method's arguments; the text
  layer stayed the same on every sample but gained 8 mapped glyphs in one). Drop the patch once
  a hayro release has the setting (or an equivalent).
- The same setting can later hide all comments (a toggle) or leave out note icons that the
  viewer draws itself to honour NoZoom and NoRotate.
