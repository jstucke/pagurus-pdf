# The print and email portals in the viewer, on upstream Rune

Status: accepted (2027-01-02). Supersedes ADR 0005.

ADR 0005 put the XDG desktop portal's Print client in our Rune fork, and the Email one followed.
We move both into the viewer and pin upstream Rune, without a fork. The desktop's print dialog, the
PDF bytes handed to it and the page ranges cut by `pdfcore` stay as they are.

ADR 0005 turned down a client in the viewer for two reasons, which upstream `dev` 787006d has
removed:

- **No parent window.** Rune now keeps the focused window's X11 id and its xdg-foreign export on
  Wayland, for its own file dialog, and both can be read from outside it.
- **Duplicated portal plumbing.** Rune's request and response handling
  (`rune_host::platform::portal`) and its D-Bus client (`rune-dbus`, no zbus) are crates of their
  own that we can call.

Checked with a small app on unmodified upstream Rune (2027-01-02, X11, GTK backend): the dialog is
transient for our window, canceling from our side closes it, the page range, copies and paper come
back, and a PDF sent to "Print to File" arrives unchanged. On Wayland (nested muffin, GTK backend) the
dialog attaches to our window's exported handle, and canceling closes it. On KDE
(Plasma 6.3 in a container, X11 and Wayland) the same holds for its own dialog; the page range and a
PDF printed to a file were checked there on X11. The viewer's own portal module then passed the same
checks, and its email request reached a stand-in mail program with the form attached on GTK's and
KDE's backend (X11).

## Considered Options

- **Keep the fork and port it:** about 1,500 lines, spread over Rune crates that were split again
  within weeks. Each Rune update would mean rebasing them.
- **Upstream's own printing** (`rune::print_pdf`): it blocks the event loop while the dialog shows,
  gives the dialog no parent window, returns neither the chosen pages nor the settings, and falls
  back to the `lp` command (CONTRIBUTING.md, "Rust only").

## Consequences

- The viewer depends on `rune-dbus`, `rune-host` and `rune-shell` directly, at Rune's rev. The
  parent window and request functions are `#[doc(hidden)]`: a Rune update may change them without
  notice. Only one viewer module calls them.
- Rune ends the process when the window closes, without dropping the state. So the viewer ends an open
  step from `App::on_close` and `on_quit`, and waits there for up to a second for the desktop to be
  told; otherwise the dialog would stay.
- The viewer needs its own test hooks for the portals, in place of the fork's `Runtime` methods.
- The fork repository stays, as older commits and releases pin its revs.
- Windows and macOS still need separate native code.
