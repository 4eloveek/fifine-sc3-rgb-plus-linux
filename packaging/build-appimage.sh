#!/bin/sh
set -eu
. "$(dirname "$(realpath "$0")")/build-common.sh"

build_backend
if [ "$(glibc_floor)" != 2.34 ]; then
    printf '%s\n' 'Build the portable AppImage on Debian 12 (glibc 2.34 ABI floor).' >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root="$work/AppDir"
app="$root/usr/lib/$package"
sh "$packaging/stage.sh" "$root" "$backend"
strip --strip-unneeded "$app/sc3-rgb-backend"
bundle_qt "$root"

while read -r sha256 url; do
    file=$(download "$sha256" "$url")
    case "$file" in
        */runtime-x86_64) runtime=$file ;;
        *.tar.gz) tar --no-same-owner -xzf "$file" -C "$app" ;;
        */LICENSE) install -m644 "$file" "$root/usr/share/doc/$package/appimage-runtime-license.txt" ;;
    esac
done < "$packaging/appimage/inputs.sha256"

install -m755 "$packaging/appimage/AppRun" "$root/AppRun"
ln -s "usr/share/applications/$package.desktop" "$root/$package.desktop"
ln -s "usr/share/pixmaps/$package.png" "$root/$package.png"
ln -s "$package.png" "$root/.DirIcon"

find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
mksquashfs "$root" "$work/app.squashfs" -comp zstd -Xcompression-level 19 \
    -all-root -no-xattrs -processors 4 -no-progress -quiet
image="$package-$version-x86_64.AppImage"
cat "$runtime" "$work/app.squashfs" > "$work/$image"
install -d "$out"
install -m755 "$work/$image" "$out/$image"
install -m644 "$project/udev/$rule" "$out/$rule"
printf '%s\n' "$out/$image"
