//! The certificates the reader trusts to say who signed (see the glossary: Trusted certificate):
//! files of their own in `trusted-certificates` beside the settings file, so that nothing written
//! to the settings can lose them. The folder a file is in says what trusting it covers: `issuers`
//! everyone with a certificate issued under it, `signers` that certificate alone. The Settings
//! dialog puts them there and removes them (see `settings_dialog`), and a signature's signer's can be
//! trusted from its row (see `trust_signer`); one put there by hand, DER or PEM,
//! under any name, counts as well.
//!
//! They're read at each signature check (see `worker`) and as the Settings dialog shows them. A
//! file that isn't a certificate or can't be read trusts nothing; the dialog lists it with the
//! reason, which the check writes to the standard error output.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use pdfcore::{TrustedCertificate, TrustedKind};

use crate::save::{file_name, write_atomic};
use crate::settings::make_folder;
use crate::sign::one_line;

/// The most bytes a certificate's file has: real ones have a few thousand.
const MAX_BYTES: u64 = 256 << 10;

/// The longest name of a certificate a file is named after, or a toast says, in characters.
const MAX_NAME: usize = 40;

/// The folders for issuers' and for signers' certificates.
const KIND_FOLDERS: [&str; 2] = ["issuers", "signers"];

/// A file among the trusted certificates.
pub(crate) struct TrustedFile {
    pub(crate) path: PathBuf,
    /// What its folder says trusting it covers.
    pub(crate) kind: TrustedKind,
    /// The certificate in it, or why there's none to trust.
    pub(crate) certificate: Result<TrustedCertificate, String>,
}

/// What's in the trusted certificates' folder.
#[derive(Default)]
pub(crate) struct TrustedFiles {
    /// The issuers' files, then the signers', each by name.
    pub(crate) files: Vec<TrustedFile>,
    /// The folders that can't be read, each with the reason.
    pub(crate) unreadable: Vec<String>,
}

/// The trusted certificates' folder beside settings file `settings`.
pub(crate) fn folder(settings: &Path) -> PathBuf {
    settings.with_file_name("trusted-certificates")
}

/// The folder in it for certificates of `kind`.
fn kind_folder(folder: &Path, kind: TrustedKind) -> PathBuf {
    let [issuers, signers] = KIND_FOLDERS;
    folder.join(match kind {
        TrustedKind::Issuer => issuers,
        TrustedKind::Signer => signers,
    })
}

/// The trusted certificates in `folder`; none if it isn't there. What can't be read is reported
/// on the standard error output.
pub(crate) fn read(folder: &Path) -> Vec<TrustedCertificate> {
    let TrustedFiles { files, unreadable } = list(folder);
    for why in unreadable {
        eprintln!("{why}");
    }
    let report =
        |f: TrustedFile| f.certificate.map_err(|why| eprintln!("{}: not trusted: {why}", f.path.display())).ok();
    files.into_iter().filter_map(report).collect()
}

/// What's in `folder`; nothing if it isn't there.
pub(crate) fn list(folder: &Path) -> TrustedFiles {
    let mut listed = TrustedFiles::default();
    for kind in [TrustedKind::Issuer, TrustedKind::Signer] {
        let folder = kind_folder(folder, kind);
        let files = fs::read_dir(&folder).and_then(|all| all.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>());
        let mut files = match files {
            Ok(files) => files,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                listed.unreadable.push(format!("{}: {e}", folder.display()));
                continue;
            }
        };
        // In the same order each time, or a signer two of them verify would change between checks.
        files.sort();
        // Hidden ones are other programs' notes, or a file being written.
        files.retain(|file| !file.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b".")));
        listed.files.extend(files.into_iter().map(|path| {
            let read = |bytes: Vec<u8>| TrustedCertificate::read(&bytes, kind).map_err(|e| e.to_string());
            let certificate = read_file(&path).map_err(|e| e.to_string()).and_then(read);
            TrustedFile { path, kind, certificate }
        }));
    }
    listed
}

fn too_large() -> io::Error {
    io::Error::other("it's too large for a certificate")
}

fn read_file(file: &Path) -> io::Result<Vec<u8>> {
    read_up_to(file, MAX_BYTES)?.ok_or_else(too_large)
}

/// What's in `file`; None if that's more than `most` bytes.
pub(crate) fn read_up_to(file: &Path, most: u64) -> io::Result<Option<Vec<u8>>> {
    // Opening a pipe would wait for its other end.
    if !fs::metadata(file)?.is_file() {
        return Err(io::Error::other("it's not a file"));
    }
    let mut bytes = Vec::new();
    File::open(file)?.take(most + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= most).then_some(bytes))
}

/// The certificate in `file`, to be added to those in `folder`: an issuer's if it's a CA's, else a
/// signer's; or why it can't be.
pub(crate) fn read_new(file: &Path, folder: &Path) -> Result<TrustedCertificate, String> {
    let bytes = read_file(file).map_err(|e| e.to_string())?;
    let new = TrustedCertificate::read_as_its_kind(&bytes).map_err(|e| e.to_string())?;
    if position(&list(folder).files, &new).is_some() { Err("it's already trusted".into()) } else { Ok(new) }
}

/// Which of `files` holds `certificate`, trusted for the same.
pub(crate) fn position(files: &[TrustedFile], certificate: &TrustedCertificate) -> Option<usize> {
    let same = |c: &TrustedCertificate| c.kind() == certificate.kind() && c.is_same_certificate(certificate);
    files.iter().position(|f| f.certificate.as_ref().is_ok_and(same))
}

/// Adds `certificate` to those in `folder`, which is made if need be: it alone, in a file named
/// after it. Nothing happens if it's there by now.
pub(crate) fn add(certificate: &TrustedCertificate, folder: &Path) -> io::Result<()> {
    add_up_to(certificate, folder, MAX_BYTES)
}

