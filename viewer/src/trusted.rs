//! The certificates the reader trusts to say who signed (see the glossary: Trusted certificate):
//! files of their own in `trusted-certificates` beside the settings file, so that nothing written
//! to the settings can lose them. The folder a file is in says what trusting it covers: `issuers`
//! everyone with a certificate issued under it, `signers` that certificate alone. They're put
//! there by hand so far, DER or PEM, under any name.
//!
//! They're read at each signature check (see `worker`), so one just added counts from the next
//! document opened, or saved. A file that isn't a certificate or can't be read is reported on the
//! standard error output and trusts nothing.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use pdfcore::{TrustedCertificate, TrustedKind};

/// The most bytes a certificate's file has: real ones have a few thousand.
const MAX_BYTES: u64 = 256 << 10;

/// The trusted certificates' folder beside settings file `settings`.
pub(crate) fn folder(settings: &Path) -> PathBuf {
    settings.with_file_name("trusted-certificates")
}

/// The trusted certificates in `folder`; none if it isn't there.
pub(crate) fn read(folder: &Path) -> Vec<TrustedCertificate> {
    let kinds = [("issuers", TrustedKind::Issuer), ("signers", TrustedKind::Signer)];
    kinds.into_iter().flat_map(|(name, kind)| read_kind(&folder.join(name), kind)).collect()
}

/// Those in `folder`, which all are of `kind`.
fn read_kind(folder: &Path, kind: TrustedKind) -> Vec<TrustedCertificate> {
    let files = fs::read_dir(folder).and_then(|entries| entries.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>());
    let mut files = match files {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            eprintln!("{}: {e}", folder.display());
            return Vec::new();
        }
    };
    // In the same order each time, or a signer two of them verify would change between checks.
    files.sort();
    // Hidden ones are other programs' notes, or a file being written.
    let hidden = |file: &Path| file.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
    let read =
        |file: PathBuf| read_file(&file, kind).map_err(|e| eprintln!("{}: not trusted: {e}", file.display())).ok();
    files.into_iter().filter(|f| !hidden(f)).filter_map(read).collect()
}

fn read_file(file: &Path, kind: TrustedKind) -> io::Result<TrustedCertificate> {
    // Opening a pipe would wait for its other end.
    if !fs::metadata(file)?.is_file() {
        return Err(io::Error::other("it's not a file"));
    }
    let mut bytes = Vec::new();
    File::open(file)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("it's too large for a certificate"));
    }
    TrustedCertificate::read(&bytes, kind).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &[u8] = include_bytes!("../../fixtures/test-root.pem");

    #[test]
    fn the_folder_a_certificate_is_in_says_what_trusting_it_covers_and_other_files_trust_nothing() {
        let dir = std::env::temp_dir().join(format!("pagurus-trusted-{}", std::process::id()));
        let folder = folder(&dir.join("settings.toml"));
        assert_eq!(folder, dir.join("trusted-certificates"));
        assert!(read(&folder).is_empty(), "not there");
        for kind in ["issuers", "signers"] {
            fs::create_dir_all(folder.join(kind).join("a folder")).unwrap();
        }
        let write = |name: &str, bytes: &[u8]| fs::write(folder.join(name), bytes).unwrap();
        write("issuers/org.pem", ROOT);
        write("issuers/.org.pem.swp", ROOT);
        write("issuers/notes.txt", b"not a certificate");
        write("issuers/large.pem", &[ROOT, &vec![b'\n'; MAX_BYTES as usize]].concat());
        write("signers/anna", include_bytes!("../../fixtures/test-signer-ec.pem"));
        write("stray.pem", ROOT);
        let read = read(&folder);
        let read: Vec<_> = read.iter().map(|c| (c.kind(), c.name())).collect();
        let expected = [(TrustedKind::Issuer, "Test Root"), (TrustedKind::Signer, "Test Signer EC")];
        assert_eq!(read, expected.map(|(kind, name)| (kind, name.to_string())));
        fs::remove_dir_all(&dir).unwrap();
    }
}
