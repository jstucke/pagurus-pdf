# Checking certificate chains ourselves, and only what we need of them

Status: accepted (2026-12-20)

Whether a signer is verified is decided in our own `pdfcore` module (`signatures/trust.rs`) on the
RustCrypto crates of ADR 0009: it looks for a way from the signer's certificate, through those the
signature carries, to one the reader trusts, and checks each certificate on it as RFC 5280 (6.1)
asks. We need a small part of that: no network, no revocation, no policies, a handful of
certificates. And we need what the crates don't give: finding the way, checking at the signing
time, what a document signer's certificate must allow, and a reason to show for each failure.

What the module doesn't know makes a signer **not verified**; nothing is passed over. So that this
stays small, name constraints aren't evaluated but count as unknown.

## Considered Options

- **`pkix-path` 0.7:** pure Rust on the same RustCrypto versions, and the closest fit: it
  validates a chain with name constraints and policies. But it expects the chain in order, so
  finding it stays ours, as do the checks of the signer's own certificate. It's seven months old,
  has one maintainer and over 11,000 lines, for what takes us about 400. Worth another look if we
  need name constraints.
- **`certval` 0.2:** a release candidate, 28,500 lines and many new dependencies.
- **`rustls-webpki`:** made for web servers: it wants server or client certificates, and gives
  reasons too coarse to show.
- **`synta-x509-verification`, OpenSSL:** C libraries, against our "Rust only" rule.

## Consequences

- A mistake here could call a signer verified who isn't. Hence the tests make a certificate for
  each rule that breaks only that one, and the fixtures' chain was checked with `openssl verify`.
- Stricter than Acrobat in places: SHA-1 and RSA keys under 2048 bits never verify a signer, a
  trusted issuer's own certificate must be valid and allow issuing too, and issuers with name
  constraints verify nobody.
- An issuer's certificate with extended key usages must allow signing documents too, as Microsoft's
  and web browsers' checks have it; RFC 5280 leaves that open.
- The certificates a signature carries aren't signed. Where what's signed names the signer's
  certificate (RFC 5035, as PAdES requires), it must be that one; older signatures that don't name
  it can be given another certificate issued for the same key.
- Names are compared byte by byte, as RFC 5280 has issuers write them the same; one that doesn't
  verifies nobody.
- The signing time is the signer's computer's, which can be set back. Proven times (signature
  timestamps), revocation and the public trust lists come later, in this module.