/// [`add`] for one whose file has `most` bytes at most: a larger one, which a document may carry,
/// wouldn't be read again.
fn add_up_to(certificate: &TrustedCertificate, folder: &Path, most: u64) -> io::Result<()> {
    if position(&list(folder).files, certificate).is_some() {
        return Ok(());
    }
    let pem = certificate.to_pem();
    if pem.len() as u64 > most {
        return Err(too_large());
    }
    let folder = kind_folder(folder, certificate.kind());
    make_folder(&folder)?;
    let name = certificate.name().chars().take(MAX_NAME).collect::<String>();
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty());
    // Tells it from others of its name.
    let id = certificate.fingerprint().replace(':', "").to_lowercase();
    let name = format!("{}.pem", words.chain([&id[..16]]).collect::<Vec<_>>().join("-"));
    // What's there by that name is something else, or it would be trusted already.
    write_atomic(&free_path(&folder, OsStr::new(&name))?, pem.as_bytes())
}

/// What became of the file of a certificate no longer trusted.
pub(crate) enum Removed {
    Deleted,
    /// It holds a private key too, maybe the only copy: it's here now, where nothing is trusted.
    MovedTo(PathBuf),
}

/// Takes the file of a trusted certificate out of `folder`'s trusted ones, or says why not. One
/// that has something else in it by now stays.
pub(crate) fn remove(file: &TrustedFile, folder: &Path) -> Result<Removed, String> {
    let Ok(certificate) = &file.certificate else { return Err("it's not a certificate".into()) };
    let bytes = match read_file(&file.path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Removed::Deleted),
        read => read.map_err(|e| e.to_string())?,
    };
    if !TrustedCertificate::read(&bytes, file.kind).is_ok_and(|now| now.is_same_certificate(certificate)) {
        return Err("it was changed meanwhile".into());
    }
    const KEY: &[u8] = b"PRIVATE KEY-----";
    if bytes.windows(KEY.len()).any(|w| w == KEY) {
        return move_out(&file.path, folder).map(Removed::MovedTo).map_err(|e| e.to_string());
    }
    fs::remove_file(&file.path).map(|()| Removed::Deleted).map_err(|e| e.to_string())
}

/// Moves `file` up into `folder`, over no other; returns where it is then.
fn move_out(file: &Path, folder: &Path) -> io::Result<PathBuf> {
    let to = free_path(folder, file.file_name().unwrap_or_default())?;
    fs::rename(file, &to)?;
    Ok(to)
}

/// Where in `folder` a file named `name` goes without replacing anything, be it a link that leads
/// nowhere, or taking the place of the folders for a kind: a number comes first if need be.
fn free_path(folder: &Path, name: &OsStr) -> io::Result<PathBuf> {
    for n in 0..100 {
        let mut free = OsString::from(if n == 0 { String::new() } else { format!("{n}-") });
        free.push(name);
        let to = folder.join(&free);
        if KIND_FOLDERS.iter().any(|kind| free.eq_ignore_ascii_case(kind)) {
            continue;
        }
        match fs::symlink_metadata(&to) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(to),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("there's no free name for it in {}", one_line(&folder.display().to_string()))))
}

/// `certificate`'s name, cut if it's long: a document's certificate can name anything.
pub(crate) fn short_name(certificate: &TrustedCertificate) -> String {
    let name = certificate.name();
    match name.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name,
    }
}

/// `what` failed for `file`, and `why`, in a sentence.
pub(crate) fn failure(what: &str, file: &Path, why: &str) -> String {
    format!("Couldn't {what} {}: {why}.", one_line(&file_name(file)))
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
        // The rest are listed with what's wrong with them.
        let listed = list(&folder);
        let wrong =
            listed.files.iter().filter_map(|f| Some((file_name(&f.path), f.certificate.as_ref().err()?.as_str())));
        let expected = [
            ("a folder", "it's not a file"),
            ("large.pem", "it's too large for a certificate"),
            ("notes.txt", "it's not a certificate"),
            ("a folder", "it's not a file"),
        ];
        assert_eq!(wrong.collect::<Vec<_>>(), expected.map(|(name, why)| (name.to_string(), why)));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_certificate_too_large_to_be_read_again_isnt_added() {
        let dir = std::env::temp_dir().join(format!("pagurus-trusted-large-{}", std::process::id()));
        let certificate = TrustedCertificate::read(ROOT, TrustedKind::Signer).unwrap();
        assert!(add_up_to(&certificate, &dir, 100).is_err());
        assert!(list(&dir).files.is_empty());
        add(&certificate, &dir).unwrap();
        assert_eq!(list(&dir).files.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn why_a_certificate_cant_be_added_is_the_systems_reason() {
        // A name in a file, rather than a folder, can't be looked up at all.
        let file = std::env::temp_dir().join(format!("pagurus-trusted-file-{}", std::process::id()));
        fs::write(&file, "").unwrap();
        let why = free_path(&file, OsStr::new("a.pem")).unwrap_err();
        assert_eq!(why.kind(), io::ErrorKind::NotADirectory, "{why}");
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_folder_that_cant_be_read_is_said_to_be() {
        let dir = std::env::temp_dir().join(format!("pagurus-trusted-unreadable-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("issuers"), "not a folder").unwrap();
        let listed = list(&dir);
        assert!(listed.files.is_empty() && listed.unreadable.len() == 1, "{:?}", listed.unreadable);
        assert!(listed.unreadable[0].contains("issuers: "), "{:?}", listed.unreadable);
        fs::remove_dir_all(&dir).unwrap();
    }
}
