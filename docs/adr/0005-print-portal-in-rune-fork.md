# Printing through the XDG portal, in our Rune fork

Status: accepted (2026-11-23)

Rune has no print API. On Linux we print through the XDG desktop portal
(`org.freedesktop.portal.Print`): the desktop's own print dialog, then the PDF bytes handed to
CUPS. The portal client goes into our Rune fork (now branch `print-portal-6bc11e1`, see the last
consequence), next to Rune's own FileChooser portal client, not into the viewer. Rune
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
- **Our own dialog and the `lp` command:** a runtime dependency on a command-line tool (README,
  "Goals").
- **Rendering pages ourselves and sending images:** matches the screen exactly, but large jobs
  and soft text; CUPS renders the PDF bytes well enough.

## Consequences

- The fork grows by one feature, so it lives at least as long as both this and the close hook
  are missing upstream; each Rune update means rebasing both.
- 2026-11-27: upstream now has the close hook (ADR 0004), so the fork carries printing alone:
  branch `print-portal-6bc11e1` is upstream `dev` 6bc11e1 plus the print commit (ec882f6), which
  `Cargo.toml` pins. Each Rune update rebases that one commit. Branch `print-portal` keeps the
  first version (3301c92, on the old close-request base) for older commits.
- The portal ignores page ranges (GTK and KDE backends), so `pdfcore` cuts the pages itself.
- Windows and macOS need separate native code later; this choice doesn't carry over.
