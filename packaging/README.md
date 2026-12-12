# Build the x86-64 Linux packages

Run the builders from a checkout with Rust 1.88 or newer. They all use the same Cargo lockfile, GUI modules, artwork, desktop entry and launcher. Output goes to `dist/` unless `SC3_PACKAGE_OUT_DIR` is set. The application obtains the firmware separately at run time; the builders do not copy `build/`, downloads or `.MVA` images into the packages.

For the Windows preview, see [Windows build instructions](../docs/windows.md)
and `python packaging/build-windows.py` on Windows.

## `.deb` and AppImage

Build on Debian 12 for a backend compatible with Mint 22, Ubuntu 24.04 and Debian 12. A native Mint build of the `.deb` also works on Mint; the builder declares the glibc version required by its actual backend. The AppImage builder checks the glibc 2.34 ABI floor.

```bash
sudo apt install build-essential git python3 curl ca-certificates unzip squashfs-tools
sh packaging/build-deb.sh
sh packaging/build-appimage.sh
```

`SC3_DEB_REVISION` selects the Debian package revision while keeping the application
version unchanged. It defaults to `2` for this update so the package upgrades an
installed `0.3.1-1`; set it to `1` only when reproducing the original package.
`SC3_PACKAGE_OUT_DIR` can direct the artifact to a separate output folder.

The `.deb` uses the distro's Python and bundles PySide6 Essentials and Shiboken6. The AppImage also bundles a relocatable CPython from [Python Build Standalone](https://github.com/astral-sh/python-build-standalone/releases/tag/20261211) and uses the [AppImage type 2 runtime](https://github.com/AppImage/type2-runtime/releases/tag/20251108). It emits the udev rule alongside the executable. See the [English](../README.md#appimage) or [Russian](../README.ru.md#appimage) instructions for installing the rule.

With a rustup toolchain and rootless Podman, you can build both packages from a Mint host in a Debian 12 container:

```bash
podman run --rm -v "$PWD:/src" -v "$(rustc --print sysroot):/toolchain:ro" -w /src \
  -e PATH=/toolchain/bin:/usr/sbin:/usr/bin:/sbin:/bin \
  -e CARGO_TARGET_DIR=/src/target/package-bookworm \
  docker.io/library/debian:12-slim sh -ec '
    apt-get update
    apt-get install -y --no-install-recommends build-essential git python3 curl ca-certificates unzip squashfs-tools
    sh packaging/build-deb.sh
    sh packaging/build-appimage.sh'
```

## RPM for Fedora and openSUSE Tumbleweed

Build in the target distro with `rpm-build`, `gcc`, `rust`, `cargo`, `git` and `desktop-file-utils`. Use `python3` on Fedora or `python313` on Tumbleweed.

```bash
sh packaging/build-rpm.sh
```

The spec uses Fedora's `python3-pyside6`, `glib2` and `systemd-udev` or Tumbleweed's `python313-pyside6`, `glib2-tools` and `udev`. Output is in `dist/fedora/` or `dist/opensuse/`. Build against the distro release on which the RPM will be installed.

## Arch Linux and Manjaro

Install `base-devel`, `rust`, `pyside6`, `git` and `desktop-file-utils` from the target distro. Run the builder as a regular user:

```bash
sh packaging/build-arch.sh
```

The script prepares a local source archive, writes its SHA-256 into a copy of [`PKGBUILD`](arch/PKGBUILD), and runs `makepkg` in `build/package-arch/` (override with `SC3_ARCH_BUILD_DIR`).

## Rebuilding and testing

- For byte-for-byte comparisons use the same checkout, compiler and packager versions, and distro package set. `SOURCE_DATE_EPOCH` defaults to the checkout's last commit time; export the same value to reproduce a build from a copy without Git metadata. The downloads in `qt-runtime.sha256` and `appimage/inputs.sha256` are versioned and checked before use; they are cached under `build/package-cache/` (override with `SC3_PACKAGE_CACHE_DIR`).
- Run `sc3-rgb-plus --demo` from a directory outside the checkout after installing a system package. With the installed package's Python, run `QT_QPA_PLATFORM=offscreen python3 -IB /path/to/tests/smoke_gui.py /usr/lib/sc3-rgb-plus` to check the packaged backend, images and translations together (use `python3.13` for Tumbleweed). Install Noto Sans for layout checks in a minimal container without desktop fonts.
- To check an AppImage without FUSE, run it with `--appimage-extract-and-run --demo`. The extracted `squashfs-root/AppRun --install-desktop` can also install a shortcut that launches that extracted copy. After moving an AppImage or switching from a source installation, toggle **Start with Linux** off and back on to update the login command.

## AppImage runtime dependencies

The AppImage uses the host's glibc, C++ runtime, fontconfig, GL/EGL, D-Bus and X11/Wayland libraries. On a minimal Debian/Ubuntu installation the X11 Qt plugin may need these additional packages:

```bash
sudo apt install libxcb-cursor0 libxcb-icccm4 libxcb-keysyms1 libxcb-randr0 \
  libxcb-shape0 libxcb-shm0 libxcb-sync1 libxcb-xfixes0 libxkbcommon-x11-0
```

`curl`, CA certificates and `gio` are used for firmware downloads and `.desktop` shortcuts, respectively. FUSE provides direct launches; extraction is supported with the same AppImage on systems without FUSE.
