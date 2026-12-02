# Releasing

Building the downloads, and publishing a release on GitHub. The machine setup for building and
testing is in [CONTRIBUTING.md](../CONTRIBUTING.md); a release needs the tools below on top.

## Tools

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

## Building the downloads

```sh
cargo xtask release            # in an Ubuntu 22.04 container (podman): runs on glibc 2.35 and newer
cargo xtask release --native   # on the host: needs the host's glibc or newer
```

Both build `target/release-dist/Pagurus_PDF-<version>-x86_64.AppImage`,
`pagurus-pdf-<version>-x86_64.tar.gz` (`install.sh` / `uninstall.sh` for `~/.local`, or
`PREFIX=…`) and `appimage-runtime-20251108-source.tar`, the source of the AppImage runtime
and the libfuse in it, which a release must offer next to the AppImage (LGPL-2.1, ADR 0006).
`--target <triple>` picks another target (default `x86_64-unknown-linux-gnu`).
The command checks the binary with `readelf` (it links only libc, libm and libgcc_s; a container
build needs no glibc newer than 2.35), validates the desktop entry and metainfo (when
`desktop-file-validate` and `appstreamcli` are installed), and runs the AppImage headlessly
(that needs a Vulkan driver, lavapipe without a GPU: [CONTRIBUTING.md](../CONTRIBUTING.md)).
The shipped binary is stripped; its symbols go to `pagurus-pdf-<version>-x86_64.debug`, which
isn't in the AppImage or the tarball but is attached to the release beside them: `coredumpctl
gdb` or `gdb` take it for a core dump, and next to the tarball's binary it gives panic
backtraces (`RUST_BACKTRACE=1`) their function names (the binary names it in `.gnu_debuglink`).

`cargo xtask notices` writes `THIRD-PARTY-LICENSES.html` alone, and fails on a license
`packaging/about.toml` doesn't accept.

`appimagetool`, the AppImage runtime and the runtime's source archives are pinned, downloaded to
`target/appimage-tools/` and checked against their SHA-256 (`xtask/src/release.rs`). The
runtime's notices and the source download's README are in `packaging/appimage-runtime/`.

## Making a release

CI builds the release when a tag `v<version>` reaches GitHub (`.github/workflows/release.yml`):

1. Set `version` in `viewer/Cargo.toml` (and `Cargo.lock`, with `cargo check`), commit that on a
   branch and merge its PR: `main` is protected. Wait for the checks on `main` to pass.
2. Tag the merged commit on `main` (not the branch's, which the merge rewrites) and push the tag:

   ```sh
   git fetch origin
   git tag v0.2.0 origin/main   # v0.2.0-rc1 for a prerelease (suffix: letters, digits, dots, dashes)
   git push origin v0.2.0
   ```

3. Follow the run under the repo's Actions tab (about 15 minutes). It checks that the tag
   matches the version, runs `cargo xtask release --native` on GitHub's `ubuntu-22.04` runner
   (glibc 2.35), and makes the GitHub Release `v0.2.0` with release notes from the commits
   since the last tag and the AppImage, the tarball, the runtime source and the `.debug` file
   attached. If a step fails there's no Release; fix it, delete the tag
   (`git push --delete origin v0.2.0`, `git tag -d v0.2.0`) and tag again.
4. Add a short "Highlights" list at the top of the release text on GitHub, saying what's new for
   users: the generated notes only list PR titles. The text names the `.debug` file in
   one line: it holds the binary's symbols and is only needed to read a crash's backtrace or core
   dump. (Releases up to v0.2.0 have their symbols in a draft release `symbols-<tag>`, which
   only the repo's maintainers see.)

Don't start with **Draft a new release** on GitHub's site: a draft doesn't create its tag, so
nothing is built until it's published, and then the release is public without its files until
the run attaches them (the workflow does attach them to a release that already exists). If you
do, choose the tag there as the version above, and expect the files about 15 minutes later.
