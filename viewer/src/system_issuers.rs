//! The issuers' certificates added to this computer, such as an organization's root, which the
//! Settings offer to import (see `settings_dialog`). None is trusted for being here: the system has
//! them for secure connections, and one may be a proxy's or a developer tool's.
//!
//! Those that come with the system aren't read. Where the others are depends on the distribution:
//! - Debian, Ubuntu: the `.crt` files in and below `/usr/local/share/ca-certificates`
//!   (update-ca-certificates).
//! - Fedora and RHEL, Arch, openSUSE: folders of p11-kit's. In each, `anchors` has files that are
//!   trusted, `blocklist` those that aren't, whatever else says so; beside them are the `.p11-kit`
//!   files `trust anchor --store` writes.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pdfcore::{TrustedCertificate, TrustedKind};

use crate::trusted::read_up_to;

/// Debian's folder, and how many folders deep it's searched: links may lead in circles.
const DEBIAN: &str = "usr/local/share/ca-certificates";
const MAX_DEPTH: usize = 4;

/// p11-kit's folders: Fedora's and RHEL's, Arch's and openSUSE's.
const P11_KIT: [&str; 3] = ["etc/pki/ca-trust/source", "etc/ca-certificates/trust-source", "etc/pki/trust"];

/// The names of the folder of distrusted certificates in one of these, the second an older one.
const BLOCKLISTS: [&str; 2] = ["blocklist", "blacklist"];

/// The most bytes a file has: one may hold all certificates of an organization.
const MAX_BYTES: u64 = 4 << 20;

/// What each object in a `.p11-kit` file starts with.
const P11_KIT_OBJECT: &str = "[p11-kit-object-v1]";

/// The issuers' certificates added to a computer.
#[derive(Default)]
pub(crate) struct SystemIssuers {
    /// By name, each once.
    pub(crate) certificates: Vec<TrustedCertificate>,
    /// The folders and files that can't be read, each with the reason.
    pub(crate) unreadable: Vec<String>,
}

/// Where the system's folders are; None in tests, which set a folder of their own.
pub(crate) fn default_root() -> Option<PathBuf> {
    (!cfg!(test)).then(|| PathBuf::from("/"))
}

/// The issuers' certificates added to the computer whose folders are in `root`.
pub(crate) fn find(root: &Path) -> SystemIssuers {
    let mut reader = Reader::default();
    let is = |file: &Path, extension: &str| file.extension() == Some(OsStr::new(extension));
    for file in reader.files(&root.join(DEBIAN), MAX_DEPTH) {
        if is(&file, "crt") {
            reader.read(&file, Unmarked::Trusted);
        }
    }
    for folder in P11_KIT.map(|f| root.join(f)) {
        for file in reader.files(&folder, 1) {
            if is(&file, "p11-kit") {
                reader.read(&file, Unmarked::PassedOver);
            }
        }
        for file in reader.files(&folder.join("anchors"), 1) {
            reader.read(&file, Unmarked::Trusted);
        }
        for blocklist in BLOCKLISTS {
            for file in reader.files(&folder.join(blocklist), 1) {
                reader.read(&file, Unmarked::Distrusted);
            }
        }
    }
    reader.found()
}

/// What a certificate is that isn't marked as trusted or distrusted, going by its folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unmarked {
    Trusted,
    Distrusted,
    PassedOver,
}

#[derive(Default)]
struct Reader {
    trusted: Vec<TrustedCertificate>,
    distrusted: Vec<TrustedCertificate>,
    unreadable: Vec<String>,
}

