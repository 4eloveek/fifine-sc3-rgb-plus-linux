"""Build the RGB+ 1.5 image with 103 brightness steps entirely offline.

RGB+ 1.5 divides every color channel by 10 before it reaches the IS31FL3236A PWM
registers, so 0-255 collapses to 26 levels. This build divides by 2.5 and lowers
the LED current from IMAX to IMAX/4, which keeps the average brightness.
Container/cipher: dank0i/sc3 at 476f5b44e8c96d1b29aedffd687d578757abec9c.
"""

from __future__ import annotations

import argparse
import binascii
import hashlib
from pathlib import Path
import sys

SOURCE_SHA = "02dacd0f2692e4ea064647378718047ded3c197081b53a26a95a0e8bdf6f9acf"
PLAIN_SHA = "1cdcb7080bb5489ab12fcbd090b6533dacdc1abc5c807683dc3f870a8f8f1518"
RESULT_SHA = "97ed4583ab35fba08617cac7d4d72fd046c8a3f78189bd81a272d0b867cf6b04"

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


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build(source: Path, study: Path) -> tuple[bytes, bytes, bytes]:
    """Return the image, its decoded code and the decoded code of the source."""
    raw = source.read_bytes()
    if digest(raw) != SOURCE_SHA:
        raise ValueError("Input must be the exact RGB+ 1.5 CBTN v4 image from v2.5.2 (SHA-256 mismatch)")
    sys.path.insert(0, str(study.resolve()))
    try:
        from decrypt import container, image, labels
    finally:
        sys.path.pop(0)
    mva = container.parse(raw)
    code = mva.record(container.TYPE_CODE)
    table = labels.load(study / "decrypt/labels/sc3_v22.labels.gz")
    plain, _ = image.decrypt_code(code.payload, table)
    if digest(plain) != PLAIN_SHA:
        raise ValueError("Decoded RGB+ 1.5 code does not match the reference")
    patched = bytearray(plain)
    for address, (old, new) in EDITS.items():
        old, new = bytes.fromhex(old), bytes.fromhex(new)
        if plain[address:address + len(old)] != old or len(old) != len(new):
            raise ValueError(f"Unexpected original bytes at {address:#x}")
        patched[address:address + len(new)] = new
    result = container.rebuild(mva, {container.TYPE_CODE: image.encrypt_code(patched, code.payload, table)})
    rebuilt = container.parse(result)
    decoded, _ = image.decrypt_code(rebuilt.record(container.TYPE_CODE).payload, table)
    end = code.file_offset + len(code.payload)
    if (
        decoded != patched
        or len(result) != len(raw)
        or result[:code.file_offset] != raw[:code.file_offset]
        or result[end:-4] != raw[end:-4]
        or rebuilt.stored_crc != binascii.crc_hqx(result[:-4], 0)
        or digest(result) != RESULT_SHA
    ):
        raise ValueError("The rebuilt image does not match the reference")
    return result, bytes(patched), bytes(plain)


def source_arguments(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("source", type=Path, help="exact RGB+ 1.5 CBTN v4 MVA from v2.5.2")
    parser.add_argument("--study", type=Path, required=True, help="checkout of dank0i/sc3")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("-o", "--output", type=Path, required=True)
    args = parser.parse_args()
    result, _, _ = build(args.source, args.study)
    with args.output.open("xb") as stream:
        stream.write(result)
    print(f"{len(result)} bytes, SHA-256 {digest(result)}, CRC16 0x{int.from_bytes(result[-4:-2], 'little'):04x}")


if __name__ == "__main__":
    main()
