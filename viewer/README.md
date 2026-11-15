# PDF Viewer (first version)

A native PDF viewer built with [Rune](https://github.com/anomalyco/rune) (UI) and
[hayro](https://github.com/LaurenzV/hayro) (PDF rendering), with our own text layer for selection
(`../pdfcore`).

```sh
cargo run --release -p pdf-viewer -- path/to/file.pdf
cargo run --release -p pdf-viewer               # then Open… or drop a file on the window
```

## What it does

- **Open**: toolbar button / Ctrl+O (desktop file chooser via the XDG portal), drag a PDF onto the
  window, or pass a path on the command line.
- **Read**: pages one under the other, centred; rendered on background threads at the screen's
  resolution, only around the visible pages (images far away are released).
- **Zoom**: Ctrl+wheel or trackpad pinch (about the pointer), Ctrl+= / Ctrl+-, toolbar − / +,
  "Fit width" / Ctrl+0 and "Fit height" (both follow the window; drawn pressed while on). Pages
  stretch during the gesture and re-render sharp once it stops.
- **Navigate**: scroll, PageUp/PageDown, ↑/↓, ←/→ and ‹ › for previous/next page, Home/End.
- **Tools**: the Hand tool pans (the page follows the pointer, stopping at the document's edges);
  the Select tool selects text. Choose with the toolbar's icon buttons or H / V; hold Space for
  the Hand tool until it's released. A middle-button drag pans with either tool. The Select
  tool shows the I-beam only over text lines.
- **Select text** (Select tool): drag (across columns and pages, auto-scrolling past the edge), double-click a
  word, triple-click a line, Shift+click to extend, Ctrl+A for everything, Esc to clear.
- **Copy**: Ctrl+C, in reading order; lines end with a newline, blocks and pages with a blank line.

## Layout

| Path | What |
|---|---|
| `src/main.rs` | App wiring: init and setup, `poll`, keyboard shortcuts |
| `src/state.rs` | `State`, the open document and its pages; opening a file |
| `src/layout.rs` | Page geometry: where pages sit, hit-testing, visible and current page |
| `src/navigation.rs` | Zoom (Fit width, Fit height, steps, Ctrl+wheel) and moving through pages |
| `src/tool.rs` | The Hand and Select tools: choosing one, holding Space, the drag's tool |
| `src/pan.rs` | Panning, and the document's drag handler that picks a pan or a select drag |
| `src/selection.rs` | Carets, the select drag, select all, copy, the Select tool's cursor |
| `src/schedule.rs` | Which pages to render and extract; releasing far pages |
| `src/worker.rs` | Render/text threads; the UI replaces the queue as the view moves |
| `src/view/` | Toolbar, document (pages, highlights, scrolling viewport, cursor), empty state; tool icons |
| `src/tests.rs` | App tests driving the whole viewer headlessly |
| `../pdfcore` | The only crate that knows about hayro: open, page sizes, render, text layer |

## Checking it without a window

```sh
cargo test -p pdf-viewer       # selection, copy, zoom, fit, on fixtures/viewer-test.pdf
target/debug/pdf-viewer file.pdf --snap out.png --at 1          # screenshot after 1 s
target/debug/pdf-viewer file.pdf --script s.json --snap out.png --at 2
```

Headless runs render synchronously, so snapshots are deterministic.

## Known limitations

- Every page is an element; documents with thousands of pages may make layout slow (switch to
  Rune's virtual rows if so).
- One image per page, capped at 8192 px a side: very high zoom on a large page gets soft (needs
  tiles).
- Password-protected PDFs, scanned PDFs without OCR text, forms, links, outlines and annotations
  aren't supported yet.
