//! The issuers' certificates added to this computer, such as an organization's root, which the
//! Settings offer to import (see `settings_dialog`). None is trusted for being here: the system has
//! them for secure connections, and one may be a proxy's or a developer tool's.
//!
//! Those that come with the system aren't offered. Where the others are depends on the distribution:
//! - Debian, Ubuntu: the `.crt` files in and below `/usr/local/share/ca-certificates`
//!   (update-ca-certificates).
//! - Fedora and RHEL, Arch, openSUSE: folders of p11-kit's. In each, `anchors` has files that are
//!   trusted, `blocklist` those that aren't, whatever else says so; beside them are files that say
//!   it themselves, such as those `trust anchor --store` writes. The distribution's own are in a
//!   folder of the same kind, which is read for what it distrusts alone.
//!
//! What the system distrusts isn't offered, going by the certificate, its key (as p11-kit does), or
//! its issuer and number.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use pdfcore::{StoreMark, TrustedCertificate, TrustedKind};

use crate::trusted::read_up_to;

/// Debian's folder.
const DEBIAN: &str = "usr/local/share/ca-certificates";

/// p11-kit's folders with what was added to the computer: Fedora's and RHEL's, Arch's, openSUSE's.
const ADDED: [&str; 3] = ["etc/pki/ca-trust/source", "etc/ca-certificates/trust-source", "etc/pki/trust"];

/// The same with what came with the system.
const SHIPPED: [&str; 3] =
    ["usr/share/pki/ca-trust-source", "usr/share/ca-certificates/trust-source", "usr/share/pki/trust"];

/// The names of the folder of distrusted certificates in one of these, the second an older one.
const BLOCKLISTS: [&str; 2] = ["blocklist", "blacklist"];

/// The most bytes a file has: a distribution's has all its certificates, a few million bytes.
const MAX_BYTES: u64 = 16 << 20;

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
    for file in reader.files(&root.join(DEBIAN), true) {
        if file.extension() == Some(OsStr::new("crt")) {
            reader.read(&file, Standing::Trusted);
        }
    }
    for folder in ADDED {
        let folder = root.join(folder);
        reader.read_folder(&folder, Standing::Neutral);
        reader.read_folder(&folder.join("anchors"), Standing::Trusted);
        reader.read_blocklists(&folder);
    }
    reader.only_distrusted = true;
    for folder in SHIPPED {
        let folder = root.join(folder);
        reader.read_folder(&folder, Standing::Neutral);
        reader.read_blocklists(&folder);
    }
    reader.found()
}

/// What the system makes of a certificate.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    Trusted,
    Distrusted,
    /// Neither: it's only there to find the way to others.
    Neutral,
}

/// A certificate's issuer and number, both in DER.
type IssuedAs = (Vec<u8>, Vec<u8>);

#[derive(Default)]
struct Reader {
    trusted: Vec<TrustedCertificate>,
    /// The distrusted ones' keys.
    distrusted_keys: HashSet<Vec<u8>>,
    /// Which are distrusted without being there.
    distrusted_numbers: HashSet<IssuedAs>,
    /// It reads what came with the system, of which only what's distrusted counts.
    only_distrusted: bool,
    unreadable: Vec<String>,
}

impl Reader {
    /// The files in `folder`, and in those `below` it too; none if it isn't there.
    fn files(&mut self, folder: &Path, below: bool) -> Vec<PathBuf> {
        let (mut files, mut folders, mut seen) = (Vec::new(), vec![folder.to_path_buf()], HashSet::new());
        while let Some(folder) = folders.pop() {
            // Links may lead in circles.
            if folder.canonicalize().is_ok_and(|folder| !seen.insert(folder)) {
                continue;
            }
            let entries = fs::read_dir(&folder).and_then(|all| all.map(|e| Ok(e?.path())).collect::<io::Result<_>>());
            let entries: Vec<PathBuf> = entries.unwrap_or_else(|e| {
                self.fail(&folder, &e);
                Vec::new()
            });
            for entry in entries {
                if !entry.is_dir() {
                    files.push(entry);
                } else if below {
                    folders.push(entry);
                }
            }
        }
        files
    }

    /// Reads the files in `folder`, which makes them `standing`.
    fn read_folder(&mut self, folder: &Path, standing: Standing) {
        for file in self.files(folder, false) {
            self.read(&file, standing);
        }
    }

