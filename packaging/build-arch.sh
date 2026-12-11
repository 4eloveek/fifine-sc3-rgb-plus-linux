#!/bin/sh
set -eu
. "$(dirname "$(realpath "$0")")/build-common.sh"

work=$(realpath -m "${SC3_ARCH_BUILD_DIR:-"$project/build/package-arch"}")
install -d "$work"
src="$work/$package-$version.tar.gz"
archive_source "$src"
sha256=$(sha256sum "$src" | cut -d' ' -f1)
sed -e "s/^pkgver=.*/pkgver=$version/" -e "s/^sha256sums=.*/sha256sums=('$sha256')/" \
    "$packaging/arch/PKGBUILD" > "$work/PKGBUILD"

out=$(realpath -m "$out")
install -d "$out"
(cd "$work" && PKGDEST="$out" makepkg --cleanbuild --clean --force "$@")
