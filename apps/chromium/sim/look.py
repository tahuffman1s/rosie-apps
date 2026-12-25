"""Is the first page of site.py on the panel? python3 look.py PICTURE.png"""
import struct
import sys
import zlib

data = open(sys.argv[1], "rb").read()
at, w, raw = 8, 0, b""
while at < len(data):
    n, kind = struct.unpack(">I4s", data[at : at + 8])
    body = data[at + 8 : at + 8 + n]
    if kind == b"IHDR":
        w, h, depth, colour = struct.unpack(">IIBB", body[:10])
        assert (depth, colour) == (8, 0), "not an 8-bit grey picture"
    if kind == b"IDAT":
        raw += body
    at += 12 + n
raw, rows, last = zlib.decompress(raw), [], bytearray(w)
for y in range(h):
    f, line = raw[y * (w + 1)], bytearray(raw[y * (w + 1) + 1 : (y + 1) * (w + 1)])
    for x in range(w):
        a, b, c = (line[x - 1] if x else 0), last[x], (last[x - 1] if x else 0)
        p = a + b - c
        paeth = min((a, b, c), key=lambda v: abs(p - v))
        line[x] = (line[x] + (0, a, b, (a + b) // 2, paeth)[f]) & 255
    rows.append(line)
    last = line
# The page begins at row 112; its box is 300 dots high and half as wide as the page.
black = all(rows[y][x] == 0 for y in range(130, 390, 20) for x in range(20, 390, 20))
white = all(rows[y][x] == 255 for y in range(130, 390, 20) for x in range(440, 800, 20))
grey = all(rows[y][810] not in (0, 255) for y in range(440, 690, 20))
letters = any(rows[y][x] < 60 for y in range(720, 800) for x in range(0, 500))
if not (black and white and grey and letters):
    sys.exit("black box %s, white beside it %s, grey below %s, letters %s" % (black, white, grey, letters))
