//! Opening web addresses outside the viewer, in the system's browser or email app.
//!
//! The viewer runs the system's opener itself rather than Rune's `Tx::open_url`, which never
//! waits for it and only prints failures, so that the reader can be told why a link didn't open
//! (ticket 07). It sits behind [`Opener`], so tests record what would open instead.

use pdfcore::WebAddress;

/// Opens web addresses.
pub(crate) trait Opener {
    /// Opens `address` in the app the system has for it, without waiting for that.
    fn open(&self, address: &WebAddress);
}

/// The system's opener: `xdg-open` on Linux, on a background thread so a slow start doesn't
/// hold up the window. Other systems don't open links yet.
pub(crate) struct SystemOpener;

impl Opener for SystemOpener {
    #[cfg(target_os = "linux")]
    fn open(&self, address: &WebAddress) {
        let address = address.as_str().to_owned();
        std::thread::spawn(move || {
            // Waited for, so it doesn't linger as a zombie; what its exit status means is ticket 07's.
            let _ = std::process::Command::new("xdg-open").arg(address).stdin(std::process::Stdio::null()).status();
        });
    }

    #[cfg(not(target_os = "linux"))]
    fn open(&self, _: &WebAddress) {}
}

/// For headless runs (`--snap`, `--script`), which mustn't start a browser: says on stderr what
/// it would open.
pub(crate) struct HeadlessOpener;

impl Opener for HeadlessOpener {
    fn open(&self, address: &WebAddress) {
        eprintln!("would open {}", address.as_str());
    }
}
