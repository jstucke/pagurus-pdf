<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/pagurus-pdf-logo-dark.svg">
  <img src="assets/pagurus-pdf-logo.svg" alt="Pagurus PDF" width="420">
</picture>

A fast, native PDF viewer for Linux, written purely in Rust: view, comment on and organize PDFs.

![Pagurus PDF with the page thumbnails open, a highlight, and a text selection that runs down the first column and on into the second](docs/screenshot.png)

## Features

- **Opening** a PDF from the toolbar (Ctrl+O), by dropping it on the window, or from the command
  line.
- **Text selection that follows the reading order**: across columns and pages; double-click a
  word, triple-click a line, Shift+click to extend, Ctrl+A for everything; copy with line and
  paragraph breaks intact.
- **Comments**: highlight, underline, squiggly and strike-out marks in five colors; read
  comments and their replies; add, edit, recolor and delete comments; list them all in the
  sidebar, page by page, jump to them from there with a click or the arrow keys, and edit,
  recolor or delete them there too.
- **Organize pages**: thumbnails; rotate, delete and reorder pages (drag or keys); insert pages
  from other PDFs.
- **Attached files**: list, save a copy, add and remove.
- **Signatures**: each signature and document timestamp is checked in the background as a document
  opens and after each save: whether it's unchanged since signing (intact), broken, or why it can't
  be checked, whether the document was changed after it, and whether a certificate you trust verifies
  its signer. A bar above a signed document sums it up (who signed, whether the document is
  unchanged since, and whether the signers are verified; or that a signature is broken), in green if
  all is good, and opens the sidebar's list of them, oldest first, with the signer or
  timestamp service and the time; one opens to its details (through which certificate its signer is
  verified or why not, what the signer entered, whose clock the time is, the certificate, the
  format) and jumps to its spot on the page. A signature's spot on the
  page shows its signer and result on hover and opens its details on a click. Empty signature fields
  are listed after the signatures, and show on hover over their spots on the page, with the reason
  where the document doesn't allow signing in them.
- **Trusted certificates**: import the certificate (PEM or DER, one in a file) of an issuer you
  trust, such as your organization's root, in the Settings (the cogwheel, or Ctrl+,), and everyone
  with a certificate issued under it is a verified signer; or a single signer's, which verifies that
  signer alone. "Import from the system…" lists the issuers' certificates added to this computer
  (not those that came with the system) to import one from there; none is trusted until you do. A
  signer's you can also trust from their signature: "Trust this certificate…" in the details of an
  intact signature whose signer isn't verified, where that would verify them; it's never trusted as
  an issuer's then. Before a certificate is trusted, its fingerprint shows, to compare with the one
  the issuer published, or with the signer. The Settings list the certificates and remove them
  again, and the open document's signatures follow at once. The check is offline, and asks whether
  the certificates were valid when the document was signed. They're kept as files in
  `~/.config/pagurus-pdf/trusted-certificates` (or under `$XDG_CONFIG_HOME`), in `issuers` and
  `signers`, where you can put some by hand too.
