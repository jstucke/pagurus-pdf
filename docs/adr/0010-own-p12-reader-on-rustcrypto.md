# Reading .p12 files with our own reader on RustCrypto

Status: accepted (2026-12-17)

Signing (`planned.md`, step 8b) needs a signing identity's key and certificates from a .p12/.pfx
file. Real files use two kinds of encryption: PBES2 with PBKDF2 and AES-256-CBC (OpenSSL 3, Java
since 8u301, Windows' AES option) and the legacy `pbeWithSHAAnd3-KeyTripleDES-CBC` and
`pbeWithSHAAnd40BitRC2-CBC` (OpenSSL 1.1, Windows' default `TripleDES_SHA1`, macOS Keychain,
Firefox's own backup). PBES2 with Triple DES comes along, as `pkcs5` reads it too. We read both
with our own reader of about 450 lines in `pdfcore`, on RustCrypto's `pkcs12` 0.2.0-rc.0 (ASN.1
types and the RFC 7292 key derivation), `pkcs5` 0.8, `des`, `rc2`, `cbc` and `hmac`, and check
the file's MAC ourselves. These build on the `der` 0.8 stack we already have (ADR 0009), so the
build keeps one ASN.1 parser.

Some programs write the file in BER. `der` reads BER only in part (no strings written in parts of
a definite length, nor any inside an `ANY`), so a small step of our own makes DER of it first.

## Considered Options

- **`p12-keystore` 0.4.3**: maintained and reads the same files, but adds about 45 crates,
  among them a second ASN.1 stack (`x509-parser`, `asn1-rs`, `nom`) used only for certificate
  names. It's the fallback if our reader turns out to miss common files.
- **`pkcs12` alone**: it parses the structure but decrypts nothing and doesn't check the MAC.
- **`p12` (hjiayz)**: unmaintained since 2022, on the older digest stack, and can't read
  PBES2 files.

## Consequences

- Another release-candidate dependency (`pkcs12` 0.2.0-rc.0), pinned exactly as `cms` is.
- Not read: PBMAC1 (RFC 9579, rare today, possibly Java's default later), RC2-128, RC4,
  2-key 3DES, files whose private key isn't encrypted and files without a MAC; they're refused
  with a reason.
- Signing goes through a signing-identity interface (certificate chain, "sign these bytes"),
  so a smart card (`planned.md`, step 8e) is a second implementation, not a change to this reader.
- The key and what we decrypt are wiped from memory, but not all the crates work with: `pkcs5`
  keeps the key derived from the password until its memory is reused (a TODO of theirs), and
  `pkcs12` and `rc2` leave a copy of theirs.
