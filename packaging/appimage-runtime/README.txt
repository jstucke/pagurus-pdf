Source of the AppImage runtime
==============================

Pagurus PDF's AppImage starts with the AppImage runtime, type2-runtime 20251108 as the
AppImage project released it. The runtime links libfuse 3.15.0 (LGPL-2.1) in statically;
this download is its source, so you can rebuild the runtime, with a changed libfuse if you
like, and run the AppImage with it (LGPL-2.1, section 6). APPIMAGE-RUNTIME-LICENSES.txt lists
everything in the runtime with its license.

  type2-runtime-20251108.tar.gz   the runtime: runtime.c, the build scripts, and
                                  patches/libfuse/mount.c.diff, the patch it applies to libfuse
  fuse-3.15.0.tar.xz              libfuse 3.15.0, as released by libfuse
                                  (https://github.com/libfuse/libfuse/releases/tag/fuse-3.15.0)

The other libraries in the runtime (squashfuse, zstd, zlib, mimalloc, musl) are under
permissive licenses; the build fetches them (squashfuse from GitHub, the others as Alpine
Linux 3.21 packages).

Rebuilding the runtime
----------------------

The runtime builds in an Alpine Linux 3.21 container with docker (podman-docker works too);
see BUILD.md in type2-runtime-20251108.tar.gz for that and a chroot alternative. In short:

    tar xzf type2-runtime-20251108.tar.gz
    cd type2-runtime-20251108
    mkdir out && cd out && ARCH=x86_64 ../scripts/docker/build-with-docker.sh

scripts/common/install-dependencies.sh downloads fuse-3.15.0.tar.xz (the same file as here,
checked against its SHA-256), applies the patch and builds libfuse. To use a changed libfuse,
edit that script to unpack your version instead. The runtime is out/runtime-x86_64.

Running Pagurus PDF with it
---------------------------

Unpack the AppImage and pack it again with your runtime in front, using appimagetool
(https://github.com/AppImage/appimagetool):

    ./Pagurus_PDF-0.1.0-x86_64.AppImage --appimage-extract     # writes squashfs-root/
    appimagetool --runtime-file out/runtime-x86_64 squashfs-root Pagurus_PDF.AppImage
