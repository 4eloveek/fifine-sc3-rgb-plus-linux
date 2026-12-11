"""Build and verify the experimental SC3 RGB Zones image entirely offline."""

from __future__ import annotations

import argparse
import binascii
import hashlib
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


HERE = Path(__file__).resolve().parent
SOURCE_SHA = "02dacd0f2692e4ea064647378718047ded3c197081b53a26a95a0e8bdf6f9acf"
PLAIN_SHA = "1cdcb7080bb5489ab12fcbd090b6533dacdc1abc5c807683dc3f870a8f8f1518"
ROM_LED_INIT = 0x133E48
APPLICATION_START = 1551 + 0x10000
APPLICATION_LEN = 0x124418
REGIONS = {
    ".zone_code": (0x11E66, 190, "2f777341f03f326dd581183d6f7c68ba92f1e978fdf4963be11c2e9f694e4acc"),
    ".line_code": (0x113B6, 186, "57d01cdbfa187c85d34b5560097609d3d9023bf74417822cc4c37ddb8e37e688"),
    ".line_audio": (0x1C2A2, 60, "9e6741a131ecff4e0e3d09660cf1a17416a75f8e2ccc32c4c6e6866e75ba7608"),
    ".line_dac": (0x1CAD2, 54, "926abc0e9eef3415ab2f9f36653aedd20793e0bc3110ec3e286b50be9b71396f"),
}
HOOKS = {
    ".hook_usb": (0x1EC74, bytes.fromhex("5a 18 04 12")),
    ".hook_init": (0x2EADA, bytes.fromhex("49 ff ff a9")),
    ".hook_frame": (0x2EC7C, bytes.fromhex("49 ff 80 23")),
    ".hook_audio_start": (0x1C218, bytes.fromhex("4f c2 01 87")),
    ".hook_line_gain": (0x1C302, bytes.fromhex("3e 0f 9e f4")),
    ".hook_dac_mix": (0x1CB08, bytes.fromhex("3e 0f 96 24")),
    ".hook_usb_mix": (0x1CE3C, bytes.fromhex("3e 0f 9f 24")),
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def assemble(assembler: str, linker: str, objcopy: str) -> dict[str, bytes]:
    with TemporaryDirectory(prefix="sc3-rgb-zones-") as directory:
        temp = Path(directory)
        obj, elf = temp / "zones.o", temp / "zones.elf"
        subprocess.run(
            [assembler, "-EB", "-march=v3", "-mno-all-relax", "-o", obj, HERE / "rgb_zones.s"],
            check=True,
        )
        subprocess.run(
            [linker, "-m", "nds32belf", "--no-relax", "-T", HERE / "rgb_zones.ld", "-o", elf, obj],
            check=True,
        )
        sections = {}
        for name in (*REGIONS, *HOOKS):
            out = temp / f"{name}.bin"
            subprocess.run([objcopy, "-O", "binary", "-j", name, elf, out], check=True)
            sections[name] = out.read_bytes()
    return sections


def patches(plain: bytes, sections: dict[str, bytes]) -> dict[int, bytes]:
    if sha256(plain) != PLAIN_SHA:
        raise ValueError("Decoded RGB+ 1.5 code does not match the reference")
    if plain[ROM_LED_INIT : ROM_LED_INIT + 36] != b"\x01" * 36:
        raise ValueError("Original LED current table does not match the reference")
    edits = {}
    for name, (address, size, digest) in REGIONS.items():
        data = sections[name]
        if not 2 <= len(data) <= size or len(data) % 2:
            raise ValueError(f"Code at {address:#x} exceeds its reserved block or is not aligned")
        if sha256(plain[address : address + size]) != digest:
            raise ValueError(f"Reserved block at {address:#x} does not match the reference")
        edits[address] = data
    for name, (address, expected) in HOOKS.items():
        if plain[address : address + len(expected)] != expected or len(sections[name]) != len(expected):
            raise ValueError(f"Unexpected code or replacement size at {address:#x}")
        edits[address] = sections[name]
    return edits


def verify_changed_words(before: bytes, after: bytes, edits: dict[int, bytes]) -> None:
    cursor = 4  # the encrypted code record starts with the four-byte load address
    if before[:cursor] != after[:cursor] or len(before) != len(after):
        raise ValueError("The code record's load address or size changed")
    for address, replacement in sorted(edits.items()):
        start = 4 + (address & ~3)
        end = 4 + ((address + len(replacement) + 3) & ~3)
        if start < cursor or before[cursor:start] != after[cursor:start]:
            raise ValueError("Unexpected change outside the patched code words")
        cursor = end
    if before[cursor:] != after[cursor:]:
        raise ValueError("Unexpected change after the patched code words")


def build(args: argparse.Namespace) -> tuple[bytes, bytes]:
    raw = args.source.read_bytes()
    if len(raw) != 1_726_821 or sha256(raw) != SOURCE_SHA:
        raise ValueError("Input must be the exact RGB+ 1.5 CBTN v4 image from v2.5.2 (SHA-256 mismatch)")

    # Use the public SC3 V22 tool and per-address labels from dank0i/sc3.
    study = args.study.resolve()
    label_path = study / "decrypt/labels/sc3_v22.labels.gz"
    if not label_path.is_file():
        raise ValueError("--study must point to a checkout of dank0i/sc3")
    sys.path.insert(0, str(study))
    try:
        from decrypt import container, image, labels
    finally:
        sys.path.remove(str(study))

    mva = container.parse(raw)
    code = mva.record(container.TYPE_CODE)
    expected_layout = [(1, 10, 3), (3, 18, 1524), (2, 1547, 1262620), (4, 1264172, 462645)]
    if (
        raw[:5] != b"MV\xb1\x58\x04"
        or raw[-4:] != b"\x45\xfb\0\0"
        or mva.stored_crc != binascii.crc_hqx(raw[:-4], 0)
        or code.flash_base != 0
        or [(r.type, r.file_offset, len(r.payload)) for r in mva.records] != expected_layout
    ):
        raise ValueError("Unexpected RGB+ 1.5 container structure")

    table = labels.load(label_path)
    plain, _ = image.decrypt_code(code.payload, table)
    edits = patches(plain, assemble(args.assembler, args.linker, args.objcopy))
    patched = bytearray(plain)
    for address, data in edits.items():
        patched[address : address + len(data)] = data
    encoded = image.encrypt_code(patched, code.payload, table)
    verify_changed_words(code.payload, encoded, edits)

    result = container.rebuild(mva, {container.TYPE_CODE: encoded})
    rebuilt = container.parse(result)
    end = code.file_offset + len(code.payload)
    if (
        len(result) != len(raw)
        or result[:code.file_offset] != raw[:code.file_offset]
        or result[end:-4] != raw[end:-4]
        or result[-2:] != b"\0\0"
        or rebuilt.stored_crc != binascii.crc_hqx(result[:-4], 0)
    ):
        raise ValueError("Rebuilt container differs outside the code record and its CRC")
    decoded, _ = image.decrypt_code(rebuilt.record(container.TYPE_CODE).payload, table)
    if decoded != patched:
        raise ValueError("Rebuilt code did not decode back to the expected bytes")
    return result, decoded


def rust_patch(source: bytes, result: bytes) -> str:
    """Export only XOR deltas for the exact source, excluding the container CRC."""
    start, end = APPLICATION_START, APPLICATION_START + APPLICATION_LEN
    if (
        sha256(source) != SOURCE_SHA or len(source) != len(result)
        or source[:start] != result[:start] or source[end:-4] != result[end:-4]
    ):
        raise ValueError("RGB Zones patch must only change the application code and the MVA CRC")
    delta = bytes(a ^ b for a, b in zip(source[start:end], result[start:end], strict=True))
    regions = []
    for offset, byte in enumerate(delta):
        if byte:
            if regions and offset - regions[-1][1] <= 4:
                regions[-1][1] = offset
            else:
                regions.append([offset, offset])
    lines = [
        "// Generated by firmware/build_rgb_zones.py --rust-patch; see docs/rgb-zones.md.",
        "// XOR deltas relative to the start of the application code in the MVA.",
        "#[rustfmt::skip]",
        "pub(super) const CODE_XOR: &[(usize, &[u8])] = &[",
    ]
    for first, last in regions:
        lines.append(f"    (0x{first:05x}, &[")
        for offset in range(first, last + 1, 12):
            chunk = delta[offset : min(offset + 12, last + 1)]
            lines.append("        " + ", ".join(f"0x{byte:02x}" for byte in chunk) + ",")
        lines.append("    ]),")
    return "\n".join([*lines, "];", ""])


def source_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("source", type=Path, help="Published RGB+ 1.5 CBTN v4 .MVA from v2.5.2")
    parser.add_argument("--study", type=Path, required=True, help="Path to a checkout of dank0i/sc3")
    parser.add_argument("--assembler", default="nds32le-elf-as")
    parser.add_argument("--linker", default="nds32le-elf-ld")
    parser.add_argument("--objcopy", default="nds32le-elf-objcopy")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("-o", "--output", type=Path, help="New .MVA file (omit for verification only)")
    parser.add_argument("--rust-patch", type=Path, help="Export the Rust XOR delta to a new file")
    args = parser.parse_args()
    try:
        result, _ = build(args)
        if args.output is not None:
            with args.output.open("xb") as output:
                output.write(result)
        if args.rust_patch is not None:
            delta = rust_patch(args.source.read_bytes(), result)
            with args.rust_patch.open("x", encoding="utf-8") as output:
                output.write(delta)
    except (OSError, ValueError, ImportError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"RGB Zones build failed: {exc}\n")
    print(f"RGB Zones prototype: {len(result)} bytes, SHA-256 {sha256(result)}")
    if args.output is not None:
        print(f"Verified image written to {args.output}")


if __name__ == "__main__":
    main()
