# Windows runtime

The Rust/PySide6 application is distributed under the repository's MIT license.
Its UI, artwork and Windows HID protocol reference derive from
[wopln/FIFINE-SC3-RGB-Plus v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2).

The bundle includes CPython (PSF license), PySide6 Essentials and Shiboken6 6.12.1
(LGPLv3), and the PyInstaller 6.17.0 bootloader (GPL with its distribution exception).
Upstream notices shipped in the installed Python distributions are copied here.
The dynamically loaded Qt/PySide libraries can be replaced under `_internal`.

Sources and build instructions:

- https://www.python.org/downloads/source/
- https://code.qt.io/cgit/pyside/pyside-setup.git/tree/?h=v6.12.1
- https://download.qt.io/official_releases/qt/6.12/6.12.1/single/
- https://doc.qt.io/qtforpython-6/building_from_source/index.html
- https://github.com/pyinstaller/pyinstaller/tree/v6.17.0

Firmware images are obtained separately and are not included in this package.