- **Signing** with a signing identity from a .p12 or .pfx file (a certificate with its key): "Sign…" in the toolbar lets you choose where the
  signature goes (a box you drag on a page, an empty signature field, or a click for one that
  doesn't show), then asks for the file and, in a dialog of its own, its password, if it has one,
  shows the certificate, with a warning if it isn't valid today, and takes a reason, location and
  contact. The signed copy is saved as a new file, with
  every change made so far, checked before it's written, and opens in the window; the original stays
  as it was. If content you deleted could still be recovered from the signed copy, it asks first.
  The file's path, the reason and the location are remembered for the next signature, the password
  never.
- **Navigation**: the document's outline in the sidebar (which F9 shows and hides), links (web links
  ask before opening), ←/→ for the previous and next page, Home and End for the first and last, Back
  and Forward after a jump (Alt+Left and Alt+Right, or the mouse's buttons).
- **Tools**: the Select tool (V) selects text, the Hand tool (H, or Space while it's held) moves the
  page along with the pointer, as a drag with the middle button always does.
- **Views**: continuous or single page, fit width (Ctrl+0), height or page, zoom with Ctrl+wheel or
  Ctrl+= and Ctrl+-, scroll bars shown whenever the pages don't fit the window. In a narrow window,
  toolbar buttons that don't fit move into its More menu.
- **Dynamic forms** (forms that lay themselves out in Adobe Reader, which most other viewers show as
  a "Please wait…" page) show in a form view: their fields with their values, text, images and
  sections in the form's own flow, the first page's header at the top, in its text and field colors;
  what can be filled in is light blue, as in Adobe Reader. Text, date, time, number and comb fields,
  dropdowns, checkboxes and radio buttons can be filled in, dates and times in the form's own
  format. The form's own scripts run: its buttons add and remove sections and table rows, sections
  show and hide, fields fill themselves in, its messages show, a button can ask for a file to attach
  (Add file…), and a button that mails the form opens a new email in the mail program with the form,
  as it is now, attached. Required fields are marked; an empty required field, or a value that
  doesn't fit its field's format, is flagged once the field is left and after a save, with a note
  counting them, and a half-filled form can still be saved. Each change, with what the scripts did
  because of it, can be undone. A save writes the data and the form state (which sections and rows
  show, values of fields without data), so the form reopens filled in as it was left, here and in
  Adobe Reader; its usage rights stay valid. A form state that no longer matches the form's data is
  ignored, as Adobe Reader does. A dynamic form that uses more than the form view supports says so,
  and what it uses, in place of the "Please wait…" page.
- **Printing** through the desktop's print dialog.
- **Password-protected PDFs** open with their user or owner password, which is never stored.
  They are read-only, but for a dynamic form whose permissions (or owner password) allow filling in,
  attached files where they allow changes, and signing where they allow it.
- **PDFs that forbid printing** ask for their owner password when you print, unless it opened
  them, and stay unlocked until they're closed. What is printed of them or of a
  password-protected PDF, also to a file, isn't encrypted.
- **Saved files hold only what's left**: a saved document holds only what it still uses, so deleted
  pages, comments and attached files, and earlier revisions, are gone from the file. Signed
  documents, and documents with usage rights (which let Adobe Reader save filled-in forms), keep
  their signed bytes and get the changes appended. If a save can't leave out what was removed, it
  says so. Every change can be undone until the document is closed. Encrypted documents, and
  documents whose signature forbids changes, open read-only; an encrypted dynamic form whose
  permissions allow filling in can be filled in, files can be attached to and removed from an
  encrypted document whose permissions allow changing it, and either is saved encrypted as it
  was.
- **Damaged files** whose index leaves out some of their contents are repaired before the first
  change, if you agree, so that nothing is lost unnoticed; pages that didn't show come back.

## Install

Linux on x86_64 with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later), on
Wayland or X11. A Vulkan driver makes it faster; without one it draws on the CPU. Download the
latest version from [Releases](https://github.com/jstucke/pagurus-pdf/releases):

**AppImage**: one file, nothing to install.

```sh
chmod +x Pagurus_PDF-*-x86_64.AppImage
./Pagurus_PDF-*-x86_64.AppImage file.pdf
```

It needs FUSE (the `fuse3` package on most distributions). Without it, run it with
`--appimage-extract-and-run`, or take the tarball.

**Tarball**: installs into `~/.local`, with a menu entry and icon.

```sh
tar xf pagurus-pdf-*-x86_64.tar.gz
cd pagurus-pdf-*-x86_64
./install.sh                  # or: PREFIX=/opt/pagurus-pdf ./install.sh
./uninstall.sh                # removes exactly what install.sh put there (same PREFIX)
```

### Building from source

```sh
git clone https://github.com/jstucke/pagurus-pdf.git
cd pagurus-pdf
cargo run --release -- file.pdf
```

It needs Rust 1.85 or newer, a C compiler and the xkbcommon headers. [CONTRIBUTING.md](CONTRIBUTING.md)
has the details, the tests, and how the code is laid out.

## Known limitations

- Linux only so far.
- Encrypted PDFs can't be edited, except for filling in a dynamic form, attaching or removing
  files and signing, where their permissions allow it.
- A damaged PDF that has to be repaired before it can be changed can't be if it's signed, encrypted
  or carries usage rights: it opens read-only. One that hasn't been repaired yet can't be signed,
  and only all of its pages can be printed.
- A PDF that forbids printing and has an empty owner password can't be unlocked.
- Only dynamic forms built from common parts show in the form view: text, date, time, number,
  dropdown, checkbox, radio and button fields, sections, tables, text, images and lines, with
  JavaScript scripts and FormCalc arithmetic. Forms with barcodes, submit buttons, data
  connections, FormCalc beyond arithmetic (functions, conditions, variables), password fields,
  drawn shapes, linked fragments, custom validation messages or content or scripts at page
  breaks show a message naming what they use; their outline and attached files still open.
- Dynamic forms show without borders or the form's own fonts, and can't be printed (print them from
  Adobe Reader). Their scripts can use only part of what Adobe Reader offers: a script that uses
  more stops, and the form stays as it left it (of Adobe Reader's menu items, a script can only open
  Add file…). Mailing the form needs the desktop's email portal (xdg-desktop-portal), and the copy
  mailed stays, as the mail program reads it only when sending: in $XDG_RUNTIME_DIR, which goes when
  you log out, or else in the temporary folder. Scripts that run on layout or printing (page
  numbers) don't run, nor do validation scripts (only required fields and values that don't fit
  their format are flagged). A dynamic form stored inline in the document's catalog without data or
  form state is read-only, as saving it would change the catalog. Forms drawn on the pages can't be
  filled.
- A signer is verified only by the certificates you trust yourself: the system's certificates
  count only once you import them, and the EU Trusted Lists and Adobe's list aren't used.
  Whether a certificate was revoked isn't checked, and the time it must have been valid at is the
  signer's computer's, which can be set back. Issuers with name constraints, SHA-1 and RSA keys
  under 2048 bits verify nobody. Timestamp services are never verified, so a document with a
  document timestamp after its newest signature doesn't show in green.
- In a document with several signatures or document timestamps, the bar speaks of the last one
  ("Unchanged since the last signature"): that the document was changed after an earlier one, if
  only by the next signature, shows in the sidebar's list. A green bar means that each signer is
  verified and that the last one signed the document as it is now, not that the earlier ones saw the
  same: what was changed in between isn't examined.
- Documents can be signed only with a .p12 or .pfx file, not with a smart card, a
  token or the system's certificates. Signatures carry the computer's time, without a timestamp from
  a service or data for long-term validation, and can't certify a document (limit what may change
  after). Dynamic forms can't be signed, nor can documents whose permissions or earlier signatures
  forbid it; "Sign…" says why. A dynamic form already signed in Acrobat, which shows as pages from
  then on, can only be signed in an empty signature field it has: Acrobat wouldn't show a
  signature anywhere else in it.
- Scanned pages without OCR text have nothing to select.
- A page is drawn at most 8,192 pixels wide or high, so at high zoom a large page looks soft; on a
  high-resolution screen (200 %) that's an A4 page from about 490 % on.

## License

Copyright © 2026 Jörg Stucke.

Pagurus PDF (its code and its artwork in `assets/`) is free software: you can redistribute it
and/or modify it under the terms of the GNU General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option) any later version
([LICENSE.md](LICENSE.md)). It comes without any warranty.

Third-party parts:
- The toolbar and sidebar icons in `viewer/src/view/icons.rs` are
  [Phosphor Icons](https://phosphoricons.com), MIT License, © 2023 Phosphor Icons (the full
  notice is at the top of that file).
- Every library compiled into the app is listed with its license text in
  `THIRD-PARTY-LICENSES.html`, which release downloads include next to `LICENSE.md`.
- The AppImage's runtime (not part of the app) and the libraries in it, among them libfuse
  (LGPL-2.1), are listed in `APPIMAGE-RUNTIME-LICENSES.txt`, inside the AppImage only.
