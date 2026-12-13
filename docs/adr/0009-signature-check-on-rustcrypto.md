# Checking signatures ourselves on RustCrypto, with `cms` pinned at a release candidate

Status: accepted (2026-12-12)

We check PDF signatures in our own `pdfcore` module on the RustCrypto crates (`cms`,
`x509-cert`, `der`, `rsa`, `p256`, `p384`, `sha1`, `sha2`), and pin `cms` at exactly
`0.3.0-rc.2`. The checks need only part of CMS: find the signer, compare the message digest,
and verify one signature. The RC is the only `cms` that builds on the `der` 0.8 / `digest` 0.11
stack that hayro already pulls in, so we get one copy of each crate. Move to `cms` 0.3.0 once
it's released.

## Considered Options

- **A PDF signing crate** (underskrift, pdf_signing, pades): all young, each with a single
  maintainer, and built for signing, not for reporting why a check failed. Each would also
  bring its own PDF parsing next to hayro's. Part (b), signing, may look at them again.
- **Stable `cms` 0.2:** it is built on `der` 0.7 / `digest` 0.10, so the build would carry a
  second crypto stack next to hayro's.
- **Our own `SignedData` parsing on `der` 0.8:** this is the fallback if the RC can't read
  real-world signatures (for example BER from old Acrobat files).

## Consequences

- An RC dependency: its API may change before 0.3.0, and `cargo update` won't move it.
- Signing (part b) builds CMS with the same crates, so it needs no new crypto stack.