    /// Reads the blocklists in p11-kit's `folder`.
    fn read_blocklists(&mut self, folder: &Path) {
        for blocklist in BLOCKLISTS {
            self.read_folder(&folder.join(blocklist), Standing::Distrusted);
        }
    }

    /// Reads the certificates in `file`, each being what it's marked as, or else what its folder
    /// makes it, `by_folder`.
    fn read(&mut self, file: &Path, by_folder: Standing) {
        let bytes = match read_up_to(file, MAX_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return self.unreadable.push(format!("{}: it's too large", file.display())),
            Err(e) => return self.fail(file, &e),
        };
        // What counts in p11-kit's files is ASCII; a comment may be anything.
        let text = String::from_utf8_lossy(&bytes);
        let objects = objects(&text);
        if !objects.is_empty() {
            return objects.into_iter().for_each(|object| self.read_object(object, by_folder));
        }
        let certificates = TrustedCertificate::read_store(&bytes);
        // Notes may lie beside p11-kit's folders, but in them a file counts.
        let hidden = file.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
        if certificates.is_empty() && by_folder != Standing::Neutral && !hidden && !self.only_distrusted {
            self.unreadable.push(format!("{}: there's no certificate in it that can be read", file.display()));
        }
        for (certificate, mark) in certificates {
            self.add(certificate, mark, by_folder);
        }
    }

    /// Reads `object` of a `.p11-kit` file: lines of a name and a value, and a certificate in PEM.
    fn read_object(&mut self, object: &str, by_folder: Standing) {
        let value = |name: &str| {
            let mut lines = object.lines().filter_map(|l| l.split_once(':'));
            lines.rfind(|(n, _)| n.trim() == name).map(|(_, value)| value.trim())
        };
        let distrusted = value("x-distrusted") == Some("true");
        let by_object = match by_folder {
            _ if distrusted => Standing::Distrusted,
            Standing::Distrusted => Standing::Distrusted,
            _ => match value("trusted") {
                Some("true") => Standing::Trusted,
                Some("false") => Standing::Neutral,
                _ => by_folder,
            },
        };
        // A distribution's file has hundreds of them.
        if self.only_distrusted && by_object != Standing::Distrusted {
            return;
        }
        let certificates = TrustedCertificate::read_store(object.as_bytes());
        if certificates.is_empty()
            && by_object == Standing::Distrusted
            && let (Some(issuer), Some(serial)) =
                (value("issuer").and_then(unescape), value("serial-number").and_then(unescape))
        {
            self.distrusted_numbers.insert((issuer, serial));
        }
        for (certificate, mark) in certificates {
            self.add(certificate, mark, by_object);
        }
    }

    fn add(&mut self, certificate: TrustedCertificate, mark: StoreMark, by_folder: Standing) {
        match (mark, by_folder) {
            (StoreMark::Rejected, _) | (_, Standing::Distrusted) => self.distrusted_keys.extend(certificate.key()),
            _ if self.only_distrusted => {}
            (StoreMark::Trusted, _) | (_, Standing::Trusted) => self.trusted.push(certificate),
            (StoreMark::Unmarked, Standing::Neutral) => {}
        }
    }

    fn fail(&mut self, what: &Path, e: &io::Error) {
        // Most of the folders are other distributions', and a link may lead nowhere.
        if e.kind() != io::ErrorKind::NotFound {
            self.unreadable.push(format!("{}: {e}", what.display()));
        }
    }

    fn distrusts(&self, certificate: &TrustedCertificate) -> bool {
        // One whose key or number can't be told is as good as distrusted.
        certificate.key().is_none_or(|key| self.distrusted_keys.contains(&key))
            || certificate.issued_as().is_none_or(|number| self.distrusted_numbers.contains(&number))
    }

    /// The trusted issuers' among those read.
    fn found(mut self) -> SystemIssuers {
        let mut seen = HashSet::new();
        let trusted = std::mem::take(&mut self.trusted).into_iter();
        let mut certificates: Vec<TrustedCertificate> = trusted
            .filter(|c| c.kind() == TrustedKind::Issuer && seen.insert(c.fingerprint()) && !self.distrusts(c))
            .collect();
        certificates.sort_by_cached_key(|c| (c.name().to_lowercase(), c.fingerprint()));
        SystemIssuers { certificates, unreadable: self.unreadable }
    }
}

