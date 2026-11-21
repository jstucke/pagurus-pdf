# A Rune fork with a close-request hook, until upstream has one

Status: accepted (2026-11-21)

When the open document has unsaved changes, clicking the window's close button must ask the
reader to Save, Discard, or Cancel before the window disappears. In Rune at our pinned `dev`
revision (`65f8eb4`), `WindowEvent::CloseRequested` unconditionally hides the window, runs
`on_close` unseen, and exits, with no way for an app to veto the close. We add
`App::on_close_request(fn(&mut S, &mut Tx) -> bool)` on a `close-request` branch of our fork
(returning `false` keeps the window open without hiding it or running `on_close`; `true` closes
normally), offer that branch as an upstream PR, and depend on our fork until upstream merges it.

## Considered Options

- **Defer OS close-button confirmation:** prompt only on Open, file drop, and `Ctrl+Q`/`Ctrl+W`,
  leaving the window's close button to discard unsaved edits silently. Rejected: losing edits on
  the most common way people close a window is too sharp a trap for an editor.
- **Patch Rune locally without upstreaming:** carries the same diff across every Rune update
  indefinitely.

## Consequences

- `Cargo.toml` points `rune`, `rune-kit`, and the four patched Rune workspace crates at our
  fork's `close-request` branch until an upstream revision has the hook.
- `viewer/src/main.rs` switches from `rune::run(spec)` to `rune::App::new(spec).on_close_request(...).run()`.
- Closing programmatically after the user chooses Save or Discard goes through
  `tx.close_window()` / `tx.quit()`, bypassing the dirty prompt once the close is confirmed.
