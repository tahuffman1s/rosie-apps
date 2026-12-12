"""Draws cover.png: a plain grey book cover, 300x450, without any library but zlib."""
import struct, zlib

W, H = 300, 450
rows = []
for y in range(H):
    row = bytearray()
    for x in range(W):
        v = 232
        if x < 14 or (x - 14) % 286 < 2:
            v = 60                                  # spine
        if 40 <= x < 260 and (70 <= y < 76 or 250 <= y < 253):
            v = 40                                  # rules
        if 60 <= x < 240 and 110 <= y < 220 and (y - 110) % 28 < 12 and x < 240 - ((y - 110) // 28) * 30:
            v = 30                                  # title lines
        cx, cy = x - 150, y - 345
        if cx * cx + cy * cy < 48 * 48 and (cx * cx + cy * cy > 40 * 40 or abs(cx) < 4 or abs(cy) < 4):
            v = 50                                  # a ship's wheel, more or less
        if x < 2 or y < 2 or x >= W - 2 or y >= H - 2:
            v = 0
        row.append(v)
    rows.append(b"\x00" + bytes(row))

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 0, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(__file__.replace("cover.py", "cover.png"), "wb").write(png)
