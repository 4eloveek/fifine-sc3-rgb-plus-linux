"""Exercise the rebuilt image's RGB and Line In hooks at instruction level, without USB."""

import argparse
from collections import defaultdict
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from firmware.build_rgb_zones import HOOKS, REGIONS, build, sha256, source_arguments


GP = 0x2000DFD8
MODE = GP - 32364
FRAME = GP - 40468
PALETTE = GP - 40432
ROUTE = PALETTE + 35
LINE_GAIN = GP - 24836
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
STACK = 0x20018000
LINE, MIC, DAC, USB, AUX = tuple(0x20019000 + 0x100 * i for i in range(5))


def signed(value):
    return value if value < 0x80000000 else value - (MASK + 1)


def instructions(plain, objdump):
    ranges = [(address, address + size) for address, size, _ in REGIONS.values()]
    ranges += [(address, address + len(old)) for address, old in HOOKS.values()]
    ranges += [(0x1EC78, 0x1ECEC), (INIT, 0x2EADA), (0xD0FF6, 0xD105E)]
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
    """NDS32 subset used by the RGB, USB and PCM hooks."""

    def __init__(self, code):
        self.code = code
        self.reg = defaultdict(int, {"$gp": GP, "$sp": STACK})
        self.mem = {}
        self.psw = 0x70009
        self.map(FRAME, bytes(72))
        self.map(MODE, b"\x03\0\0\0")
        self.map(GP - 38944, bytes(8))
        self.map(GP + 0x9FD8, bytes(8))
        self.map(GP - 38796, REPLY.to_bytes(4, "little"))
        self.map(REPLY, bytes(256))
        self.map(STACK, bytes(36))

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
        elif op.endswith(".sp"):
            addr = self.reg["$sp"] + delta
        elif len(regs) == 2:
            addr = self.reg[regs[0]] + (self.reg[regs[1]] << delta)
        else:
            addr = self.reg[regs[0]] + delta
        size = 4 if op.startswith(("lw", "sw")) else 2 if op.startswith(("lh", "sh")) else 1
        if op.startswith("l"):
            self.reg[a[0]] = int.from_bytes(self.read(addr, size), "little", signed=op.startswith("lhs")) & MASK
        else:
            before = self.read(addr, size)  # a store must stay within mapped memory
            value = (self.reg[a[0]] & ((1 << (8 * size)) - 1)).to_bytes(size, "little")
            route_only = addr == ROUTE and size == 1 and (value[0] ^ before[0]) & 0x3f == 0
            if FRAME <= addr < PALETTE + 36 and not route_only:
                assert self.psw & 1 == 0, "The frame and palette must be copied with interrupts masked"
            self.map(addr, value)
        if op.endswith(".bi"):
            self.reg[regs[0]] += self.operand(a[2])

    def run(self, pc, *exits):
        self.reg["$lp"] = RETURN
        saved_psw = self.psw
        val, reg = self.operand, self.reg
        for _ in range(4096):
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
            elif op in ("beqz", "bnez", "beqz38", "bnez38", "beqzs8", "bnezs8"):
                condition = reg["$r15"] if op.endswith("s8") else val(a[0])
                if (condition == 0) == op.startswith("beq"):
                    pc = val(a[-1])
            elif op.startswith(("lb", "lw", "lh", "sb", "sw", "sh")):
                self.memory_op(op, a)
            elif op in ("movi", "movi55", "sethi", "addi.gp"):
                reg[a[0]] = (val(a[1]) << 12 if op == "sethi" else
                             GP + val(a[1]) if op == "addi.gp" else val(a[1])) & MASK
            elif op in ("ori", "or", "andi", "subi333", "slli333", "mul", "addi"):
                x, y = val(a[1]), val(a[2])
                reg[a[0]] = ({"ori": lambda: x | y, "or": lambda: x | y, "andi": lambda: x & y,
                              "subi333": lambda: x - y, "slli333": lambda: x << y,
                              "mul": lambda: x * y, "addi": lambda: x + y}[op]()) & MASK
            elif op == "mov55":
                reg[a[0]] = val(a[1])
            elif op == "clips":
                limit = 1 << val(a[2])
                reg[a[0]] = max(-limit, min(limit - 1, signed(val(a[1])))) & MASK
            elif op in ("addi45", "add45", "subi45", "mul33", "or33", "srli45", "srai45", "slti45", "slts45"):
                x, y = val(a[0]), val(a[1])
                if op == "slti45":
                    reg["$r15"] = int(x < y)
                elif op == "slts45":
                    reg["$r15"] = int(signed(x) < signed(y))
                else:
                    reg[a[0]] = (x + y if op in ("addi45", "add45") else x - y if op == "subi45" else
                                 x * y if op == "mul33" else x | y if op == "or33" else
                                 signed(x) >> y if op == "srai45" else x >> y) & MASK
            elif op == "mfsr" and a[1] == "$psw":
                reg[a[0]] = self.psw
            elif op == "setgie.d":
                self.psw &= ~1
            elif op == "mtsr" and a[1] == "$psw":
                self.psw = val(a[0])
            elif op not in ("dsb", "isb", "nop16"):
                raise AssertionError(f"Unexpected instruction {op} at {pc - size:#x}")
        raise AssertionError("Hook did not reach its expected continuation")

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
    assert cpu.read(REPLY + 0x20, 5) == b"LIN1\0"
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
    check_line_in(cpu.code)


