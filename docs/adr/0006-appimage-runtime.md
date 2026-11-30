# The C AppImage runtime, as a packaging-format exception

Status: accepted (2026-11-29)

The AppImage starts with the official AppImage runtime, `type2-runtime` (C, from the AppImage
project, a pinned release checked against its SHA-256). That is a C program shipped with the
app, which CONTRIBUTING.md "Rust only" otherwise rules out, so it's an exception for the packaging format
alone. The runtime is a separate launcher process: it mounts the squashfs image we built
(squashfuse over FUSE, or extracts it with `--appimage-extract-and-run`) and starts our binary
from it. It only reads that image, never sees a PDF (PDFs are read from the real file system),
and costs only at startup: a mount of ~10–50 ms, and a few hundred ms more on a cold start while
the binary's pages come through FUSE. The tarball download carries the same files without the runtime, for
those who want none or have no FUSE.

The runtime links libfuse 3.15.0 (LGPL-2.1) in statically, along with squashfuse, zstd, zlib,
mimalloc and musl (all permissive). So:

- The AppImage carries `usr/share/doc/pagurus-pdf/APPIMAGE-RUNTIME-LICENSES.txt`
  (`packaging/appimage-runtime/LICENSES.txt`): what's in the runtime, its versions, and each
  license text as the project ships it. Only the AppDir has it; the tarball has no runtime.
- `cargo xtask release` also writes `appimage-runtime-20251108-source.tar`: the source archives
  of type2-runtime 20251108 (with its libfuse patch), libfuse 3.15.0 and squashfuse 0.5.2 (the
  runtime's code that calls libfuse), pinned by SHA-256, the
  notices, and a README on rebuilding the runtime and repacking the AppImage with it. Every
  release that has the AppImage must have this file next to it (the release workflow,
  ticket 07, attaches it). It's LGPL-2.1 section 6(d): the source is offered from the same
  place as the binary. An upstream link alone would leave it up to the AppImage project to
  keep the source there. The runtime's other libraries (zstd, zlib, mimalloc, musl:
  permissive) are Alpine 3.21 packages; the README points to Alpine's source for them.

## Considered Options

- **Tarball only:** no C beyond what CONTRIBUTING.md "Rust only" allows, but no "download one file and run it". Users need a shell to
  install it, and it's no use to those who just want to try the app. It stays as the second
  download.
- **Bare binary that installs itself** (`pagurus-pdf --install` writes the desktop entry and
  icons): one file and no runtime, but a self-installer is our own code to maintain. It has to put
  the binary somewhere, uninstall cleanly and update itself, and users can't see beforehand
  what it touches. The tarball's scripts do the same work in a form people can read first.
- **A Rust AppImage runtime** (`backhand` for squashfs, `fuser` for FUSE): the AppImage would
  have no C runtime, but it's weeks of work for a launcher. It would have to track the runtime's
  conventions (`--appimage-extract`, `APPIMAGE`/`APPDIR` variables, offset handling, fallbacks
  without FUSE), and `fuser` itself either links libfuse or reimplements mounting through
  `fusermount`. It's on `planned.md`, later.
- **Flatpak / Flathub:** the better-integrated format, sandboxed and updated by the user's
  software center. It needs a manifest, the Rust SDK extension, a sandbox review and Flathub's
  review process. The runtime it brings (freedesktop SDK) is itself mostly C, so it isn't an
  answer to "Rust only" either. On `planned.md`, later; not a replacement for a direct download.

## Consequences

- CONTRIBUTING.md "Rust only" names packaging formats as an allowed exception, bounded the same way as the
  OS libraries: nothing of ours runs in the runtime, and the tarball has no runtime.
- Each runtime update means new pins in `xtask/src/release.rs`: the runtime for each
  architecture, and in `RUNTIME_SOURCES` its source archive and the libfuse and squashfuse
  versions and SHA-256 from upstream's `scripts/common/install-dependencies.sh`. The versions in
  `packaging/appimage-runtime/LICENSES.txt` and `README.txt` have to change with it; the
  library versions come from `strings` on the runtime and upstream's Alpine release.
- The source archive's SHA-256 is that of GitHub's generated tag archive. GitHub has changed
  those once before (2023, then reverted); if the check fails, the archive needs a new pin
  after a look at what changed.
- Users without FUSE get the runtime's error and can run `--appimage-extract-and-run` or take
  the tarball; the download instructions for visitors (`planned.md`, 7c) should say so.
