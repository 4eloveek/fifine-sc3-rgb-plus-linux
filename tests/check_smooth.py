"""Run RGB+ 1.5 / LIN2 renderers without USB and check 103 brightness steps."""

import argparse
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_rgb_zones import (
    FRAME, GP, LEGACY_SOLID, MASK, MODE, OVERLAYS, PALETTE, REPLY, Cpu,
    signed, instructions as zones_instructions,
)
from firmware.build_smooth import build, digest, source_arguments

RED, GREEN, BLUE = GP - 38938, GP - 38941, GP - 38939


def instructions(plain, objdump):
    with TemporaryDirectory(prefix="sc3-smooth-check-") as directory:
        firmware = Path(directory) / "code.bin"
        firmware.write_bytes(plain)
        text = subprocess.check_output(
            [objdump, "-D", "-b", "binary", "-m", "n1h", "-EB",
             f"--start-address={LEGACY_SOLID:#x}", f"--stop-address={OVERLAYS:#x}", firmware],
            text=True,
        )
    return {int(addr, 16): (len(bytes.fromhex(raw)), op, [a.strip() for a in args.split(",")])
            for addr, raw, op, args in re.findall(r"^\s*([\da-f]+):\t([\da-f ]+)\t(\S+)([^\n]*)", text, re.M)}


class Renderer(Cpu):
    """Adds the instructions the stock renderer uses. It writes the frame without masking interrupts."""

    def run(self, pc, *exits):
        val, reg = self.operand, self.reg
        for count in range(4096):
            if pc in exits:
                return count
            size, op, a = self.code[pc]
            pc += size
            if op == "smmul":
                reg[a[0]] = ((signed(val(a[1])) * signed(val(a[2]))) >> 32) & MASK
            elif op == "zeb33":
                reg[a[0]] = val(a[1]) & 0xFF
            elif op in ("addi333", "addi"):
                reg[a[0]] = (val(a[1]) + val(a[2])) & MASK
            elif op == "slti":
                reg[a[0]] = int(val(a[1]) < val(a[2]))
            elif op == "movpi45":
                reg[a[0]] = val(a[1])
            elif op.startswith("sb"):
                self.psw &= ~1
                self.memory_op(op, a)
                self.psw |= 1
            elif op in ("j", "j8"):
                pc = val(a[0])
            elif op in ("beqc", "bnec"):
                pc = val(a[2]) if (val(a[0]) == val(a[1])) == (op == "beqc") else pc
            elif op in ("beqz", "bnez", "beqz38", "bnez38", "beqzs8", "bnezs8"):
                value = reg["$r15"] if op.endswith("s8") else val(a[0])
                pc = val(a[-1]) if (value == 0) == op.startswith("beq") else pc
            else:
                self.code[-2] = size, op, a
                self.code[-2 + size] = 2, "nop16", []
                super().run(-2, -2 + size)
        raise AssertionError("The renderer did not finish")


def render(code, color):
    cpu = Renderer(dict(code))
    cpu.map(MODE, b"\x0c")
    for address, value in zip((RED, GREEN, BLUE), color):
        cpu.map(address, bytes([value]))
    return cpu.run(LEGACY_SOLID, OVERLAYS), cpu.read(FRAME, 36)


def check_lin2_zones(patched, objdump):
    cpu = Cpu(zones_instructions(patched, objdump))
    # Smooth LIN2 keeps the Line In route in untouched RAM at GP-40470.
    cpu.map(GP - 40472, bytes(4))
    command = b"\xa5\x5a\xfc\x25\x05" + b"\x00" * 36 + b"\x16"
    normal_levels, position2_levels = set(), set()
    for value in range(256):
        cpu.receive(command[:5] + bytes([value]) * 36 + b"\x16")
        expected = bytes(
            value * 4 // 5 if 6 <= index < 9 else value * 2 // 5
            for index in range(36)
        )
        assert cpu.read(PALETTE, 36) == expected, value
        normal_levels.add(expected[0])
        position2_levels.add(expected[6])
    assert (len(normal_levels), len(position2_levels)) == (103, 205)
    # The last palette byte (48V green) must reach the frame unmasked.
    assert cpu.run(0x2EC7C, 0x2EE90) == 0x2EE90
    assert cpu.read(FRAME, 36) == expected
    # Setting the route must not disturb that byte or collide with color bits.
    cpu.receive(b"\xa5\x5a\xfc\x02\x06\x02\x16")
    cpu.receive(b"\xa5\x5a\xfc\x01\x02\x16")
    assert cpu.read(REPLY + 0x1C, 8) == b"RZ12S104"
    assert cpu.read(REPLY + 0x24, 1) == b"\x02"
    assert cpu.read(PALETTE, 36) == expected
    cpu.receive(command[:5] + bytes([255]) * 36 + b"\x16")
    cpu.receive(b"\xa5\x5a\xfc\x01\x02\x16")
    assert cpu.read(REPLY + 0x24, 1) == b"\x02"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("--objdump", default="nds32le-elf-objdump")
    args = parser.parse_args()
    result, patched, plain = build(args.source, args.study, args.target)
    before, after = instructions(plain, args.objdump), instructions(patched, args.objdump)
    levels = set(), set()
    for x in range(256):
        color = x, (x * 7 + 3) % 256, 255 - x
        (steps, old), (new_steps, new) = render(before, color), render(after, color)
        assert steps == new_steps, "The instruction count must not change"
        assert old == bytes(color[i % 3] // (5 if 6 <= i < 9 else 10) for i in range(36))
        assert new == bytes(color[i % 3] * 2 // 5 if not 6 <= i < 9 else color[i % 3] * 4 // 5 for i in range(36))
        levels[0].add(old[0])
        levels[1].add(new[0])
    assert (len(levels[0]), len(levels[1])) == (26, 103)
    if args.target == "lin2":
        check_lin2_zones(patched, args.objdump)
        print("LIN2 palette: 103 levels (205 for position 2), reply marker RZ12S104, 48V route byte")
    print(f"NDS32 {args.target}: all 256 inputs passed, {len(levels[0])} -> {len(levels[1])} levels, {steps} instructions per frame")
    print(f"SHA-256 {digest(result)}")
