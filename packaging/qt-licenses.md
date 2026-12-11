# Qt for Python runtime

This package uses the upstream PySide6 Essentials and Shiboken6 6.12.1 wheels
under LGPLv3. The license texts are in this directory. Qt's third-party
notices are shipped by the Qt project with its source. The upstream sources
and build instructions are at:

- [PySide6 and Shiboken6 sources (v6.12.1)](https://code.qt.io/cgit/pyside/pyside-setup.git/tree/?h=v6.12.1)
- [Qt 6.12.1 sources](https://download.qt.io/official_releases/qt/6.12/6.12.1/single/)
- [Qt for Python build instructions](https://doc.qt.io/qtforpython-6/building_from_source/index.html)

The launcher loads the libraries dynamically. They can be replaced in the
`vendor` directory. For an AppImage, first run it with `--appimage-extract`,
then replace the libraries under `squashfs-root/usr/lib/sc3-rgb-plus/vendor/`
and use `squashfs-root/AppRun`.
