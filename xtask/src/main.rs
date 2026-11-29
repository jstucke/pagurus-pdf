//! Development tasks, run as `cargo xtask <task>` (the alias is in `.cargo/config.toml`).

mod icons;
mod release;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask <task>

tasks:
  icons    render the app icon and the logo (assets/*.svg) to the PNGs under assets/icons/
  release [--native] [--target T]
           build the AppImage, the tarball and the AppImage runtime's source download in
           target/release-dist/ (default target x86_64-unknown-linux-gnu): the binary in an
           Ubuntu 22.04 container (podman), or on the host with --native
  notices [FILE]
           write the third-party license notices (default target/THIRD-PARTY-LICENSES.html);
           fails when a dependency's license isn't accepted in packaging/about.toml";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["icons"] => icons::write(&workspace_root()),
        ["release", rest @ ..] => release::run(&workspace_root(), rest),
        ["notices", rest @ ..] => release::notices(&workspace_root(), rest),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The workspace root: `xtask/`'s parent.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is inside the workspace").to_path_buf()
}
