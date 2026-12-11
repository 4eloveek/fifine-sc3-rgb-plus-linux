#!/bin/sh
set -eu
. "$(dirname "$(realpath "$0")")/build-common.sh"
. /etc/os-release

case "$ID" in
    fedora) vendor=fedora; suse=0 ;;
    opensuse-tumbleweed) vendor=opensuse; suse=1 ;;
    *) printf '%s\n' 'Use a Fedora or openSUSE Tumbleweed build environment.' >&2; exit 1 ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
install -d "$work/SOURCES" "$out/$vendor"
archive_source "$work/SOURCES/$package-$version.tar.gz"
rpmbuild -bb --define "_topdir $work" --define "sc3_version $version" --define "sc3_suse $suse" \
    "$packaging/rpm/sc3-rgb-plus.spec"
install -m644 "$work/RPMS/x86_64/"*.rpm "$out/$vendor/"
