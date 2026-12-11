"""Exercise the rebuilt image's RGB hooks at instruction level, without USB."""

import argparse
from collections import defaultdict
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from firmware.build_rgb_zones import build, sha256, source_arguments


GP = 0x2000DFD8
MODE = GP - 32364
FRAME = GP - 40468
PALETTE = GP - 40432
REPLY = GP + 0x566C
REPORT = 0x20014000
RETURN = 0x50000000
INIT = 0x2EAD6
RENDER = 0x2EC7C
LEGACY_RENDER = 0x2EC80
LEGACY_SOLID = 0x2ED5A
OVERLAYS = 0x2EE90
SEND = 0x2EA2C
MASK = 0xFFFFFFFF


def instructions(plain, objdump):
    ranges = [(0x11E66, 0x11F24), (0x1EC74, 0x1ECEC), (INIT, 0x2EADE),
              (RENDER, LEGACY_RENDER), (0xD0FF6, 0xD105E)]
    code = {}
    with TemporaryDirectory(prefix="sc3-rgb-zones-check-") as directory:
        firmware = Path(directory) / "readback.bin"
        firmware.write_bytes(plain)
        for lo, hi in ranges:
            text = subprocess.check_output(
                [objdump, "-D", "-b", "binary", "-m", "n1h", "-EB",
                 f"--start-address={lo:#x}", f"--stop-address={hi:#x}", firmware],
                text=True,
            )
            for addr, raw, op, args in re.findall(
                r"^\s*([\da-f]+):\t([\da-f ]+)\t(\S+)([^\n]*)", text, re.M
            ):
                code[int(addr, 16)] = len(bytes.fromhex(raw)), op, [a.strip() for a in args.split(",")]
    return code


class Cpu:
    """NDS32 subset used by these hooks and their legacy command branches."""

    def __init__(self, code):
        self.code = code
        self.reg = defaultdict(int, {"$gp": GP})
        self.mem = {}
        self.psw = 0x70009
        self.map(FRAME, bytes(72))
        self.map(MODE, b"\x03\0\0\0")
        self.map(GP - 38944, bytes(8))
        self.map(GP + 0x9FD8, bytes(8))
        self.map(GP - 38796, REPLY.to_bytes(4, "little"))
        self.map(REPLY, bytes(256))

    def map(self, addr, data):
        self.mem.update((addr + i, value) for i, value in enumerate(data))

    def read(self, addr, size):
        return bytes(self.mem[addr + i] for i in range(size))

    def operand(self, token):
        if token.startswith("$"):
            return self.reg[token]
        return int(token.removeprefix("#"), 0)

    def memory_op(self, op, a):
        regs = re.findall(r"\$\w+", a[1])
        offset = re.search(r"#(-?(?:0x[\da-f]+|\d+))", a[1])
        delta = int(offset[1], 0) if offset else 0
        if op.endswith(".gp"):
            addr = GP + delta
        elif len(regs) == 2:
            addr = self.reg[regs[0]] + (self.reg[regs[1]] << delta)
        else:
            addr = self.reg[regs[0]] + delta
        size = 4 if op.startswith(("lwi", "swi")) else 2 if op.startswith("shi") else 1
        if op.startswith("l"):
            self.reg[a[0]] = int.from_bytes(self.read(addr, size), "little")
        else:
            self.read(addr, size)  # a store must stay within mapped memory
            if FRAME <= addr < PALETTE + 36:
                assert self.psw & 1 == 0, "The frame and palette must be copied with interrupts masked"
            self.map(addr, (self.reg[a[0]] & ((1 << (8 * size)) - 1)).to_bytes(size, "little"))
        if op.endswith(".bi"):
            self.reg[regs[0]] += self.operand(a[2])

    def run(self, pc, *exits):
        self.reg["$lp"] = RETURN
        saved_psw = self.psw
        val, reg = self.operand, self.reg
        for _ in range(600):
            if pc in exits:
                assert self.psw == saved_psw, "Hook did not restore PSW"
                return pc
            size, op, a = self.code[pc]
            pc += size
            if op in ("j", "j8", "jal", "ret5"):
                if op == "jal":
                    reg["$lp"] = pc
                pc = val(a[0])
            elif op in ("beqc", "bnec"):
                if (val(a[0]) == val(a[1])) == (op == "beqc"):
                    pc = val(a[2])
            elif op in ("beqz38", "bnez38", "beqzs8"):
                condition = reg["$r15"] if op == "beqzs8" else val(a[0])
                if (condition == 0) == (op != "bnez38"):
                    pc = val(a[-1])
            elif op.startswith(("lb", "lw", "sb", "sw", "shi")):
                self.memory_op(op, a)
            elif op in ("movi", "movi55", "sethi", "addi.gp"):
                reg[a[0]] = (val(a[1]) << 12 if op == "sethi" else
                             GP + val(a[1]) if op == "addi.gp" else val(a[1])) & MASK
            elif op in ("ori", "subi333", "slli333"):
                x, y = val(a[1]), val(a[2])
                reg[a[0]] = (x | y if op == "ori" else x - y if op == "subi333" else x << y) & MASK
            elif op in ("addi45", "subi45", "mul33", "srli45", "slti45"):
                x, y = val(a[0]), val(a[1])
                if op == "slti45":
                    reg["$r15"] = int(x < y)
                else:
                    reg[a[0]] = (x + y if op == "addi45" else x - y if op == "subi45" else
                                 x * y if op == "mul33" else x >> y) & MASK
            elif op == "mfsr" and a[1] == "$psw":
                reg[a[0]] = self.psw
            elif op == "setgie.d":
                self.psw &= ~1
            elif op == "mtsr" and a[1] == "$psw":
                self.psw = val(a[0])
            elif op not in ("dsb", "isb"):
                raise AssertionError(f"Unexpected instruction {op} at {pc - size:#x}")
        raise AssertionError("RGB hook did not reach its expected continuation")

    def receive(self, packet):
        # Start at the FC dispatcher entry, after the stock HID/ACP envelope parser.
        assert packet[:3] == b"\xa5\x5a\xfc"
        self.map(REPORT, packet.ljust(256, b"\0"))
        self.reg.update({"$r0": REPORT + 4, "$r1": packet[3]})
        self.run(0x1EC74, RETURN)


