#!/bin/sh
# Stage the application under /usr in a package root. Builders add runtime dependencies.
set -eu
umask 022

packaging=$(dirname "$(realpath "$0")")
project=$(dirname "$packaging")
root=$1
backend=$2
app="$root/usr/lib/sc3-rgb-plus"

install -D -m755 "$backend" "$app/sc3-rgb-backend"
install -m755 "$packaging/launch" "$app/launch"
install -d "$app/sc3rgb/assets" "$root/usr/bin"
install -m644 "$project"/sc3rgb/*.py "$app/sc3rgb/"
install -m644 "$project"/sc3rgb/assets/*.png "$app/sc3rgb/assets/"
ln -s ../lib/sc3-rgb-plus/launch "$root/usr/bin/sc3-rgb-plus"
install -D -m644 "$packaging/sc3-rgb-plus.desktop" "$root/usr/share/applications/sc3-rgb-plus.desktop"
install -D -m644 "$project/sc3rgb/assets/fifine_sc3_rgb_plus.png" "$root/usr/share/pixmaps/sc3-rgb-plus.png"
