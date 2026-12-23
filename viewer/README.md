# Pagurus PDF (first version)

A native PDF viewer built with [Rune](https://github.com/anomalyco/rune) (UI) and
[hayro](https://github.com/LaurenzV/hayro) (PDF rendering), with our own text layer for selection
(`../pdfcore`).

```sh
cargo run --release -p pagurus-pdf -- path/to/file.pdf
cargo run --release -p pagurus-pdf              # then Open… or drop a file on the window
```

## What it does

- **Open**: toolbar button / Ctrl+O (desktop file chooser via the XDG portal), drag a PDF onto the
  window, or pass a path on the command line. A password-protected PDF asks for its user or owner
  password first; Cancel leaves what was open as it was. The password is kept in memory only
  while the document is open.
- **Narrow windows**: groups of toolbar buttons that don't fit move into the More menu (⋯) at
  the toolbar's end, the least needed first (Settings, view modes, fits, Back/Forward, tools, Save As, Print
  and Sign…, Undo/Redo, page buttons, zoom); Sidebar, Open, Save and Mark always stay.
- **Read**: pages one under the other, centered; rendered on background threads at the screen's
  resolution, only around the visible pages (images far away are released).
- **View modes**: the toolbar's Continuous and Single page icon buttons (after the tool buttons;
  the current one drawn pressed). Single page shows one page, centered, and applies Fit page (the
  whole page fits; choosing Single page again gets back to it); ←/→, ‹ ›, PageUp/PageDown and
  Home/End turn the page, ↑/↓ scroll within it and turn it at its edge (↑ lands at the previous
  page's bottom). The wheel scrolls within the page, and a notch more at its edge turns the page (to
  the next page's top, or back to the previous page's bottom); on a page that fits the window
  each notch turns, while on a taller page a fast spin turns one page per pause; touchpad steps add up to about a notch, and coasting never turns. Leaving it turns Fit page into Fit
  width and keeps any other zoom. Switching keeps the page, the spot at the top of the window and
  the selection.
- **Zoom**: Ctrl+wheel or trackpad pinch (about the pointer), Ctrl+= / Ctrl+-, toolbar − / +,
  the Fit width (Ctrl+0) and Fit height icon buttons (both follow the window; drawn pressed while
  on). Pages
  stretch during the gesture and re-render sharp once it stops.
- **Navigate**: scroll, PageUp/PageDown, ↑/↓, ←/→ and ‹ › for previous/next page, Home/End.
- **Back and Forward**: after a jump (a link, an outline entry, Home, End), Alt+Left, the mouse's back button or
  the toolbar's ← go back to exactly where the view was, even after a zoom or view-mode change;
  Alt+Right, the forward button or → go forward again. Scrolling and page turns aren't
  remembered. Browsing the outline is one jump: one Back returns to before it. Up to 100
  places; a new document starts afresh.
- **Outline**: the sidebar button (first in the toolbar) or F9 shows the document's outline on
  the left, 240 points wide to start; dragging its edge makes it 160 to 480 points wide, and
  in a narrow window it takes at most half the window. The pages take the rest, and the fits
  follow. Hidden when a document opens, unless it asks to show its outline; open or closed, and
  the width, stay as another document opens; disabled for a document without one. Entries
  start open or closed as the document says; their triangles open and close them, and a click
  on a title jumps there. In the tree,
  Up/Down move and jump, Right/Left open and close, Home/End and PageUp/PageDown move far, and
  typing jumps to a title; the tree keeps the keys (H, V and Space too) until Esc or a click on
  a page, but F9, Alt+Left/Right and Ctrl+C still work. Titles too long end in "…", with the
  whole title as a tooltip; entries that lead nowhere are dimmed. An entry that leads to a web
  address asks before opening it, as a web link does, on a click, Enter or Space (Ctrl+click
  opens it at once), never on moving onto it with the keys; its tooltip shows the address.
- **Links**: a click on a link to a place in the document, given directly or by name (with either
  tool, Ctrl or not) jumps there at once: the place's top at the window's top, the zoom
  unchanged, sideways only if its left edge is out of view; Single page turns to its page. A drag
  that starts on a link still selects or pans, and a click on one keeps the selection. Over a
  link the pointer is a pointing hand and a tooltip says "Page N"; assistive tech reads "Link to
  page N". A link across lines takes clicks only on its words. Links into other files, to
  programs or to places the document doesn't have look like plain page.
- **Web links**: a click on a link to an http, https or mailto address asks first, in an "Open
  link?" dialog that shows the whole address: Open (Enter) opens it in the system's browser or
  email app (`xdg-open`; Linux only so far), Cancel, Esc or a click outside back out. Ctrl+click
  opens it without asking. Over one, the tooltip shows the address and "Ctrl+click to open";
  assistive tech reads the address, and activating it asks too. Other kinds of address
  (`javascript:`, `file:`, relative ones) make no link. Headless runs only print what they would
  open.
