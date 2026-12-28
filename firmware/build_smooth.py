"""Build 103-step brightness images offline: RGB+ 1.5 and LIN2.

RGB+ 1.5 divides every color channel by 10 before the IS31FL3236A PWM
registers, so 0-255 collapses to 26 levels (52 for position 2). The smooth
build divides by 2.5 instead and lowers the LED current from IMAX to IMAX/4,
using the driver's SL bits, which preserves the calculated average brightness
and gives 103 levels (205 for position 2).

The RGB Zones palette normalizer has its own division in zone_command, so the
LIN2 variant also changes its multiplier from 6554 to 26215 (2/5 instead of
1/10), moves the Line In route out of the 48V palette byte, and marks the reply
as ``S104`` so USB probing can attest this build. The first S103 build had a
48V/Line In route collision and is treated as legacy.

Address analysis and the original RGB+ 1.5 patch are from Nikusb9's issue #1
and PR #2. Container/cipher: dank0i/sc3 at
476f5b44e8c96d1b29aedffd687d578757abec9c.
"""

from __future__ import annotations

import argparse
import binascii
import hashlib
from pathlib import Path
import sys

RGB_SOURCE_SHA = "02dacd0f2692e4ea064647378718047ded3c197081b53a26a95a0e8bdf6f9acf"
RGB_PLAIN_SHA = "1cdcb7080bb5489ab12fcbd090b6533dacdc1abc5c807683dc3f870a8f8f1518"
RGB_RESULT_SHA = "97ed4583ab35fba08617cac7d4d72fd046c8a3f78189bd81a272d0b867cf6b04"

LIN2_SOURCE_SHA = "10af01dc6cdf7cb089108cc1c0cb6bc741ac73907c30cd731d9dcdfe7fdd3cd3"
LIN2_PLAIN_SHA = "f3f9009a23cdf7863c502acac265d1abdcf2eca3cd02815cac03164055c9d259"
LIN2_RESULT_SHA = "960c92f56e1c653761ccb33bf7a50da5868645a476d4093a0fb5ffeb1bf69d28"

TARGETS = {
    "rgb": {
        "source_sha": RGB_SOURCE_SHA,
        "plain_sha": RGB_PLAIN_SHA,
        "result_sha": RGB_RESULT_SHA,
        "crc": 0xFB45,
        "edits": {},
    },
    "lin2": {
        "source_sha": LIN2_SOURCE_SHA,
        "plain_sha": LIN2_PLAIN_SHA,
        "result_sha": LIN2_RESULT_SHA,
        "crc": 0x3964,
        "edits": {},
    },
}

# address: (original, replacement)
EDITS = {
    # Boot animation: srli45 rX, #3 -> #1 (x/10 -> x/2.5)
    0x2EC2E: ("9223", "9221"),
    0x2EC40: ("9223", "9221"),
    0x2EC52: ("9203", "9201"),
    # Solid color, position 2: srli45 rX, #2 -> #0 (x/5 -> x/1.25)
    0x2EDE8: ("9222", "9220"),
    0x2EDF6: ("9222", "9220"),
    0x2EE04: ("9202", "9200"),
    # Solid color, other positions: x/10 -> x/2.5
    0x2EE26: ("9223", "9221"),
    0x2EE34: ("9223", "9221"),
    0x2EE42: ("9203", "9201"),
    0x2EE5A: ("9223", "9221"),
    0x2EE6C: ("9223", "9221"),
    0x2EE7E: ("9203", "9201"),
    # Status indicator overlay: movi r2, #50 -> #200
    0x2E9C0: ("44200032", "442000c8"),
    # LED control registers 26h-49h: on, SL=00 (IMAX) -> on, SL=11 (IMAX/4)
    0x133E48: ("01" * 36, "07" * 36),
}

LIN2_EDITS = {
    # zone_command multiplier: 6554/65536 (~1/10) -> 26215/65536 (~2/5).
    # Position 2 still doubles the input first, giving 4x/5.
    0x11E8A: ("4440199a", "44406667"),
    # Reply marker: LIN2 -> S104 (103-step brightness with 48V/route fix).
    0x113D8: ("462324e45821094c", "4623430358210153"),
    # RGB Zones used the top two bits of palette[35] (48V green channel) for
    # the Line In route. With 103 levels that channel needs 7 bits, so move the
    # route to the untouched byte GP-40470 and stop masking the frame byte.
    # zone_command: skip combining old route bits into the normalized value.
    0x11EA2: ("5a182307", "48000007"),
    # zone_frame: keep all 7 bits of the last palette byte.
    0x11EFC: ("00207fff", "48000006"),
    # line_command/line_gain/line_usb_mix: read/write the route at GP-40470
    # directly instead of packing it into palette bits.
    0x113E4: ("2e276233", "2e2761ea"),
    0x113E8: ("9246", "9200"),
    0x11402: (
        "94962e3762335431803ffe9f3e276233",
        "92003e2761ea92009200920092009200",
    ),
    # line_frame audio hook: read the route byte directly, not route << 6.
    0x1C2CC: ("2e0762339206", "2e0761ea9200"),
}

