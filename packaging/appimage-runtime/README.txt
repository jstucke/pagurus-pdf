Source of the AppImage runtime
==============================

Pagurus PDF's AppImage starts with the AppImage runtime, type2-runtime 20251108 as the
AppImage project released it. The runtime links libfuse 3.15.0 (LGPL-2.1) in statically;
this download is its source and that of squashfuse, the library in the runtime that calls
libfuse, so you can rebuild the runtime, with a changed libfuse if you like, and run the
AppImage with it (LGPL-2.1, section 6). APPIMAGE-RUNTIME-LICENSES.txt lists everything in
the runtime with its license.

  type2-runtime-20251108.tar.gz   the runtime: runtime.c, the build scripts, and
                                  patches/libfuse/mount.c.diff, the patch it applies to libfuse
  fuse-3.15.0.tar.xz              libfuse 3.15.0, as released by libfuse
                                  (https://github.com/libfuse/libfuse/releases/tag/fuse-3.15.0)
  squashfuse-0.5.2.tar.gz         squashfuse 0.5.2 (https://github.com/vasi/squashfuse)

The build downloads the last two itself and checks them against their SHA-256; they are the
same files as here. The other libraries in the runtime (zstd, zlib, mimalloc and musl, all
under permissive licenses) are Alpine Linux 3.21 packages, whose source is at
https://gitlab.alpinelinux.org/alpine/aports (branch 3.21-stable).

Rebuilding the runtime
----------------------

The runtime builds in an Alpine Linux 3.21 container with docker; see BUILD.md in
type2-runtime-20251108.tar.gz for that and a chroot alternative. (Rootless podman's docker
command can't write the result: the build runs as your user id, which doesn't own the output
directory inside such a container.) In short, for x86_64 (or aarch64):

    tar xzf type2-runtime-20251108.tar.gz
    cd type2-runtime-20251108
    mkdir out && (cd out && ARCH=x86_64 ../scripts/docker/build-with-docker.sh)

This writes out/runtime-x86_64. The container build downloads fuse-3.15.0.tar.xz, applies
patches/libfuse/mount.c.diff and builds libfuse from it. To change libfuse, put your changes
into that patch (a diff against fuse-3.15.0, applied with patch -p1): only scripts/ and
patches/ are copied into the container.

Running Pagurus PDF with it
---------------------------

Unpack the AppImage and pack it again with your runtime in front, using appimagetool
(https://github.com/AppImage/appimagetool), from type2-runtime-20251108:

    /path/to/Pagurus_PDF-<version>-x86_64.AppImage --appimage-extract   # writes squashfs-root/
    appimagetool --runtime-file out/runtime-x86_64 squashfs-root Pagurus_PDF.AppImage