- **A web link that doesn't open**: a toast at the bottom right says why and how to fix it
  (install xdg-utils, choose a default web browser or email app), with Copy link to paste the
  address into a browser by hand and a close button; it goes after 10 s.
- **Tools**: the Hand tool pans (the page follows the pointer, stopping at the document's edges);
  the Select tool selects text. Choose with the toolbar's icon buttons or H / V; hold Space for
  the Hand tool until it's released. A middle-button drag pans with either tool. The Select
  tool shows the I-beam only over text lines.
- **Sign…**: after Print in the toolbar, it lets you choose where the signature
  goes, a bar under the toolbar saying how: drag a box on a page, click an empty signature field, or
  click anywhere else on a page for a signature that doesn't show. Meanwhile links, comments and
  signatures take no clicks; scrolling, zooming and panning with Space or the middle button work.
  Esc or Sign… again leaves it. Where the document can't be signed the button is disabled and says
  why; where it allows signing only its empty fields, the pages take clicks only on those, and if
  none shows, Sign… opens the Signatures tab at the first. Once the place is chosen, the Sign dialog
  asks for the .p12 file, unless there is one from the last signature. If the file doesn't open
  without a password, "Unlock NAME.p12" asks for it in place of the Sign dialog (Unlock or Enter);
  Cancel leads back, where "Unlock…" asks again and "Choose…" takes another file. Once the file is
  open, the Sign dialog shows the certificate and takes a reason, location and contact; "Sign as NAME…" asks where to save the signed copy, which then
  replaces the document in the window. A failure says why in a toast, writes nothing and leaves the
  document with its unsaved changes. `$XDG_CONFIG_HOME/pagurus-pdf/settings.toml`
  (`~/.config/pagurus-pdf/settings.toml`) keeps the file's path, the reason and the location.
- **Settings**: the cogwheel at the toolbar's end or Ctrl+, opens the Settings dialog, also without a
  document. Each change takes effect at once; Close, Enter or Esc closes it. Its one section so far,
  "Signatures", lists the trusted certificates: whom each names, whether it's trusted as an issuer or a
  signer, its issuer and when it expires, and files in the folder that aren't used, with the reason.
  "Import…" takes a `.cer`, `.crt`, `.pem` or `.der` file and asks before trusting its certificate,
  showing what to compare; a CA's is trusted as an issuer's, any other as a signer's. Only the
  certificate is copied, never a private key in the same file. "Import from the system…" lists the
  issuers' certificates added to this computer instead, from the folders of Debian and Ubuntu, Fedora and
  RHEL, Arch and openSUSE, without those the system distrusts, and asks the same about the chosen one
  (Enter or "Import…"); Back or Esc leads back. "Remove" (or Delete in the list, where ↑/↓ and Home/End
  choose) deletes its file; one that holds a private key too is moved up into `trusted-certificates`
  instead, where nothing is trusted.
- **Trust this certificate…**: a button under the details of an intact signature in the Signatures
  tab, if its signer isn't verified and trusting their certificate would verify them (not if it had
  expired at signing or isn't meant for signing, nor for a document timestamp). It asks as an
  import does, Cancel being the default; "Trust" trusts that certificate alone, never as an
  issuer's, even a CA's, and checks the document's signatures again. The Settings list it, and remove it.
- **Select text** (Select tool): drag (across columns and pages, auto-scrolling past the edge), double-click a
  word, triple-click a line, Shift+click to extend, Ctrl+A for everything, Esc to clear.
- **Copy**: Ctrl+C, in reading order; lines end with a newline, blocks and pages with a blank line.
- **Mark text**: the toolbar's Mark button marks the selection with the last kind and color
  (Highlight in yellow at first; its tooltip says which); Mark options beside it, or a
  right-click inside the selection, opens the Mark menu: Highlight, Underline, Squiggly,
  Strike-out, and five colors (a color picked stays for the session). Mark options also opens
  without a selection, to choose the kind and color first; then Mark is one press after
  selecting. Ctrl+H highlights in the
  current color. A mark per page the selection covers, one undo step; the selection clears; the
  author is the OS account's name. Not on encrypted documents, nor on ones whose certifying
  signature forbids comments (the controls say why).

## Layout

| Path | What |
|---|---|
| `src/main.rs` | App wiring: init and setup, `poll`, keyboard shortcuts |
| `src/state.rs` | `State`, the open document and its pages; opening a file |
| `src/history.rs` | Back and Forward: the places jumps left, recorded around each jump; a run of outline jumps as one |
| `src/outline.rs` | The outline in the sidebar: its tree from the document's, showing the sidebar, choosing an entry, the tree's keys |
| `src/sidebar.rs` | The sidebar's width: the reader's within 160..=480, at most half the window, a drag on its grip |
| `src/layout.rs` | Page geometry (per view mode): where pages sit, hit-testing, visible and current page |
| `src/view_mode.rs` | View modes (Continuous, Single page) and switching between them |
| `src/navigation.rs` | Zoom (Fit width, Fit height, Fit page, steps, Ctrl+wheel), jumps, moving through pages, page turns |
| `src/wheel.rs` | The viewport's wheel handler: Ctrl+wheel zoom; in Single page, scrolling within the page and the page turn past its edge |
| `src/tool.rs` | The Hand and Select tools: choosing one, holding Space, the drag's tool |
| `src/password.rs` | Password-protected documents: the one waiting behind the password dialog, trying a password, keeping it in memory; the same dialog asking for the owner password before printing, and for the password of a .p12 file |
| `src/pan.rs` | Panning, and the document's drag handler that picks a pan, a select drag or a place for a signature |
| `src/placing.rs` | Sign… and placing mode: choosing where the signature goes with a box, a click or an empty signature field |
| `src/sign.rs` | The Sign dialog's state and the signed copy: opening the .p12 file, the question about deleted content, Save As, signing, checking and writing the copy, and opening it |
| `src/settings.rs` | The settings file: the last .p12 file, reason and location; read and written as a whole |
| `src/settings_dialog.rs` | The Settings dialog's state: the list of trusted certificates, importing one after a question, from a file or the system, removing one |
| `src/selection.rs` | Carets, the select drag, select all, copy, the Select tool's cursor |
| `src/marks.rs` | Text marks from the selection: the palette, the last kind and color, the Mark menu's state, Ctrl+H, the author and the local time |
| `src/links.rs` | Links: the one under a point, click vs drag on one, following one (a web link asks first) |
| `src/opener.rs` | Opening web addresses: `xdg-open` on a background thread, behind a trait tests replace, which reports failures |
| `src/failure_toast.rs` | The toast about a web address that didn't open: the last failure, its 10 s, Copy link |
| `src/position.rs` | Positions as page points: reading the one under a point, scrolling to one |
| `src/schedule.rs` | Which pages to render and extract; releasing far pages |
| `src/trust_signer.rs` | "Trust this certificate…" in a signature's row: the question, and trusting its signer's certificate |
| `src/system_issuers.rs` | The issuers' certificates added to this computer, by distribution, for the Settings to import from |
| `src/trusted.rs` | The reader's trusted certificates: their files in a folder beside the settings file, read at each signature check and by the Settings dialog, which adds and removes them; `trust_signer.rs` adds a signer's |
| `src/worker.rs` | Render/text threads; the UI replaces the queue as the view moves |
| `src/form.rs` | The form view of a dynamic form (ADR 0008): reading it from the document, its elements' keys and images, its inputs and the form edits they commit (undone by the form state each edit leaves), what it blocks (page, comment and file edits, printing, view modes, tools, page navigation), its zoom and keys |
| `src/view/` | Toolbar, document (pages, highlights, scrolling viewport, cursor), the Mark buttons and menu (`marks.rs`), empty state, the form view (`form.rs`: the template's layouts as Rune's), the sidebar with its grip (`sidebar.rs`) and the outline's tree (`outline.rs`), the "Open link?" dialog and the toast about a link that didn't open (rune-kit, themed in `kit.rs`); the sections of the Settings dialog (`settings.rs`); the toolbar's icons (Phosphor) and its More menu for narrow windows; the file's name is in the window's title, not the toolbar |
| `src/tests.rs` | App tests driving the whole viewer headlessly |
| `../pdfcore` | The only crate that knows about hayro: open, page sizes, render, text layer, links, outline |

## Checking it without a window

```sh
cargo test -p pagurus-pdf      # selection, copy, zoom, fit, view modes, on fixtures/viewer-test.pdf
target/debug/pagurus-pdf file.pdf --snap out.png --at 1          # screenshot after 1 s
target/debug/pagurus-pdf file.pdf --script s.json --snap out.png --at 2
```

Headless runs render synchronously, so snapshots are deterministic.

## Known limitations

- Every page is an element; documents with thousands of pages may make layout slow (switch to
  Rune's virtual rows if so).
- One image per page, capped at 8192 px a side: very high zoom on a large page gets soft (needs
  tiles).
- Editing encrypted PDFs, scanned PDFs without OCR text and filling forms drawn on the pages
  aren't supported yet; dynamic forms are filled in the form view, without their scripts, and a
  save writes their data but not yet their form state (one whose save would change the catalog
  is read-only). Web links open only on Linux; elsewhere
  the toast says so.
