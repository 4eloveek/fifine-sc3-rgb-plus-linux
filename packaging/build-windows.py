"""Build the x64 Windows preview: Rust + PySide6, portable ZIP and Inno Setup.

Run with a Windows Python environment containing windows/requirements.txt.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import urllib.request


def run(*args, **kwargs):
    subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", type=Path, help="Use an already compiled Windows backend")
    parser.add_argument("--iscc", type=Path, help="Path to Inno Setup 6 ISCC.exe")
    parser.add_argument("--skip-installer", action="store_true", help="Build and test only the portable bundle")
    args = parser.parse_args()
    if sys.platform != "win32" or sys.maxsize < 2**32:
        parser.error("Use 64-bit Python on Windows")
    root = Path(__file__).resolve().parents[1]
    version = runpy.run_path(str(root / "sc3rgb/__init__.py"))["__version__"]
    out = root / "dist/windows"
    work = root / "build/windows"
    out.mkdir(parents=True, exist_ok=True)
    work.mkdir(parents=True, exist_ok=True)
    backend = args.backend
    if backend is None:
        run("cargo", "build", "--release", "--locked", "--target", "x86_64-pc-windows-msvc", "--bin", "sc3-rgb-backend", cwd=root)
        backend = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")) / "x86_64-pc-windows-msvc/release/sc3-rgb-backend.exe"
    backend = backend.resolve()
    help_text = subprocess.check_output([str(backend), "--help"], text=True)
    if help_text.splitlines()[0] != f"sc3-rgb-backend {version}":
        raise RuntimeError("GUI and Rust backend versions differ")
    from PySide6.QtGui import QImage

    icon = work / "sc3-rgb-plus.ico"
    image = QImage(str(root / "sc3rgb/assets/fifine_sc3_rgb_plus.png"))
    if not image.scaled(256, 256).save(str(icon), "ICO"):
        raise RuntimeError("Could not create the Windows icon")
    run(sys.executable, "-m", "PyInstaller", "--noconfirm", "--distpath", out,
        "--workpath", work / "pyinstaller", root / "packaging/windows/sc3-rgb-plus.spec", cwd=root)
    bundle = out / "sc3-rgb-plus"
    shutil.copy2(backend, bundle / "sc3-rgb-backend.exe")
    # Native MSVC backend commands also run without the PyInstaller GUI's DLL
    # search directory. Ship the Python redistributable beside that executable.
    runtime = bundle / "_internal/VCRUNTIME140.dll"
    if not runtime.is_file():
        raise RuntimeError("The bundle is missing the Visual C++ runtime")
    shutil.copy2(runtime, bundle / runtime.name)
    shutil.copy2(icon, bundle / icon.name)
    shutil.copy2(root / "LICENSE", bundle / "LICENSE")
    shutil.copy2(root / "docs/windows.md", bundle / "README.md")
    shutil.copy2(root / "docs/cbtn-windows.md", bundle / "cbtn-windows.md")
    notices = bundle / "licenses"
    notices.mkdir(exist_ok=True)
    shutil.copy2(root / "packaging/windows/runtime-licenses.md", notices / "README.md")
    # Some Qt Windows wheels carry only their commercial-license notice.
    # Reuse the pinned LGPL/GPL texts from the Linux package manifest.
    for line in (root / "packaging/qt-runtime.sha256").read_text(encoding="ascii").splitlines():
        digest, url = line.split()
        if not url.endswith(".txt"):
            continue
        cached = root / "build/package-cache" / url.rsplit("/", 1)[-1]
        contents = cached.read_bytes() if cached.is_file() else b""
        if hashlib.sha256(contents).hexdigest() != digest:
            with urllib.request.urlopen(url, timeout=30) as response:
                contents = response.read(1_000_000)
        if hashlib.sha256(contents).hexdigest() != digest:
            raise RuntimeError(f"License SHA-256 mismatch: {url}")
        (notices / url.rsplit("/", 1)[-1]).write_bytes(contents)
    # Preserve upstream notices supplied with each installed distribution.
    from importlib.metadata import distribution

    for name in ("PySide6-Essentials", "shiboken6", "pyinstaller"):
        package = distribution(name)
        for file in package.files or []:
            if any(word in str(file).lower() for word in ("license", "copying", "copyright")):
                source = Path(package.locate_file(file))
                if source.is_file():
                    destination = notices / name / str(file).replace("..", "_")
                    destination.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(source, destination)
    python_license = Path(sys.base_prefix) / "LICENSE.txt"
    if python_license.is_file():
        shutil.copy2(python_license, notices / "Python-LICENSE.txt")
    if any(p.suffix.lower() == ".mva" for p in bundle.rglob("*")):
        raise RuntimeError("Firmware must not be bundled")
    result = work / "packaged-smoke.json"
    result.unlink(missing_ok=True)
    try:
        run(bundle / "sc3-rgb-plus.exe", "--self-test", result, cwd=work, timeout=120)
    except subprocess.CalledProcessError:
        if result.is_file():
            print(result.read_text(encoding="utf-8"), file=sys.stderr)
        raise
    if not json.loads(result.read_text(encoding="utf-8"))["ok"]:
        raise RuntimeError(result.read_text(encoding="utf-8"))
    archive = Path(shutil.make_archive(str(out / f"sc3-rgb-plus-{version}-windows-preview-x64"), "zip", out, bundle.name))
    artifacts = [archive]
    if not args.skip_installer:
        iscc = args.iscc or shutil.which("ISCC.exe") or Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Inno Setup 6/ISCC.exe"
        run(iscc, f"/DAppVersion={version}", f"/DAppSource={bundle}", f"/DPackageOutput={out}", root / "packaging/windows/sc3-rgb-plus.iss", cwd=root)
        artifacts.append(out / f"sc3-rgb-plus-{version}-windows-preview-x64-Setup.exe")
    sums = []
    for artifact in artifacts:
        with artifact.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        sums.append(f"{digest}  {artifact.name}\n")
        print(artifact)
    (out / "SHA256SUMS").write_text("".join(sums), encoding="ascii")


if __name__ == "__main__":
    main()
