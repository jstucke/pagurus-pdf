#!/bin/sh
# Installs Pagurus PDF from this directory into ${PREFIX:-$HOME/.local}: the binary in bin/, the
# desktop entry, icons, AppStream metainfo and license notices in share/. uninstall.sh removes
# exactly these files again.
set -eu

prefix=${PREFIX:-$HOME/.local}
here=$(cd "$(dirname "$0")" && pwd)
desktop=share/applications/io.github.jstucke.PagurusPDF.desktop

case $prefix in
/*) ;;
*) echo "install.sh: PREFIX must be an absolute path: $prefix" >&2; exit 1 ;;
esac
# Exec= takes the binary's path in double quotes, where these would need escaping.
case $prefix in
*[\"\`\$\\]* | *"
"*) echo "install.sh: PREFIX can't contain \", \`, \$, \\ or a newline: $prefix" >&2; exit 1 ;;
esac

cd "$here"
if [ ! -f bin/pagurus-pdf ] || [ ! -f "$desktop" ]; then
    echo "install.sh: run it from the unpacked tarball (no bin/pagurus-pdf or $desktop in $here)" >&2
    exit 1
fi
find bin share -type f | while IFS= read -r file; do
    case $file in
    bin/*) mode=755 ;;
    *) mode=644 ;;
    esac
    install -D -m "$mode" "$file" "$prefix/$file"
done

# An absolute Exec= path, so the app menu starts it even when $prefix/bin isn't on PATH: quoted,
# with % doubled (a desktop entry's field codes start with %).
exe=$(printf '%s\n' "$prefix/bin/pagurus-pdf" | sed 's/%/%%/g')
while IFS= read -r line || [ -n "$line" ]; do
    case $line in
    "Exec=pagurus-pdf "*) printf 'Exec="%s" %s\n' "$exe" "${line#Exec=pagurus-pdf }" ;;
    *) printf '%s\n' "$line" ;;
    esac
done <"$desktop" >"$prefix/$desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$prefix/share/applications" || true
fi
# Only refresh an icon cache that's already there: a new one would hide icons that other apps
# install later without refreshing it.
if [ -f "$prefix/share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f "$prefix/share/icons/hicolor" || true
fi

echo "Installed Pagurus PDF into $prefix (run $here/uninstall.sh to remove it)."
