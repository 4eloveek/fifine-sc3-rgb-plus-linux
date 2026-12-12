"""Execute the exact candidate sender bytes with a USB endpoint/toggle model.

No USB access. NDS32 encodings follow the Andes ISA / GNU binutils opcode tables.
The original sender is executed against the same model to reproduce lost events.
"""
import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from firmware.build_cbtn_interrupt import ADDRESS, ORIGINAL, REPLACEMENT, build


def signed(x, bits):
    return x - (1 << bits) if x & (1 << (bits - 1)) else x


class Endpoint:
    def __init__(self):
        self.toggle = 0
        self.expected = 0
        self.fifo = b""
        self.received = []
        self.csr = []

    def write(self, value):
        self.csr.append(value)
        if value & 0x40:
            self.toggle = 0
        if value & 8:
            self.fifo = b""
        if value & 1:
            if self.toggle == self.expected:
                self.received.append(self.fifo)
                self.expected ^= 1
            # ISO does not use acknowledged toggle sequencing.
            if not value & 0x4000:
                self.toggle ^= 1


def send(code, endpoint, key, *, number=1, length=1):
    regs = [0x1000 + i for i in range(32)]
    regs[0], regs[1], regs[2], regs[31] = number, 0x20014000, length, 0x20018000
    original = regs.copy()
    stack = []
    pc = ADDRESS
    selected = None
    fifo_calls = []
    for _ in range(80):
        offset = pc - ADDRESS
        assert 0 <= offset < len(code), f"Jump outside sender: {pc:#x}"
        n = 2 if code[offset] & 0x80 else 4
        word = int.from_bytes(code[offset:offset+n], "big")
        start = pc
        pc += n
        if n == 2:
            if word == 0xFC00:  # push25 r6, 0
                stack.append({r: regs[r] for r in (6, 28, 29, 30)})
                regs[31] -= 16
            elif word == 0xFC80:  # pop25 r6, 0 and return
                for r, value in stack.pop().items():
                    regs[r] = value
                regs[31] += 16
                break
            elif word == 0x961F:  # fexti33 r0, 3
                regs[0] &= 15
            elif word & 0xFF00 == 0xE900:  # bnezs8
                if regs[15]:
                    pc = start + signed(word & 255, 8) * 2
            elif word & 0xFC00 == 0x8400:  # movi55
                regs[(word >> 5) & 31] = signed(word & 31, 5)
            elif word == 0x8EC7:  # subi45 r6, 7
                regs[6] -= 7
            elif word == 0xDD9E:  # ret5 lp
                break
            else:
                raise AssertionError(f"Unsupported instruction {word:04x} at {start:x}")
        else:
            op, rt, ra, imm = word >> 25, (word >> 20) & 31, (word >> 15) & 31, word & 0x7FFF
            if word == 0x3A6F98BC:  # original smw.adm r6,[sp],r6,2
                stack.append({r: regs[r] for r in (6, 30)})
                regs[31] -= 8
            elif word == 0x3A6F9884:  # original lmw.bim
                for r, value in stack.pop().items():
                    regs[r] = value
                regs[31] += 8
            elif op == 0x23:  # sethi
                regs[rt] = (word & 0xFFFFF) << 12
            elif op == 0x22:  # movi
                regs[rt] = signed(word & 0xFFFFF, 20)
            elif op == 0x2E:  # slti -> rt
                regs[rt] = int((regs[ra] & 0xFFFFFFFF) < signed(imm, 15))
            elif op == 8:  # sbi INDEX
                assert regs[ra] + signed(imm, 15) == 0x4000030E
                selected = regs[rt]
            elif op == 9:  # shi TXCSR
                assert regs[ra] + signed(imm, 15) * 2 == 0x40000312
                assert selected == number & 15
                endpoint.write(regs[rt])
            elif op == 0x2D:  # bnec
                assert word & (1 << 19)
                if regs[rt] != signed((word >> 8) & 0x7FF, 11):
                    pc = start + signed(word & 255, 8) * 2
            elif word >> 24 == 0x49:  # jal FIFO writer
                target = start + signed(word & 0xFFFFFF, 24) * 2
                assert target == 0x3F298, f"Wrong FIFO entry: {target:#x}"
                assert regs[0] == number & 15 and regs[1] == original[1]
                fifo_calls.append((regs[0], regs[1], regs[2]))
                endpoint.fifo = bytes([key]) * regs[2]
                # Callee-saved registers survive; scratch registers need not.
                for r in (0, 1, 2, 3, 4, 5, 15):
                    regs[r] = 0xDEAD
                regs[30] = pc
            else:
                raise AssertionError(f"Unsupported instruction {word:08x} at {start:x}")
    else:
        raise AssertionError("Sender did not return")
    assert not stack and regs[0] == 0
    assert all(regs[r] == original[r] for r in (*range(6, 15), *range(16, 32)))
    assert fifo_calls == [(number & 15, original[1], min(length, 0xC0))]


def check():
    old = Endpoint()
    fixed = Endpoint()
    sequence = [19, 19, 12, 12, 18, 18, 13, 13] * 8
    for key in sequence:
        send(ORIGINAL, old, key)
        send(REPLACEMENT, fixed, key)
    assert old.received == [b"\x13"]
    assert fixed.received == [bytes([key]) for key in sequence]
    assert fixed.csr == [0x2008, 0x2001] * len(sequence)
    # Idle and shortcut mode toggles must not reset the USB sequence.
    for _ in range(3):
        send(REPLACEMENT, fixed, 19)
    assert len(fixed.received) == len(sequence) + 3
    # A USB reconnect starts both sides at DATA0 again.
    reconnect = Endpoint()
    for key in sequence:
        send(REPLACEMENT, reconnect, key)
    assert reconnect.received == fixed.received[:len(sequence)]
    for number in (0, 2, 3, 4, 5, 15, 0x84):
        for length in (0, 1, 192, 193, 65535):
            before, after = Endpoint(), Endpoint()
            send(ORIGINAL, before, 0x33, number=number, length=length)
            send(REPLACEMENT, after, 0x33, number=number, length=length)
            assert before.csr == after.csr == [0x6048, 0x6041]
            assert before.fifo == after.fifo
    print("CBTN instruction/USB model: original loses repeats; candidate delivers 64 A-D, "
          "idle/restart and reconnect; other endpoints, payload bounds and saved registers preserved")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--study", type=Path, required=True)
    args = parser.parse_args()
    result, plain = build(args.source, args.study)
    assert plain[ADDRESS:ADDRESS + 56] == REPLACEMENT
    check()
