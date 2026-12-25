# Pagurus PDF, the app

The viewer itself (package `pagurus-pdf`), built with [Rune](https://github.com/anomalyco/rune) for
the UI, on [`pdfcore`](../pdfcore/README.md) for the documents and `xfa` for dynamic forms. What it
does and what it doesn't do yet is in the main README: [Features](../README.md#features) and
[Known limitations](../README.md#known-limitations).

```sh
cargo run --release -p pagurus-pdf -- path/to/file.pdf
cargo run --release -p pagurus-pdf              # then Open… or drop a file on the window
```

Each module's docs say what it does and how it behaves; `src/main.rs` wires them together. To browse
them: `cargo doc -p pagurus-pdf --no-deps --open`. The words they use are in
[GLOSSARY.md](../GLOSSARY.md).

## Checking it without a window

```sh
cargo test -p pagurus-pdf      # the whole viewer, driven headlessly (src/tests.rs, src/tests/)
target/debug/pagurus-pdf file.pdf --snap out.png --at 1          # screenshot after 1 s
target/debug/pagurus-pdf file.pdf --script s.json --snap out.png --at 2   # after the input in s.json
```

[`docs/screenshot.json`](../docs/screenshot.json) is an example of a script. Headless
runs render synchronously, so snapshots are deterministic, and they don't open web links, only print
what they would open.