impl Reader {
    /// The files in `folder` and in those in it, `depth` folders deep; none if it isn't there.
    fn files(&mut self, folder: &Path, depth: usize) -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).and_then(|all| all.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>());
        let entries = match entries {
            Ok(entries) => entries,
            Err(e) => {
                self.fail(folder, &e);
                return Vec::new();
            }
        };
        let mut files = Vec::new();
        for entry in entries {
            if !entry.is_dir() {
                files.push(entry);
            } else if depth > 1 {
                files.extend(self.files(&entry, depth - 1));
            }
        }
        files
    }

    /// Reads the certificates in `file`, each being what it's marked as, or else `unmarked`.
    fn read(&mut self, file: &Path, unmarked: Unmarked) {
        let bytes = match read_up_to(file, MAX_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return self.unreadable.push(format!("{}: it's too large", file.display())),
            Err(e) => return self.fail(file, &e),
        };
        let text = std::str::from_utf8(&bytes).ok().filter(|t| t.lines().any(|l| l.trim() == P11_KIT_OBJECT));
        let Some(text) = text else { return self.add(TrustedCertificate::read_all(&bytes), unmarked) };
        for object in text.split(P11_KIT_OBJECT).skip(1) {
            let says = |what: &str| {
                let value = |line: &str| Some(line.split_once(':')?.1.trim() == "true");
                let mut lines =
                    object.lines().filter(|l| l.split_once(':').is_some_and(|(name, _)| name.trim() == what));
                lines.next_back().and_then(value).unwrap_or(false)
            };
            let marked = if says("x-distrusted") {
                Unmarked::Distrusted
            } else if says("trusted") && unmarked != Unmarked::Distrusted {
                Unmarked::Trusted
            } else {
                unmarked
            };
            self.add(TrustedCertificate::read_all(object.as_bytes()), marked);
        }
    }

    fn add(&mut self, certificates: Vec<TrustedCertificate>, are: Unmarked) {
        match are {
            Unmarked::Trusted => self.trusted.extend(certificates),
            Unmarked::Distrusted => self.distrusted.extend(certificates),
            Unmarked::PassedOver => {}
        }
    }

    fn fail(&mut self, what: &Path, e: &io::Error) {
        // Most of the folders are other distributions', and a link may lead nowhere.
        if e.kind() != io::ErrorKind::NotFound {
            self.unreadable.push(format!("{}: {e}", what.display()));
        }
    }

    /// The trusted issuers' among those read.
    fn found(self) -> SystemIssuers {
        let mut certificates: Vec<TrustedCertificate> = Vec::new();
        for certificate in self.trusted {
            let same = |c: &TrustedCertificate| c.is_same_certificate(&certificate);
            if certificate.kind() == TrustedKind::Issuer
                && !self.distrusted.iter().any(same)
                && !certificates.iter().any(same)
            {
                certificates.push(certificate);
            }
        }
        certificates.sort_by_cached_key(|c| (c.name().to_lowercase(), c.fingerprint()));
        SystemIssuers { certificates, unreadable: self.unreadable }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = include_str!("../../fixtures/test-root.pem");
    const SIGNER: &str = include_str!("../../fixtures/test-signer-ec.pem");
    /// Another CA's.
    const WEB_CA: &str = crate::tests::WEB_CA;

    /// What's found where the system has `files`: the certificates' names, and what can't be read.
    fn found(files: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("pagurus-system-{}-{number}", std::process::id()));
        for (file, content) in files {
            let file = root.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let found = find(&root);
        let _ = fs::remove_dir_all(&root);
        (found.certificates.iter().map(TrustedCertificate::name).collect(), found.unreadable)
    }

    fn names(files: &[(&str, &str)]) -> Vec<String> {
        let (names, unreadable) = found(files);
        assert!(unreadable.is_empty(), "{unreadable:?}");
        names
    }

    fn p11_kit(marks: &str, pem: &str) -> String {
        format!(
            "# written by p11-kit\n\n[p11-kit-object-v1]\nclass: certificate\nlabel: \"x: trusted: true\"\n{marks}\n{pem}\n"
        )
    }

    #[test]
    fn each_distributions_folder_is_read_and_none_that_comes_with_the_system() {
        for file in [
            "usr/local/share/ca-certificates/org.crt",
            "usr/local/share/ca-certificates/org/deep/er/root.crt",
            "etc/pki/ca-trust/source/anchors/org.pem",
            "etc/ca-certificates/trust-source/anchors/org",
            "etc/pki/trust/anchors/org.cer",
        ] {
            assert_eq!(names(&[(file, ROOT)]), ["Test Root"], "{file}");
        }
        for file in [
            "usr/share/ca-certificates/mozilla/org.crt",
            "etc/ssl/certs/org.pem",
            // update-ca-certificates passes it over.
            "usr/local/share/ca-certificates/org.pem",
            // Neither trusted nor distrusted there.
            "etc/pki/ca-trust/source/org.pem",
        ] {
            assert!(names(&[(file, ROOT)]).is_empty(), "{file}");
        }
        assert!(names(&[]).is_empty());
    }

    #[test]
    fn only_issuers_are_found_each_once_by_name() {
        let both = format!("{WEB_CA}{SIGNER}{ROOT}");
        let files = [
            ("usr/local/share/ca-certificates/a.crt", both.as_str()),
            ("usr/local/share/ca-certificates/b.crt", ROOT),
            ("usr/local/share/ca-certificates/c.crt", "notes"),
        ];
        assert_eq!(names(&files), ["Test Root", "Test Web CA"]);
    }

    #[test]
    fn certificates_the_system_distrusts_are_not_offered() {
        const SOURCE: &str = "etc/pki/ca-trust/source";
        let (stored, anchor) = (format!("{SOURCE}/root.p11-kit"), format!("{SOURCE}/anchors/root.pem"));
        let in_anchors = format!("{SOURCE}/anchors/root.p11-kit");
        let trusted = p11_kit("trusted: true\nx-distrusted: false", ROOT);
        let distrusted = p11_kit("trusted: false\nx-distrusted: true", ROOT);
        let unmarked = p11_kit("", ROOT);
        assert_eq!(names(&[(&stored, &trusted)]), ["Test Root"]);
        assert_eq!(names(&[(&in_anchors, &unmarked)]), ["Test Root"]);
        for file in [&stored, &in_anchors] {
            assert!(names(&[(file, &distrusted)]).is_empty());
            assert!(names(&[(file, &distrusted), (&anchor, ROOT)]).is_empty(), "wherever else it is");
        }
        assert!(names(&[(&stored, &unmarked)]).is_empty());
        // Each object of a file is marked by itself.
        let two = distrusted.clone() + &p11_kit("trusted: true", WEB_CA);
        assert_eq!(names(&[(&stored, &two)]), ["Test Web CA"]);
        for blocklist in BLOCKLISTS {
            let blocked = format!("{SOURCE}/{blocklist}/root");
            for content in [ROOT, &trusted] {
                assert!(names(&[(&anchor, ROOT), (&blocked, content)]).is_empty(), "{blocklist}");
            }
        }
    }

    #[test]
    fn what_cant_be_read_is_said_and_the_rest_is_found() {
        let large = " ".repeat(MAX_BYTES as usize + 1);
        let files = [
            ("etc/pki/ca-trust/source/anchors", "not a folder"),
            ("usr/local/share/ca-certificates/large.crt", large.as_str()),
            ("usr/local/share/ca-certificates/root.crt", ROOT),
        ];
        let (names, unreadable) = found(&files);
        assert_eq!(names, ["Test Root"]);
        assert_eq!(unreadable.len(), 2, "{unreadable:?}");
        assert!(unreadable[0].ends_with("large.crt: it's too large"), "{unreadable:?}");
        assert!(unreadable[1].contains("anchors: "), "{unreadable:?}");
    }

    #[cfg(unix)]
    #[test]
    fn folders_linked_in_a_circle_end() {
        let root = std::env::temp_dir().join(format!("pagurus-system-circle-{}", std::process::id()));
        let folder = root.join(DEBIAN);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("root.crt"), ROOT).unwrap();
        std::os::unix::fs::symlink(&folder, folder.join("again")).unwrap();
        std::os::unix::fs::symlink(folder.join("gone"), folder.join("gone.crt")).unwrap();
        let found = find(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!((found.certificates.len(), found.unreadable), (1, Vec::new()));
    }
}
