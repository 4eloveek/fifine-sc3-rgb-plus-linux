# Sourced by the package builders. GNU coreutils and an x86-64 Linux host are assumed.
packaging=$(dirname "$(realpath "$0")")
project=$(dirname "$packaging")
package=sc3-rgb-plus
version=$(python3 -IB -c 'import runpy, sys; print(runpy.run_path(sys.argv[1])["__version__"])' "$project/sc3rgb/__init__.py")
out=${SC3_PACKAGE_OUT_DIR:-"$project/dist"}
cache=${SC3_PACKAGE_CACHE_DIR:-"$project/build/package-cache"}
rule=70-fifine-sc3-rgb.rules
export LC_ALL=C TZ=UTC
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$project" log -1 --format=%ct 2>/dev/null || printf '0')}
umask 022

if [ "$(uname -m)" != x86_64 ]; then
    printf '%s\n' 'Build the Linux packages on x86-64.' >&2
    exit 1
fi

build_backend() {
    target=$(realpath -m "${CARGO_TARGET_DIR:-"$project/target"}")
    triple=x86_64-unknown-linux-gnu
    CARGO_TARGET_DIR="$target" cargo build --manifest-path "$project/Cargo.toml" \
        --locked --release --target "$triple" --bin sc3-rgb-backend
    backend="$target/$triple/release/sc3-rgb-backend"
    if [ "$("$backend" --help | sed -n '1p')" != "sc3-rgb-backend $version" ]; then
        printf '%s\n' 'GUI and Rust backend versions differ.' >&2
        exit 1
    fi
}

glibc_floor() {
    # The two Qt wheels require glibc 2.34; the native backend can raise that floor.
    versions=$(objdump -T "$backend")
    printf '%s\n' 'GLIBC_2.34' "$versions" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | cut -d_ -f2 | sort -V | tail -n1
}

install_rule() {
    install -D -m644 "$project/udev/$rule" "$1/usr/lib/udev/rules.d/$rule"
}

archive_source() {
    tar -C "$project" --sort=name --owner=0 --group=0 --numeric-owner \
        --mtime="@$SOURCE_DATE_EPOCH" --transform "s,^,$package-$version/," \
        --exclude=__pycache__ --exclude='*.pyc' --exclude='*.[mM][vV][aA]' \
        -czf "$1" Cargo.toml Cargo.lock LICENSE backend sc3rgb udev \
        packaging/stage.sh packaging/launch packaging/sc3-rgb-plus.desktop
}

download() (
    sha256=$1
    url=$2
    mkdir -p "$cache"
    file="$cache/${url##*/}"
    check() { printf '%s  %s\n' "$sha256" "$1" | sha256sum --status -c; }
    if [ ! -f "$file" ] || ! check "$file"; then
        tmp=$(mktemp "$cache/.download.XXXXXX")
        trap 'rm -f "$tmp"' EXIT
        curl -fLSs --retry 3 --connect-timeout 20 -o "$tmp" "$url"
        if ! check "$tmp"; then
            printf 'SHA-256 mismatch: %s\n' "$url" >&2
            exit 1
        fi
        mv -f "$tmp" "$file"
    fi
    printf '%s\n' "$file"
)

bundle_qt() {
    vendor="$1/usr/lib/$package/vendor"
    install -D -m644 "$project/LICENSE" "$1/usr/share/doc/$package/copyright"
    while read -r sha256 url; do
        file=$(download "$sha256" "$url")
        case "$file" in
            *.whl) unzip -q "$file" -d "$vendor" ;;
            *.txt) install -m644 "$file" "$1/usr/share/doc/$package/" ;;
        esac
    done < "$packaging/qt-runtime.sha256"
    install -m644 "$packaging/qt-licenses.md" "$1/usr/share/doc/$package/"
}