def pcm(samples):
    return b"".join(value.to_bytes(2, "little", signed=True) for value in samples)


def mix(signal, line, gain=4096):
    return pcm(max(-32768, min(32767, s + ((l * gain + 2048) >> 12)))
               for s, l in zip(signal, line, strict=True))


def set_route(cpu, route):
    cpu.receive(b"\xa5\x5a\xfc\x02\x06" + bytes([route, 0x16]))


def check_line_in(code):
    cpu = Cpu(code)
    line = (27000, -30000, 9001, -123)
    voice = (22000, -20000, 564, 999)
    phones = (23000, -30000, 923, -1)
    mic_send = (28000, -29500, -8, 192)
    aux = (-1000, 2000, -10, 321)
    for address, samples in ((LINE, line), (MIC, voice), (DAC, phones), (USB, mic_send), (AUX, aux)):
        cpu.map(address, pcm(samples))
    cpu.reg.update({"$r6": 2, "$r9": MIC, "$r10": DAC, "$r11": USB, "$fp": LINE})
    cpu.map(STACK, AUX.to_bytes(4, "little"))

    for route in range(3):
        set_route(cpu, route)
        cpu.receive(b"\xa5\x5a\xfc\x01\x02\x16")
        assert cpu.read(REPLY + 0x20, 5) == b"LIN1" + bytes([route])
        colors = b"\x96" * 36
        cpu.receive(b"\xa5\x5a\xfc\x25\x05" + colors + b"\x16")
        cpu.run(RENDER, OVERLAYS)
        assert cpu.read(FRAME, 36) == bytes([15] * 6 + [30] * 3 + [15] * 27)
        assert cpu.read(ROUTE, 1)[0] >> 6 == route
    for invalid in (b"\xa5\x5a\xfc\x02\x06\x03\x16", b"\xa5\x5a\xfc\x02\x06\x01\x15",
                    b"\xa5\x5a\xfc\x01\x06\x16", b"\xa5\x5a\xfc\x03\x06\0\0\x16"):
        cpu.receive(invalid)
        assert cpu.read(ROUTE, 1)[0] >> 6 == 2

    for route in range(3):
        for gain in (0, 2048, 4092):
            set_route(cpu, route)
            cpu.reg.update({"$r9": MIC, "$fp": LINE})
            for address, samples in ((MIC, voice), (DAC, phones), (USB, mic_send)):
                cpu.map(address, pcm(samples))
            cpu.map(LINE_GAIN, gain.to_bytes(4, "little"))
            entry = cpu.run(0x1C218, 0x1C21C, 0x1C2DE)
            assert entry == (0x1C21C if route == 0 else 0x1C2DE)
            if route == 0:
                cpu.run(0x1C2A2, 0x1C2DE)
                assert cpu.read(MIC, 8) == mix(voice, line)
            else:
                assert cpu.read(MIC, 8) == pcm(voice)
            assert cpu.run(0x1C302, 0x1C306, 0x1C314) == (0x1C306 if route == 0 else 0x1C314)
            # Simulate a mode change after the input stage; both outputs must
            # use the route selected at the start of this audio frame.
            set_route(cpu, (route + 1) % 3)
            cpu.run(0x1CB08, 0x1CB0C)
            cpu.run(0x1CE3C, 0x1CE40)
            assert cpu.read(DAC, 8) == (mix(phones, line, gain) if route == 1 else pcm(phones))
            assert cpu.read(USB, 8) == (mix(mic_send, line, gain) if route == 2 else pcm(mic_send))
            assert cpu.read(LINE, 8) == pcm(line)

    # An input with no mic bus is routed independently instead of aliased
    # into both outputs; when Both is requested the stock alias still works.
    cpu.reg["$r9"] = 0
    set_route(cpu, 0)
    assert cpu.run(0x1C218, 0x1C21C) == 0x1C21C
    cpu.run(0x1C2A2, 0x1C2DE)
    assert cpu.reg["$r9"] == LINE
    cpu.reg["$r9"] = 0
    set_route(cpu, 1)
    cpu.run(0x1C218, 0x1C2DE)
    assert cpu.run(0x1C302, 0x1C526) == 0x1C526 and cpu.reg["$r9"] == 0
    cpu.map(DAC, pcm(phones))
    cpu.run(0x1CAD2, 0x1CB0C)  # compact original auxiliary mix, then Line In
    legacy_mix = mix(phones, aux)
    with_aux = tuple(int.from_bytes(legacy_mix[i:i + 2], "little", signed=True) for i in range(0, 8, 2))
    assert cpu.read(DAC, 8) == mix(with_aux, line, 4092)
    cpu.reg["$fp"] = 0
    cpu.run(0x1C218, 0x1C526)
    observed = (cpu.read(DAC, 8), cpu.read(USB, 8))
    cpu.run(0x1CB08, 0x1CB0C)
    cpu.run(0x1CE3C, 0x1CE40)
    assert (cpu.read(DAC, 8), cpu.read(USB, 8)) == observed  # no stale pointer


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    source_arguments(parser)
    parser.add_argument("--objdump", default="nds32le-elf-objdump")
    args = parser.parse_args()
    result, plain = build(args)
    check(plain, args.objdump)
    print("NDS32: RGB Zones, legacy RGB/CBTN, all Line In routes, fader/mute, and invalid packets passed")
    print(f"SHA-256 {sha256(result)}")
