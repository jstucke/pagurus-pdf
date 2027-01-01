# CLAUDE.md

- **Rust only**: every new library must be a Rust crate; CONTRIBUTING.md "Rust only" has the exact rule.
  Before adding one, run `cargo tree -i cc` and look for new `-sys` crates.
- `pdfcore` is the only crate that depends on hayro; others use only `pdfcore`'s own types.
- Text-layer changes: compare before/after with the `inspect` example (`pdfcore/README.md`).
- Cargo isn't on PATH in non-interactive shells: `export PATH="$HOME/.cargo/bin:$PATH"`.
- American English in UI text, docs and code ("color", "behavior"). The two British spellings in
  the fixture PDFs' text ("grey", "colour" in `make_fixture.rs`) stay as they are.
- Formatting: `cargo fmt` (`rustfmt.toml`, width 120). The `.githooks/pre-commit` hook refuses
  a commit if the code isn't formatted, clippy warns, or a staged `make_fixture.rs` writes
  fixtures that aren't staged. Per clone: `git config core.hooksPath .githooks` and
  `git config blame.ignoreRevsFile .git-blame-ignore-revs`.
- Rune docs: `crates/rune/README.md` and `examples/` at the rev pinned in Cargo.toml; clone the
  repo it names (our fork github.com/jstucke/rune while it pins one, for printing and email: ADR 0005).
- Verify UI changes headlessly: `Runtime` tests in `viewer/src/tests/`, a file per topic, with general
  helpers in `viewer/src/tests.rs` (read drawn positions with `rt.presented`, not `rect`), and
  `target/debug/pagurus-pdf FILE --snap out.png --at 1`.
- Tests use `fixtures/viewer-test.pdf`; extend `pdfcore/examples/make_fixture.rs` for new cases.
  It also writes `viewer-test-comments.pdf` (comments), `viewer-test-outline-open.pdf` and
  `viewer-test-xref-stream.pdf` (xref stream, object stream: edits on the other xref kind),
  `viewer-test-removal.pdf` (marker bytes in a page, a comment and an attached file) and
  `-removal-xref-stream.pdf` (the same with an xref stream): new pages go in these, as tests
  check the main file's page count and full text. Read-only cases:
  `viewer-test-encrypted.pdf`, `-encrypted-no-print.pdf`, `-encrypted-no-id.pdf`,
  `-encrypted-empty-owner.pdf`, `-password.pdf`, `-password-aes256.pdf`, `-password-form.pdf`
  (passwords `user` and `owner`), `-certified.pdf`, `-certified-comments.pdf`. Editable but saved
  incrementally: `-signed.pdf` (approval signature).
  Signatures (`make_fixture` signs with the test-only keys `fixtures/test-signer-*.pem`; the
  `signatures` example prints what's found): the last three intact, `-signed-twice.pdf` (ECDSA,
  RSA-PSS and a document timestamp in three revisions), `-signed-broken.pdf`,
  `-signed-byterange.pdf`, `-signed-unsupported.pdf` (`adbe.x509.rsa_sha1`), `-signed-encrypted.pdf`.
  Trust (ADR 0011): `-signed-issued.pdf`, by a signer issued under an intermediate, which it
  carries, under `fixtures/test-root.pem`, and `-signed-issued-twice.pdf` (`test-signer-rsa.pem`
  signs after that). The other chains are made in the tests (`Cert` in `test_signing.rs`); the
  `signatures` example takes `TRUSTED_ISSUERS` and `TRUSTED_SIGNERS`.
  Empty signature fields (`Buyer`; `Witness`, invisible; `Approver`, with `/Lock`, on the turned
  page 2) next to one signed by `pdfcore::sign` (`Seller`): `viewer-test-signature-field.pdf`, and
  two that take no new fields: `-signature-field-certified.pdf` (P=2) and
  `-signature-field-encrypted.pdf` (AES-128, empty user password, `/P` bits 3 and 9).
  With `Seller` empty too: `-signature-field-unsigned.pdf` (the first without its signature) and
  `-signature-field-certified-final.pdf` (P=1), which can't be signed at all.
  `-signature-field-xfa.pdf`: a form shown as pages whose fields Acrobat builds from its template
  (`dynamicRender` `required`), so only its one empty field takes a signature.
  Signing identities: `test-signer-rsa.p12`, `-rsa-legacy.p12` (RC2-40, Triple DES) and `-ec.p12`,
  password `test`, and `-ec-no-password.p12` (made from the `.pem` files as `fixtures/test-signer.md` says);
  `-ca.p12`, password `test`: a CA's own certificate, with a very long subject.
  Editable but saved incrementally: `viewer-test-usage-rights.pdf` (usage rights, `/Perms /UR3`).
  Dynamic forms: `viewer-test-form.pdf` (the form view's subset, data, a form state with a matching
  checksum, usage rights), `viewer-test-form-unsupported.pdf` (a barcode) and
  `viewer-test-form-inline.pdf` (`/AcroForm` inline in the catalog, no data or form state: read-only).
  Encrypted copies of the form, fillable: `-form-encrypted.pdf` (AES-128, empty user password,
  `/P` bits 9 and 4: fill in, attach files), `-form-encrypted-aes256.pdf` (bit 6, no form
  packet) and `-form-encrypted-rc4.pdf` (no fill permission: only `owner` fills it in);
  passwords `user` and `owner`.
  `sample-PDFs/` is local and untracked.
- README.md's "Features" and "Known limitations" describe what the app does today: a change that
  adds, removes or limits a user-visible feature updates them in the same commit.
- Roadmap and feature findings: `planned.md` (untracked).

## Agent skills

### Issue tracker

Local markdown files under `.scratch/<feature>/`. See `docs/agents/issue-tracker.md`.

### Triage labels

The five defaults (needs-triage, needs-info, ready-for-agent, ready-for-human, wontfix), as a
`Status:` line in each issue file. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
