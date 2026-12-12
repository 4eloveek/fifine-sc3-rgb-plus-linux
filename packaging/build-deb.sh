#!/bin/sh
set -eu
. "$(dirname "$(realpath "$0")")/build-common.sh"

revision=${SC3_DEB_REVISION:-2}
case "$revision" in
    ''|*[!0-9]*)
        printf '%s\n' 'SC3_DEB_REVISION must contain only digits.' >&2
        exit 1
        ;;
esac

build_backend
glibc=$(glibc_floor)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root="$work/root"
sh "$packaging/stage.sh" "$root" "$backend"
strip --strip-unneeded "$root/usr/lib/$package/sc3-rgb-backend"
bundle_qt "$root"
install_rule "$root"

install -d "$root/DEBIAN" "$out"
for hook in postinst postrm; do
    install -m755 "$packaging/deb/reload-udev" "$root/DEBIAN/$hook"
done
# Estimate the size independently of the staging filesystem's block allocation.
installed_size=$(find "$root/usr" \( -type d -o -type l \) -printf '1024\n' -o -type f -printf '%s\n' |
    awk '{ kib += int(($1 + 1023) / 1024) } END { print kib }')
cat > "$root/DEBIAN/control" <<EOF
Package: $package
Version: $version-$revision
Architecture: amd64
Maintainer: SC3 RGB+ for Linux contributors <4eloveek@users.noreply.github.com>
Section: utils
Priority: optional
Homepage: https://github.com/4eloveek/fifine-sc3-rgb-plus-linux
Installed-Size: $installed_size
Depends: python3 (>= 3.10), python3 (<< 3.16), libc6 (>= $glibc), libstdc++6, libgcc-s1, curl, ca-certificates, libglib2.0-bin, udev, libdbus-1-3, libegl1, libgl1, libfontconfig1, libfreetype6, libx11-6, libx11-xcb1, libxext6, libxkbcommon-x11-0, libxcb-cursor0, libxcb-icccm4, libxcb-keysyms1, libxcb-randr0, libxcb-shape0, libxcb-shm0, libxcb-sync1, libxcb-xfixes0, libxcb-xinerama0, libwayland-client0, libwayland-cursor0, libwayland-egl1
Recommends: fonts-noto-core
Description: FIFINE SC3 RGB+ mixer controller
 Control mixer lighting and presets, assign Linux applications to CUSTOM A-D,
 and manage SC3 firmware. Includes the Rust USB backend and Qt desktop app.
EOF

(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
dpkg-deb --root-owner-group --uniform-compression --threads-max=1 -Zxz -z6 \
    --build "$root" "$out/${package}_${version}-${revision}_amd64.deb"
