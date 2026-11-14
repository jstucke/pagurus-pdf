# pdftext-poc

Can [hayro](https://github.com/LaurenzV/hayro) (pure Rust, MIT/Apache) carry a PDF viewer with
browser-quality text selection? This renders pages with hayro and builds our own text layer from
its glyph stream (`src/text.rs`): glyph boxes → lines → blocks → reading order (XY-cut) → caret
hit-testing and range selection.

```sh
cargo run --release -- ../sample-PDFs/example.pdf --compare
cargo run --release -- FILE.pdf --pages 2 --select 2:150,575:560,580   # drag from → to, page points
cargo run --release -- FILE.pdf --no-render --compare                  # stats only, all pages
```

Writes `out/<file>/page-NNN.png` (render + overlay) and `page-NNN.txt`. Overlay: light blue =
glyph boxes, red = glyphs without Unicode, green = invisible OCR text, thin blue = lines,
orange = numbered blocks, magenta = reading order, yellow = selection.

`--compare` scores each page against poppler's `pdftotext` (a reference, not ground truth):
*words* = F1 of the word multisets, *order* = longest common word subsequence.

## Results on sample-PDFs (2026-11-14)

| File | Pages | Unmapped glyphs | Words vs pdftotext | Order vs pdftotext | Text ms/page (median) |
|---|---|---|---|---|---|
| example.pdf (Prince, 2 columns) | 3 | 0% | 99.9% | 86.5% | 3.3 |
| grammar_guide.pdf (LaTeX) | 353 | 0% | 99.8% | 98.3% | 2.9 |
| mb_manual (InDesign, tables) | 48 | 1.85% | 99.1% | 94.4% | 3.0 |
| Samsung_HW-Q950T (InDesign) | 182 | 0.07% | 98.5% | 88.4% | 2.9 |
| Caterpillar Assembly Manual | 5 | – | no text layer (flattened scan, needs OCR) | | |

No panics on 591 pages. Rendering at 2x: ~5–45 ms per page.

## Known gaps

- **Tables** are ordered by XY-cut, which splits a two-column table into columns (Samsung p.134).
  hayro also reports the ruled lines (`draw_path`); using them as row separators should fix it.
- **CFF fonts with a custom encoding and no ToUnicode** come out as U+FFFD; pdftotext recovers
  some via glyph names. Mostly hidden slug text in the motherboard manual. Fix belongs in hayro.
- Monospace runs of several spaces collapse to one; letter-spaced headings may gain spaces.
- Glyph boxes use a fixed em box (0.2 descent / 0.8 ascent), not the font's real metrics.
