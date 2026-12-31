"""Rebuild jazz.spc with Python 3. No game samples or external tools."""
from math import sin, tau
from pathlib import Path
from struct import pack

# Night Transfer, an original eight-bar swing loop at 100 BPM.
image = bytearray(0x10200)
image[:37] = b"SNES-SPC700 Sound File Data v0.30\x1a\x1a\x1b\x1e"
image[0x25:0x27] = pack("<H", 0x1000)
image[0x2b] = 0xff
ram = memoryview(image)[0x100:0x10100]
dsp = memoryview(image)[0x10100:0x10180]
ram[0xfa] = 200  # Timer 0 counts 25 ms at 8 kHz.
ram[0xf1] = 1
dsp[0x5d] = 2  # Sample directory at $0200
dsp[0x6c] = 0x20  # Disable echo writes
dsp[0x0c] = dsp[0x1c] = 100

# Each pitched instrument loops one 64-sample period in four filter-zero
# BRR blocks. The cymbal uses DSP noise in place of its waveform.
for index, harmonics in enumerate([(5, 2, 1), (5, 1, 0, 1), (4, 2, 1, 1), (6,)]):
    start = 0x300 + 36 * index
    ram[0x200 + 4 * index:0x204 + 4 * index] = pack("<HH", start, start)
    wave = [round(sum(a * sin(tau * i * h / 64) for h, a in enumerate(harmonics, 1)))
            for i in range(64)]
    for block in range(4):
        addr = start + block * 9
        ram[addr] = 0xc3 if block == 3 else 0xc0
        for i in range(8):
            j = block * 16 + 2 * i
            ram[addr + i + 1] = (wave[j] & 15) << 4 | (wave[j + 1] & 15)

# Bass, three electric piano voices, reed, brushed cymbal.
for voice, (sample, left, right, decay, sustain) in enumerate([
    (0, 72, 67, 0xaf, 0x92), (1, 36, 22, 0xbf, 0x70),
    (1, 32, 24, 0xbf, 0x70), (1, 29, 22, 0xbf, 0x70),
    (2, 40, 59, 0x9b, 0xb0), (3, 10, 14, 0xff, 0x1a),
]):
    base = voice * 16
    dsp[base:base + 2] = bytes([left, right])
    dsp[base + 4:base + 7] = bytes([sample, decay, sustain])
dsp[0x3d] = 1 << 5
dsp[0x6c] |= 29

# Walking bass, rootless voicing, and (triplet, MIDI note) melody.
bars = [
    ([38, 41, 45, 44], [53, 60, 64], [(2, 69), (3, 72), (8, 76), (11, 75)]),
    ([43, 47, 50, 49], [53, 59, 64], [(0, 74), (5, 71), (6, 69), (9, 65)]),
    ([36, 40, 43, 47], [52, 59, 62], [(2, 67), (5, 71), (6, 74), (11, 71)]),
    ([42, 45, 48, 47], [52, 57, 60], [(0, 72), (3, 69), (8, 64)]),
    ([41, 45, 48, 47], [52, 57, 62], [(2, 64), (3, 67), (5, 69), (9, 72)]),
    ([40, 44, 47, 46], [50, 56, 65], [(0, 71), (5, 68), (8, 65), (11, 64)]),
    ([45, 48, 47, 46], [55, 60, 64], [(2, 67), (3, 72), (6, 76), (8, 79)]),
    ([45, 40, 37, 39], [55, 61, 65], [(0, 77), (3, 73), (5, 70), (6, 69)]),
]

code = bytearray()


def write(reg, value):
    # SPC700 MOV dp,#imm to the DSP address and data ports.
    code.extend([0x8f, reg, 0xf2, 0x8f, value, 0xf3])


for bar, (bass, chord, melody) in enumerate(bars):
    lead = dict(melody)
    for tick in range(12):
        notes = {}
        if tick % 3 == 0:
            notes[0] = bass[tick // 3]
        if tick in ((0, 5, 9) if bar % 2 == 0 else (2, 6)):
            notes.update(enumerate(chord, 1))
        if tick in lead:
            notes[4] = lead[tick]
        if tick in (0, 3, 5, 6, 9, 11):
            notes[5] = 60
        for voice, note in notes.items():
            pitch = round(4096 * 440 * 2 ** ((note - 69) / 12) / 500)
            write(voice * 16 + 2, pitch & 255)
            write(voice * 16 + 3, pitch >> 8)
        if notes:
            write(0x4c, sum(1 << voice for voice in notes))
        # MOV A,$FD / BEQ back until each timer pulse arrives.
        code.extend([0xe4, 0xfd, 0xf0, 0xfc] * 8)
code.extend([0x5f, 0, 0x10])  # JMP $1000
ram[0x1000:0x1000 + len(code)] = code
Path(__file__).with_suffix(".spc").write_bytes(image)