def check(plain, objdump):
    cpu = Cpu(instructions(plain, objdump))
    assert cpu.run(RENDER, LEGACY_RENDER) == LEGACY_RENDER
    colors = bytes((i * 41 + 9) % 256 for i in range(36))
    command = b"\xa5\x5a\xfc\x25\x05" + colors + b"\x16"
    cpu.receive(command)
    assert cpu.read(MODE, 1) == b"\x0d"
    expected = bytes(value // (5 if 6 <= i < 9 else 10) for i, value in enumerate(colors))
    assert cpu.read(PALETTE, 36) == expected
    assert len({expected[i:i + 3] for i in range(0, 36, 3)}) == 12
    # Try rejected frames with different colors so a partial overwrite is visible.
    other = command[:5] + bytes(36) + b"\x16"
    for bad in (other[:-1], other[:-1] + b"\x15", other[:3] + b"\x24" + other[4:],
                other[:4] + b"\x06" + other[5:]):
        cpu.receive(bad)
        assert cpu.read(PALETTE, 36) == expected and cpu.read(MODE, 1) == b"\x0d"
    assert cpu.run(RENDER, OVERLAYS) == OVERLAYS
    assert cpu.read(FRAME, 36) == expected and cpu.reg["$lp"] == LEGACY_RENDER

    # A stock status overlay modifies the frame, never the saved palette.
    cpu.map(FRAME + 27, b"\x32\x32\x32")
    cpu.run(RENDER, OVERLAYS)
    assert cpu.read(FRAME, 36) == expected

    # Exhaust the eight-bit range, including both sides of each PWM rounding point.
    cpu.psw &= ~1
    for value in range(256):
        cpu.receive(command[:5] + bytes([value]) * 36 + b"\x16")
        assert cpu.read(PALETTE, 36) == bytes([value // 10] * 6 + [value // 5] * 3 + [value // 10] * 27)
    assert cpu.psw & 1 == 0
    cpu.psw |= 1

    cpu.receive(b"\xa5\x5a\xfc\x01\x02\x16")
    assert cpu.read(REPLY, 8) == b"SC3R\x11\x15\x01\x00"
    assert cpu.read(REPLY + 16, 5) == b"CBTN\x04"
    assert cpu.read(REPLY + 0x1C, 4) == b"RZ12"
    for subcommand, state in [(3, 1), (4, 0)]:
        cpu.receive(bytes([0xA5, 0x5A, 0xFC, 1, subcommand, 0x16]))
        cpu.receive(b"\xa5\x5a\xfc\x01\x02\x16")
        assert cpu.read(REPLY + 24, 1) == bytes([state]) and cpu.read(MODE, 1) == b"\x0d"
    cpu.receive(b"\xa5\x5a\xfc\x01\x00\x16")
    assert cpu.read(MODE, 1) == b"\x01"
    cpu.run(RENDER, LEGACY_RENDER)
    cpu.receive(command)
    cpu.receive(b"\xa5\x5a\xfc\x04\x01\x11\x22\x33\x16")
    assert cpu.read(MODE, 4) == b"\x0c\x11\x22\x33"
    cpu.run(RENDER, LEGACY_SOLID)

    cpu.reg.update({"$r0": 0x26, "$r1": 36})
    cpu.run(INIT, SEND)
    assert (cpu.reg["$r0"], cpu.reg["$r1"], cpu.reg["$lp"]) == (0x26, 36, 0x2EADE)
    rom = cpu.reg["$r2"]
    assert rom == 0x133E48 and plain[rom:rom + 36] == b"\x01" * 36


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("--objdump", default="nds32le-elf-objdump")
    args = parser.parse_args()
    result, plain = build(args)
    check(plain, args.objdump)
    print("NDS32 RGB Zones: 12 distinct colors, PWM scaling, rejected packets, legacy RGB/CBTN and LED init passed")
    print(f"SHA-256 {sha256(result)}")
