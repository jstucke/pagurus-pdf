# A Rune fork with a close-request hook, until upstream has one

Status: superseded (2026-11-27): upstream has the hook, and we pin upstream `dev` again

When the open document has unsaved changes, clicking the window's close button must ask the
reader to Save, Discard, or Cancel before the window disappears. In Rune at our pinned `dev`
revision (`65f8eb4`), `WindowEvent::CloseRequested` unconditionally hides the window, runs
`on_close` unseen, and exits, with no way for an app to veto the close. We add
`App::on_close_request(fn(&mut S, &mut Tx) -> bool)` on a `close-request` branch of our fork
(returning `false` keeps the window open without hiding it or running `on_close`; `true` closes
normally), and depend on our fork until upstream has such a hook. Rune takes no pull requests;
[anomalyco/rune#174](https://github.com/anomalyco/rune/issues/174) asks for it (open since
2026-11-07), and our use case goes there as a comment (`.scratch/page-operations/rune-issue.md`).

## Considered Options

- **Defer OS close-button confirmation:** prompt only on Open, file drop, and `Ctrl+Q`/`Ctrl+W`,
  leaving the window's close button to discard unsaved edits silently. Rejected: losing edits on
  the most common way people close a window is too sharp a trap for an editor.
- **Patch Rune locally with no upstream path:** carries the same diff across every Rune update
  indefinitely. Our fork is meant to be temporary: we drop it once upstream has a close hook
  (#174), even if its API differs from ours.

## Consequences

- `Cargo.toml` points `rune`, `rune-kit`, and every crate Rune's own `[patch.crates-io]` lists
  (four at first, six since the rebase below) at our fork's `close-request` branch
  (github.com/jstucke/rune) until an upstream revision has the hook. Upstream's API may differ
  (#174's reference change returns `CloseResponse::Close` / `Defer`), so switching back may
  change the viewer's hook signature.
- `viewer/src/main.rs` switches from `rune::run(spec)` to `rune::App::new(spec).on_close_request(...).run()`.
- Closing programmatically after the user chooses Save or Discard goes through
  `tx.close_window()` / `tx.quit()`, bypassing the dirty prompt once the close is confirmed.
- 2026-11-23: the fork was rebased onto upstream `dev` 2899b3d (for printing, ADR 0005); the
  previous fork commit stays reachable as branch `close-request-65f8eb4`.
- 2026-11-27: upstream added `App::on_close_request(fn(&mut S, &mut Tx) -> CloseResponse)`
  (`Close` / `Defer`) in #2024, and routed Cmd+W and the assistive close action through it in
  #2074. `Cargo.toml` pins upstream `dev` 6bc11e1 and its eight patched crates, and the viewer's
  hook maps our `true` / `false` to `Close` / `Defer`. Programmatic closes (`tx.close_window()`,
  `tx.quit()`) still bypass the hook. The fork's `close-request` branches stay, for older commits.
  Printing (ADR 0005) is the fork's remaining feature, so the fork comes back only for that.
