# PyInstaller specification. Build on Windows with packaging/build-windows.py.
from pathlib import Path

root = Path(SPECPATH).resolve().parents[1]
icon = root / "build/windows/sc3-rgb-plus.ico"
a = Analysis(
    [str(root / "packaging/windows/entry.py")],
    pathex=[str(root), str(root / "tests")],
    binaries=[],
    datas=[(str(root / "sc3rgb/assets"), "sc3rgb/assets")],
    hiddenimports=["PySide6.QtTest"],
    excludes=["tkinter"],
    noarchive=False,
)
pyz = PYZ(a.pure)
exe = EXE(
    pyz, a.scripts, [], exclude_binaries=True,
    name="sc3-rgb-plus", console=False, debug=False, strip=False, upx=False,
    icon=str(icon),
)
coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name="sc3-rgb-plus")
