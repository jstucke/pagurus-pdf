# The test signers' keys

`test-signer-rsa.pem`, `test-signer-ec.pem` and `test-signer-tsa.pem` hold a private key and its
self-signed certificate each. They're for tests only: never trust them.

The `.p12` files hold the same keys as signing identities, password `test` but for the one without. `make_fixture` doesn't
write them, as each export has a new salt. Made with OpenSSL 3.0.13, in this folder:

```sh
p12() { openssl pkcs12 -export -name "Test signer" -passout pass:test "$@"; }
p12 -in test-signer-rsa.pem -inkey test-signer-rsa.pem -out test-signer-rsa.p12
p12 -in test-signer-rsa.pem -inkey test-signer-rsa.pem -legacy -out test-signer-rsa-legacy.p12
p12 -in test-signer-ec.pem -inkey test-signer-ec.pem -out test-signer-ec.p12
p12 -in test-signer-ec.pem -inkey test-signer-ec.pem -passout pass: -out test-signer-ec-no-password.p12
```

- `test-signer-rsa.p12`, `test-signer-ec.p12`, `test-signer-ec-no-password.p12`: AES-256 with PBKDF2, MAC with SHA-256.
- `test-signer-rsa-legacy.p12`: certificate with 40-bit RC2, key with Triple DES, MAC with SHA-1,
  as older programs and Windows write them.
