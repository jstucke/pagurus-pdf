//! The settings file, `$XDG_CONFIG_HOME/pagurus-pdf/settings.toml` (`~/.config/…` without it):
//! what the viewer remembers from one session to the next. So far that's what the last signature
//! was made with (see `sign`), never its password. It's read each time it's needed, so another
//! window's is seen too, and written atomically, its folder made if need be. One that isn't there
//! or can't be read is as good as empty, and never an error.

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::save::write_atomic;

/// What's in the settings file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) signing: SigningSettings,
}

/// What the last signature was made with, to start the next one from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SigningSettings {
    /// The .p12 file with the signing identity; None for a path that isn't Unicode, as TOML only
    /// holds that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) p12_file: Option<String>,
    pub(crate) reason: String,
    pub(crate) location: String,
}

/// Where the settings file is for this user; None without a home folder, and in tests, which
/// set one of their own.
pub(crate) fn default_file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    file_in(std::env::var_os("XDG_CONFIG_HOME"), std::env::var_os("HOME"))
}

/// The settings file for these values of `$XDG_CONFIG_HOME` and `$HOME`, either of which counts
/// only as an absolute path (as the XDG base directory specification has it).
fn file_in(config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|d| d.is_absolute());
    let config = absolute(config_home).or_else(|| Some(absolute(home)?.join(".config")))?;
    Some(config.join("pagurus-pdf").join("settings.toml"))
}

/// Makes `folder`, the settings' or one in it, if it isn't there, for the user alone.
pub(crate) fn make_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

impl Settings {
    /// The settings in `file`; the defaults if it isn't there or can't be read.
    pub(crate) fn read(file: &Path) -> Settings {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Settings::default(),
            Err(e) => {
                eprintln!("{}: {e}", file.display());
                return Settings::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("{}: {e}", file.display());
            Settings::default()
        })
    }

    /// Writes the settings to `file`, making its folder if it isn't there.
    pub(crate) fn write(&self, file: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        if let Some(folder) = file.parent() {
            make_folder(folder)?;
        }
        write_atomic(file, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_in_the_config_folder_or_else_in_the_home_folders() {
        let file = |config: Option<&str>, home: Option<&str>| file_in(config.map(Into::into), home.map(Into::into));
        let in_home = Some(PathBuf::from("/home/anna/.config/pagurus-pdf/settings.toml"));
        assert_eq!(file(Some("/cfg"), Some("/home/anna")), Some("/cfg/pagurus-pdf/settings.toml".into()));
        for unset in [None, Some(""), Some("cfg"), Some("./cfg")] {
            assert_eq!(file(unset, Some("/home/anna")), in_home, "{unset:?}");
        }
        assert_eq!(file(None, None), None);
        assert_eq!(file(Some("cfg"), Some("")), None);
    }

    #[test]
    fn settings_come_back_as_written_and_make_their_folder() {
        let dir = std::env::temp_dir().join(format!("pagurus-settings-{}", std::process::id()));
        let file = dir.join("new").join("settings.toml");
        assert_eq!(Settings::read(&file), Settings::default(), "not there");
        let settings = Settings {
            signing: SigningSettings {
                p12_file: Some("/home/anna/Schlüssel \"neu\".p12".into()),
                reason: "I agree\nto it".into(),
                location: "Köln".into(),
            },
        };
        settings.write(&file).unwrap();
        assert_eq!(Settings::read(&file), settings);
        settings.write(&file).unwrap();
        // What it doesn't know, or lacks, is no error; what isn't TOML is as good as empty.
        fs::write(&file, "color = 1\n[signing]\nlocation = \"Bonn\"\n").unwrap();
        let bonn = SigningSettings { location: "Bonn".into(), ..SigningSettings::default() };
        assert_eq!(Settings::read(&file), Settings { signing: bonn });
        fs::write(&file, "signing = ").unwrap();
        assert_eq!(Settings::read(&file), Settings::default());
        fs::write(&file, b"\xff\xfe").unwrap();
        assert_eq!(Settings::read(&file), Settings::default());
        fs::remove_dir_all(&dir).unwrap();
    }
}