/// The objects in `text`, a `.p11-kit` file: what follows each line that starts one. None if it isn't
/// such a file.
fn objects(text: &str) -> Vec<&str> {
    let (mut starts, mut at) = (Vec::new(), 0);
    for line in text.split_inclusive('\n') {
        if line.trim() == P11_KIT_OBJECT {
            starts.push((at, at + line.len()));
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).map(|(next, _)| *next).chain([text.len()]);
    starts.iter().zip(ends).map(|((_, from), to)| &text[*from..to]).collect()
}

/// The bytes of a `.p11-kit` file's quoted `value`, in which `%0A` stands for a byte.
fn unescape(value: &str) -> Option<Vec<u8>> {
    let mut parts = value.strip_prefix('"')?.strip_suffix('"')?.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        bytes.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = include_str!("../../fixtures/test-root.pem");
    const SIGNER: &str = include_str!("../../fixtures/test-signer-ec.pem");
    /// Another CA's.
    const WEB_CA: &str = crate::tests::WEB_CA;
    /// A CA's two certificates for the same key, made with OpenSSL.
    const RENEWED: [&str; 2] = [
        "\
-----BEGIN CERTIFICATE-----
MIIBmDCCAT+gAwIBAgIUPqlln8hGRS0yRkd9vJ9+ZEViO/8wCgYIKoZIzj0EAwIw
GjEYMBYGA1UEAwwPVGVzdCBSZW5ld2VkIENBMB4XDTI2MTIyMzEyNDczM1oXDTM2
MTIyMDEyNDczM1owGjEYMBYGA1UEAwwPVGVzdCBSZW5ld2VkIENBMFkwEwYHKoZI
zj0CAQYIKoZIzj0DAQcDQgAEAscFjkfpMY/m8RYUor3VdlHio3i6kuDrG53eAS/m
EqtXUQor1EKMr3Xmz0hdQRdCecDZEbNnM4UHXgvCoqPNp6NjMGEwHQYDVR0OBBYE
FA/7ZLXndd5Z5eEY3NbbPqgt1sg5MB8GA1UdIwQYMBaAFA/7ZLXndd5Z5eEY3Nbb
Pqgt1sg5MA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgIEMAoGCCqGSM49
BAMCA0cAMEQCIDT3xySl5iZD7UoYjiIdEu4KiFAKA22oHWbOfTAbElXXAiBJJa2M
01R4b6SfBw42y4qj++rJMIBLsLH0qzxFxxU1yQ==
-----END CERTIFICATE-----
",
        "\
-----BEGIN CERTIFICATE-----
MIIBmDCCAT+gAwIBAgIURjrcajI7fY1V8hr/QdOXEzri8xkwCgYIKoZIzj0EAwIw
GjEYMBYGA1UEAwwPVGVzdCBSZW5ld2VkIENBMB4XDTI2MTIyMzEyNDczM1oXDTQ2
MTIxODEyNDczM1owGjEYMBYGA1UEAwwPVGVzdCBSZW5ld2VkIENBMFkwEwYHKoZI
zj0CAQYIKoZIzj0DAQcDQgAEAscFjkfpMY/m8RYUor3VdlHio3i6kuDrG53eAS/m
EqtXUQor1EKMr3Xmz0hdQRdCecDZEbNnM4UHXgvCoqPNp6NjMGEwHQYDVR0OBBYE
FA/7ZLXndd5Z5eEY3NbbPqgt1sg5MB8GA1UdIwQYMBaAFA/7ZLXndd5Z5eEY3Nbb
Pqgt1sg5MA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgIEMAoGCCqGSM49
BAMCA0cAMEQCIBmFRTwlj+Gg6BIa/MOO5cEX7ARYKjIBZpi1K1Y08ybCAiAv20xd
TUsF9RMT8dp+SBSolCtrWak2n4gyRxDQCpOWUQ==
-----END CERTIFICATE-----
",
    ];

    /// What's found where the system has `files`: the certificates' names, and what can't be read.
    fn found<C: AsRef<[u8]>>(files: &[(&str, C)]) -> (Vec<String>, Vec<String>) {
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

    fn names<C: AsRef<[u8]>>(files: &[(&str, C)]) -> Vec<String> {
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
            "usr/local/share/ca-certificates/an/org/s/deep/er/root.crt",
            "etc/pki/ca-trust/source/anchors/org.pem",
            "etc/ca-certificates/trust-source/anchors/org",
            "etc/pki/trust/anchors/org.cer",
        ] {
            assert_eq!(names(&[(file, ROOT)]), ["Test Root"], "{file}");
        }
        for file in [
            "usr/share/ca-certificates/mozilla/org.crt",
            "etc/ssl/certs/org.pem",
            "usr/share/pki/ca-trust-source/anchors/org.pem",
            // update-ca-certificates passes it over.
            "usr/local/share/ca-certificates/org.pem",
            // Neither trusted nor distrusted there.
            "etc/pki/ca-trust/source/org.pem",
        ] {
            assert!(names(&[(file, ROOT)]).is_empty(), "{file}");
        }
        assert!(names::<&str>(&[]).is_empty());
    }

    #[test]
    fn only_issuers_are_found_each_once_by_name() {
        let both = format!("{WEB_CA}{SIGNER}{ROOT}");
        let files = [
            ("usr/local/share/ca-certificates/a.crt", both.as_str()),
            ("usr/local/share/ca-certificates/b.crt", ROOT),
            ("usr/local/share/ca-certificates/c.txt", "notes"),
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
            assert!(names(&[(file, distrusted.as_str()), (&anchor, ROOT)]).is_empty(), "wherever else it is");
        }
        assert!(names(&[(&stored, &unmarked)]).is_empty());
        assert!(names(&[(&in_anchors, &p11_kit("trusted: false", ROOT))]).is_empty(), "not an anchor there");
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
    fn odd_bytes_and_text_in_p11_kits_files_hide_no_distrust() {
        let distrusted = p11_kit("x-distrusted: true", ROOT);
        let latin1 = [b"# Pr\xfcfstelle\n", distrusted.as_bytes()].concat();
        let marker = distrusted.replace("label: \"x:", "label: \"[p11-kit-object-v1]");
        let after = distrusted.replace("x-distrusted: true", "x-distrusted: true\n# not a [p11-kit-object-v1] here");
        let anchor = "etc/pki/ca-trust/source/anchors/root.pem";
        for content in [&latin1[..], marker.as_bytes(), after.as_bytes()] {
            assert!(names(&[("etc/pki/ca-trust/source/anchors/root.p11-kit", content)]).is_empty());
            for file in ["etc/pki/ca-trust/source/a.p11-kit", "usr/share/pki/ca-trust-source/a.p11-kit"] {
                assert!(names(&[(anchor, ROOT.as_bytes()), (file, content)]).is_empty(), "{file}");
            }
        }
        let trusted = [b"# Pr\xfcfstelle\n", p11_kit("trusted: true", ROOT).as_bytes()].concat();
        assert_eq!(names(&[("etc/pki/ca-trust/source/a.p11-kit", trusted)]), ["Test Root"]);
    }

    #[test]
    fn what_came_with_the_system_is_read_for_what_it_distrusts_alone() {
        let anchor = ("etc/pki/trust/anchors/root.pem", ROOT);
        let bundle = p11_kit("trusted: true", WEB_CA) + &p11_kit("trusted: false\nx-distrusted: true", ROOT);
        for (file, content, expected) in [
            ("usr/share/pki/trust/bundle.trust.p11-kit", bundle.as_str(), &[][..]),
            ("usr/share/pki/trust/anchors/README", "notes", &["Test Root"]),
            ("usr/share/pki/trust/blocklist/README", "notes", &["Test Root"]),
            ("usr/share/pki/trust/anchors/web.pem", WEB_CA, &["Test Root"]),
        ] {
            assert_eq!(names(&[anchor, (file, content)]), expected, "{file}");
        }
    }

    /// `pem` in OpenSSL's form, followed by `uses` in DER.
    fn with_uses(pem: &str, uses: &[u8]) -> String {
        let base64: String =
            pem.lines().skip_while(|l| !l.contains("BEGIN CERT")).skip(1).take_while(|l| !l.starts_with('-')).collect();
        let bytes = [crate::tests::settings::decode_base64(&base64), uses.to_vec()].concat();
        const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for (i, chunk) in bytes.chunks(3).enumerate() {
            if i % 16 == 0 {
                text.push('\n');
            }
            let bits = chunk.iter().fold(0u32, |all, &b| all << 8 | b as u32) << (8 * (3 - chunk.len()));
            for digit in 0..4 {
                let one = DIGITS[(bits >> (18 - 6 * digit)) as usize & 63] as char;
                text.push(if digit > chunk.len() { '=' } else { one });
            }
        }
        format!("-----BEGIN TRUSTED CERTIFICATE-----{text}\n-----END TRUSTED CERTIFICATE-----\n")
    }

    #[test]
    fn openssls_certificates_with_uses_count_as_they_say() {
        const SOURCE: &str = "etc/pki/ca-trust/source";
        let (trusted, rejected) = (with_uses(ROOT, &[]), with_uses(ROOT, &[0x30, 4, 0xa0, 2, 6, 0]));
        let (stored, anchor) = (format!("{SOURCE}/root.pem"), format!("{SOURCE}/anchors/root.pem"));
        for file in [&stored, &anchor] {
            assert_eq!(names(&[(file, &trusted)]), ["Test Root"]);
            assert!(names(&[(file, &rejected)]).is_empty());
        }
        assert!(names(&[(&anchor, ROOT), (&stored, &rejected)]).is_empty());
        let blocked = format!("{SOURCE}/blocklist/root.pem");
        assert!(names(&[(&anchor, ROOT), (&blocked, &trusted)]).is_empty());
    }

    #[test]
    fn a_certificate_is_distrusted_by_its_key_its_number_and_by_the_distribution() {
        let anchor = ("etc/pki/ca-trust/source/anchors/web.pem", WEB_CA);
        assert_eq!(names(&[anchor]), ["Test Web CA"]);
        // Its key in another certificate.
        let [old, new] = RENEWED;
        let both = [("etc/pki/trust/anchors/old.pem", old), ("etc/pki/trust/anchors/new.pem", new)];
        assert_eq!(names(&both), ["Test Renewed CA"; 2]);
        assert!(names(&[both[1], ("etc/pki/trust/blocklist/old.pem", old)]).is_empty());
        // Its issuer and number alone.
        let issuer = "0%161%140%12%06%03U%04%03%0C%0BTest Web CA";
        let by_number = |last: &str| {
            let serial = format!("%02%149%ED%CF%03%B4%5C%98%C7QV%CB%CFw%A9%7B%A3%C6C%8D{last}");
            format!(
                "[p11-kit-object-v1]\nclass: certificate\nissuer: \"{issuer}\"\nserial-number: \"{serial}\"\nx-distrusted: true\n"
            )
        };
        let stored = "etc/pki/ca-trust/source/web.p11-kit";
        assert!(names(&[anchor, (stored, &by_number("%3A"))]).is_empty());
        assert_eq!(names(&[anchor, (stored, &by_number("%3B"))]), ["Test Web CA"]);
        for shipped in ["usr/share/pki/ca-trust-source/blocklist/web.pem", "usr/share/pki/trust/blacklist/web.pem"] {
            assert!(names(&[anchor, (shipped, WEB_CA)]).is_empty(), "{shipped}");
        }
    }

    #[test]
    fn what_cant_be_read_is_said_and_the_rest_is_found() {
        let large = " ".repeat(MAX_BYTES as usize + 1);
        let files = [
            ("etc/pki/ca-trust/source/anchors", "not a folder"),
            ("usr/local/share/ca-certificates/large.crt", large.as_str()),
            ("usr/local/share/ca-certificates/notes.crt", "notes"),
            ("usr/local/share/ca-certificates/.notes.crt", "notes"),
            ("usr/local/share/ca-certificates/root.crt", ROOT),
            ("etc/pki/ca-trust/source/README", "notes"),
        ];
        let (names, mut unreadable) = found(&files);
        assert_eq!(names, ["Test Root"]);
        unreadable.sort();
        assert_eq!(unreadable.len(), 3, "{unreadable:?}");
        assert!(unreadable[0].contains("anchors: "), "{unreadable:?}");
        assert!(unreadable[1].ends_with("large.crt: it's too large"), "{unreadable:?}");
        assert!(unreadable[2].ends_with("/notes.crt: there's no certificate in it that can be read"), "{unreadable:?}");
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
