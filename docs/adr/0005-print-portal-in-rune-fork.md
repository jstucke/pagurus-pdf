# Printing through the XDG portal, in our Rune fork

Status: superseded by ADR 0012 (2027-01-02); accepted 2026-11-23

Rune has no print API. On Linux we print through the XDG desktop portal
(`org.freedesktop.portal.Print`): the desktop's own print dialog, then the PDF bytes handed to
CUPS. The portal client goes into our Rune fork (branch `print-portal`), next to Rune's own FileChooser portal client, not into the viewer. Rune
already tracks the window the dialog must be modal over, and has the zbus connection and the
Request/Response handling the file dialog uses. The viewer only sees a `Tx` call and a callback,
and its `Runtime` tests can answer it with a scripted reply as they do file dialogs. The use
case goes upstream as an issue (Rune takes no pull requests).

## Considered Options

- **Portal client in the viewer, calling zbus directly:** no fork change, but the dialog has no
  parent window (it can open behind ours or on another monitor), and we'd duplicate Rune's
  async portal plumbing and its test hooks.
- **Our own print dialog with CUPS over IPP (pure-Rust `ipp` crate):** full control and one look
  everywhere, but printers, options, duplex and paper are ours to build: weeks instead of days,
  and it doesn't work inside Flatpak.
- **Our own dialog and the `lp` command:** a runtime dependency on a command-line tool (CONTRIBUTING.md,
  "Rust only").
- **Rendering pages ourselves and sending images:** matches the screen exactly, but large jobs
  and soft text; CUPS renders the PDF bytes well enough.

## Consequences

- The fork grows by one feature, so it lives at least as long as both this and the close hook
  are missing upstream; each Rune update means rebasing both.
- 2026-11-27: upstream now has the close hook (ADR 0004), so the fork carries printing alone:
  branch `print-portal` (also `print-portal-6bc11e1`) is upstream `dev` 6bc11e1 plus the print
  commits (ec882f6, and a1cd136: `Print` waits 250 ms after the dialog, as GTK's backend
  1.15.1 writes nothing to a file when it comes 2 ms after), which `Cargo.toml` pins. Each Rune
  update rebases those commits. Branch
  `print-portal-2899b3d` keeps the first version (3301c92, on the old close-request base).
- 2026-12-07: the fork also carries the Email portal (`Tx::compose_email`, for a form's
  `mailDoc`), as a third step in the same queue: branch `email-portal` is `print-portal` plus
  44d42e6, 70ed90c and 2d3f672, which `Cargo.toml` pins. Each Rune update rebases it too.
- The portal ignores page ranges (GTK and KDE backends), so `pdfcore` cuts the pages itself.
- Windows and macOS need separate native code later; this choice doesn't carry over.
