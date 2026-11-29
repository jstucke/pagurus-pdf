#!/bin/sh
# Removes what install.sh installed into ${PREFIX:-$HOME/.local}: the files this directory holds
# under bin/ and share/, and nothing else.
set -eu

prefix=${PREFIX:-$HOME/.local}
here=$(cd "$(dirname "$0")" && pwd)

case $prefix in
/*) ;;
*) echo "uninstall.sh: PREFIX must be an absolute path: $prefix" >&2; exit 1 ;;
esac

cd "$here"
if [ ! -f bin/pagurus-pdf ] || [ ! -d share ]; then
    echo "uninstall.sh: run it from the unpacked tarball (no bin/pagurus-pdf or share/ in $here)" >&2
    exit 1
fi
find bin share -type f | while IFS= read -r file; do
    rm -f "$prefix/$file"
done
rmdir "$prefix/share/doc/pagurus-pdf" 2>/dev/null || true

if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$prefix/share/applications" ]; then
    update-desktop-database -q "$prefix/share/applications" || true
fi
if [ -f "$prefix/share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$prefix/share/icons/hicolor" || true
fi

echo "Removed Pagurus PDF from $prefix."
