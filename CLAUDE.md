# CLAUDE.md

- **Rust only**: every new library must be a Rust crate; README.md "Goals" has the exact rule.
  Before adding one, run `cargo tree -i cc` and look for new `-sys` crates.
- `pdfcore` is the only crate that depends on hayro; others use only `pdfcore`'s own types.
- Text-layer changes: compare before/after with the `inspect` example (`pdfcore/README.md`).
- Cargo isn't on PATH in non-interactive shells: `export PATH="$HOME/.cargo/bin:$PATH"`.
- Rune docs: `crates/rune/README.md` and `examples/` in github.com/anomalyco/rune at the rev
  pinned in Cargo.toml; clone it to look up APIs.
- Verify UI changes headlessly: `Runtime` tests in `viewer/src/main.rs` (read drawn positions
  with `rt.presented`, not `rect`), and `target/debug/pdf-viewer FILE --snap out.png --at 1`.
- Tests use `fixtures/viewer-test.pdf`; extend `pdfcore/examples/make_fixture.rs` for new cases.
  `sample-PDFs/` is local and untracked.
- Roadmap and feature findings: `planned.md` (untracked).