TARGETS["lin2"]["edits"] = LIN2_EDITS


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build(source: Path, study: Path, target: str = "rgb") -> tuple[bytes, bytes, bytes]:
    """Return the image, its decoded code and the decoded code of the source."""
    spec = TARGETS[target]
    raw = source.read_bytes()
    if len(raw) != 1_726_821 or digest(raw) != spec["source_sha"]:
        raise ValueError(f"Input must be the exact verified {target.upper()} image (SHA-256 mismatch)")
    sys.path.insert(0, str(study.resolve()))
    try:
        from decrypt import container, image, labels
    finally:
        sys.path.pop(0)
    mva = container.parse(raw)
    code = mva.record(container.TYPE_CODE)
    expected_layout = [(1, 10, 3), (3, 18, 1524), (2, 1547, 1262620), (4, 1264172, 462645)]
    if (
        raw[:5] != b"MV\xb1\x58\x04"
        or raw[-4:] != spec["crc"].to_bytes(2, "little") + b"\0\0"
        or mva.stored_crc != binascii.crc_hqx(raw[:-4], 0)
        or code.flash_base != 0
        or [(r.type, r.file_offset, len(r.payload)) for r in mva.records] != expected_layout
    ):
        raise ValueError("Unexpected input MVA container structure")
    table = labels.load(study / "decrypt/labels/sc3_v22.labels.gz")
    plain, _ = image.decrypt_code(code.payload, table)
    if digest(plain) != spec["plain_sha"]:
        raise ValueError("Decoded code does not match the reference")
    edits = {**EDITS, **spec["edits"]}
    patched = bytearray(plain)
    for address, (old, new) in edits.items():
        old, new = bytes.fromhex(old), bytes.fromhex(new)
        if plain[address : address + len(old)] != old or len(old) != len(new):
            raise ValueError(f"Unexpected original bytes at {address:#x}")
        patched[address : address + len(new)] = new
    result = container.rebuild(
        mva, {container.TYPE_CODE: image.encrypt_code(patched, code.payload, table)}
    )
    rebuilt = container.parse(result)
    decoded, _ = image.decrypt_code(rebuilt.record(container.TYPE_CODE).payload, table)
    end = code.file_offset + len(code.payload)
    if (
        decoded != patched
        or len(result) != len(raw)
        or result[: code.file_offset] != raw[: code.file_offset]
        or result[end:-4] != raw[end:-4]
        or result[-2:] != b"\0\0"
        or rebuilt.stored_crc != binascii.crc_hqx(result[:-4], 0)
        or digest(result) != spec["result_sha"]
    ):
        raise ValueError("The rebuilt image does not match the reference")
    return result, bytes(patched), bytes(plain)


def rust_patch(source: bytes, result: bytes, constant: str = "LIN2_XOR") -> str:
    """Export raw MVA XOR deltas against the exact verified base image."""
    if len(source) != len(result):
        raise ValueError("Smooth image length changed")
    delta = bytes(a ^ b for a, b in zip(source, result, strict=True))
    regions: list[list[int]] = []
    for offset, byte in enumerate(delta):
        if byte:
            if regions and offset - regions[-1][1] <= 4:
                regions[-1][1] = offset
            else:
                regions.append([offset, offset])
    lines = [
        "// Generated by firmware/build_smooth.py --target lin2 --rust-patch; see docs/smooth-brightness.md.",
        "// XOR deltas against MVA file offsets of the verified LIN2 image (including its CRC16).",
        "#[rustfmt::skip]",
        f"pub(super) const {constant}: &[(usize, &[u8])] = &[",
    ]
    for first, last in regions:
        lines.append(f"    (0x{first:05x}, &[")
        for offset in range(first, last + 1, 12):
            chunk = delta[offset : min(offset + 12, last + 1)]
            lines.append("        " + ", ".join(f"0x{byte:02x}" for byte in chunk) + ",")
        lines.append("    ]),")
    return "\n".join([*lines, "];", ""])


def source_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("source", type=Path, help="exact verified RGB+ 1.5 or LIN2 MVA")
    parser.add_argument("--study", type=Path, required=True, help="checkout of dank0i/sc3")
    parser.add_argument("--target", choices=tuple(TARGETS), default="rgb",
                        help="rgb for RGB+ 1.5, lin2 for RGB Zones LIN2 (default: rgb)")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("-o", "--output", type=Path, required=True)
    parser.add_argument("--rust-patch", type=Path,
                        help="export the LIN2 raw MVA XOR delta to a new Rust file")
    args = parser.parse_args()
    try:
        result, _, _ = build(args.source, args.study, args.target)
        if args.rust_patch is not None:
            if args.target != "lin2":
                raise ValueError("--rust-patch is only defined for --target lin2")
            with args.rust_patch.open("x", encoding="utf-8") as stream:
                stream.write(rust_patch(args.source.read_bytes(), result))
    except (OSError, ValueError, ImportError) as exc:
        parser.exit(1, f"Smooth brightness build failed: {exc}\n")
    with args.output.open("xb") as stream:
        stream.write(result)
    print(
        f"{args.target}: {len(result)} bytes, SHA-256 {digest(result)}, "
        f"CRC16 0x{int.from_bytes(result[-4:-2], 'little'):04x}"
    )


if __name__ == "__main__":
    main()
