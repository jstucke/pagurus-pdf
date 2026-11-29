# Setting up a machine

How to get a Linux machine (x86_64) ready to build, test and release Pagurus PDF from source.
To just *use* the app, take the AppImage or the tarball from a release instead (README).

Package names are for Debian/Ubuntu; Fedora and Arch names follow in parentheses.

## 1. Rust

Install Rust with rustup (https://rustup.rs), stable channel:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

The workspace uses edition 2024 (Rust 1.85 or newer); keep stable current with `rustup update`.
`cargo fmt` and `cargo clippy` come with the default profile.

Cargo lives in `~/.cargo/bin`. Shells that don't read your profile (scripts, the git hook, some
editors) need it on `PATH`:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

## 2. Build dependencies

A C compiler (for small C parts deep inside some crates) and the xkbcommon headers (needed only
to link; the app loads Wayland, X11, Vulkan and fontconfig at run time):

```sh
sudo apt install gcc libc6-dev libxkbcommon-dev   # (dnf: gcc libxkbcommon-devel; pacman: base-devel libxkbcommon)
```

To run the app in a window you need a Wayland or X11 desktop and a Vulkan driver (without one it
falls back to drawing on the CPU). On X11 it also needs `libxkbcommon-x11-0`. The tests need
neither. `--snap` needs no desktop but does need a Vulkan driver; without a GPU, Mesa's lavapipe
draws on the CPU (`mesa-vulkan-drivers`; dnf: `mesa-vulkan-drivers`; pacman: `vulkan-swrast`).

Some tests compare with other tools and skip, with a note, where those aren't installed:

```sh
sudo apt install qpdf poppler-utils desktop-file-utils   # (dnf: qpdf poppler-utils desktop-file-utils; pacman: qpdf poppler desktop-file-utils)
```

## 3. The checkout

```sh
git clone https://github.com/jstucke/pagurus-pdf.git
cd pagurus-pdf
git config core.hooksPath .githooks                     # fmt, clippy and fixture checks before a commit
git config blame.ignoreRevsFile .git-blame-ignore-revs  # skip the formatting commit in git blame
```

The first build downloads the crates, Rune and hayro from git included (pinned in `Cargo.toml`).

```sh
cargo run --release -- file.pdf   # the app
cargo test --workspace            # all tests, xtask's included
```

## 4. Making a release

`cargo xtask release` (README, "Releases") needs a few more tools.

**cargo-about** writes the third-party license notices, and fails when a dependency has a license
`packaging/about.toml` doesn't accept:

```sh
cargo install cargo-about --locked --features cli
```

Without `--features cli` the install succeeds but installs no `cargo about` command.

**podman** runs the default build in an Ubuntu 22.04 container, so the release runs on
glibc 2.35 and newer. Not needed for `cargo xtask release --native`.

```sh
sudo apt install podman   # (dnf: podman; pacman: podman)
```

It runs rootless; the distribution packages set up what that needs. The first container build
takes longer: it pulls `docker.io/library/ubuntu:22.04`, installs rustup with the host's Rust
version and downloads the crates. Rustup and cargo's downloads are kept in the podman volumes
`pagurus-pdf-rustup` and `pagurus-pdf-cargo`, the build in `target/container/`. To start over:

```sh
podman volume rm pagurus-pdf-cargo pagurus-pdf-rustup
```

**Validators** (optional; the release skips a check whose tool is missing and says so):

```sh
sudo apt install desktop-file-utils appstream   # (dnf: desktop-file-utils appstream; pacman: desktop-file-utils appstream)
```

**Usually there already:** `curl`, `sha256sum` and GNU `tar` (coreutils), `readelf`
and `objcopy` (binutils). The release downloads the pinned `appimagetool`, the AppImage runtime and the
runtime's source archives to `target/appimage-tools/` on first use and checks their SHA-256. appimagetool is itself an
AppImage, but the release runs it without FUSE, so FUSE isn't needed.

Check the setup:

```sh
cargo about --version && podman --version
cargo xtask notices      # the license check alone
cargo xtask release      # the downloads, in target/release-dist/
```
