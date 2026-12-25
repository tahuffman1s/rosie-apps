#!/usr/bin/env python3
"""Helpers of apps/koreader/sim.sh.

  tools.py png FB OUT.png            the pretend panel (1200x825 bytes of grey, as /dev/fb0
                                     of eros) as a picture, turned upright (825x1200)
  tools.py play FIFO SCRIPT [arm]    writes the input events of SCRIPT to FIFO, as the
                                     kernel would (struct input_event of this computer, or
                                     of 32-bit ARM with `arm`)
  tools.py book OUT.epub             a small EPUB to open

SCRIPT, one step a line, `#` comments (positions are upright screen positions):
  wait MS
  tap X Y
  swipe X0 Y0 X1 Y1
  key CODE              Linux key code, down and up (104 page forward, 109 page back,
                        114 home, 116 power, 139 menu, 158 back)
  soft CODE             a key of Rosie's on-screen keyboard (EV_MSC 0x40; a character
                        code, 8 backspace, 13 enter, 27 put away)
  shot OUT.png          the panel as it is now (sim.sh names the panel in SIM_FB)
"""
import os
import struct
import sys
import time
import zipfile
import zlib

W, H = 1200, 825
EV_SYN, EV_KEY, EV_ABS, EV_MSC = 0, 1, 3, 4
ABS_MT_SLOT, ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_TRACKING_ID = 0x2F, 0x35, 0x36, 0x39


def png(fb, out):
    data = open(fb, "rb").read()[: W * H]
    # KOReader turns its picture a quarter turn to the left to draw on the panel as it
    # is wired; turn it back: upright (x, y) is panel (y, H - 1 - x).
    rows = []
    for y in range(W):
        row = bytes(data[(H - 1 - x) * W + y] for x in range(H))
        rows.append(b"\x00" + row)
    raw = zlib.compress(b"".join(rows), 6)

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    with open(out, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", H, W, 8, 0, 0, 0, 0)))
        f.write(chunk(b"IDAT", raw))
        f.write(chunk(b"IEND", b""))


def play(fifo, script, arm):
    fmt = "<IIHHi" if arm else "<qqHHi"
    tracking = [0]
    with open(fifo, "wb", buffering=0) as f:

        def send(*events):
            t = time.monotonic()
            sec, usec = int(t), int(t % 1 * 1e6)
            buf = b"".join(struct.pack(fmt, sec, usec, a, b, c) for a, b, c in events)
            f.write(buf + struct.pack(fmt, sec, usec, EV_SYN, 0, 0))

        def down(x, y):
            tracking[0] += 1
            send((EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, tracking[0]),
                 (EV_ABS, ABS_MT_POSITION_X, x), (EV_ABS, ABS_MT_POSITION_Y, y))

        def move(x, y):
            send((EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_POSITION_X, x), (EV_ABS, ABS_MT_POSITION_Y, y))

        def up():
            send((EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, -1))

        for line in open(script):
            words = line.split("#")[0].split()
            if not words:
                continue
            if words[0] == "shot":
                png(os.environ["SIM_FB"], words[1])
                continue
            cmd, args = words[0], [int(w) for w in words[1:]]
            if cmd == "wait":
                time.sleep(args[0] / 1000)
            elif cmd == "tap":
                down(args[0], args[1])
                time.sleep(0.08)
                up()
                time.sleep(0.4)
            elif cmd == "swipe":
                x0, y0, x1, y1 = args
                down(x0, y0)
                for i in range(1, 9):
                    time.sleep(0.02)
                    move(x0 + (x1 - x0) * i // 8, y0 + (y1 - y0) * i // 8)
                time.sleep(0.02)
                up()
                time.sleep(0.5)
            elif cmd == "key":
                send((EV_KEY, args[0], 1))
                time.sleep(0.05)
                send((EV_KEY, args[0], 0))
                time.sleep(0.4)
            elif cmd == "soft":
                send((EV_MSC, 0x40, args[0]))
                time.sleep(0.2)
            else:
                sys.exit("sim script: unknown step %r" % line.strip())


def book(out):
    para = "".join(
        "<p>Paragraph %d. The quick brown fox jumps over the lazy dog, and the dog, being lazy, lets it. "
        "A page of plain words is enough to see whether the panel is given what the reader drew.</p>" % i
        for i in range(1, 120)
    )
    with zipfile.ZipFile(out, "w") as z:
        z.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml",
                   '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                   '<rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
        z.writestr("content.opf",
                   '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="id">'
                   '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>A Test of the Panel</dc:title>'
                   '<dc:creator>rosie-apps</dc:creator><dc:language>en</dc:language><dc:identifier id="id">eros-koreader-sim</dc:identifier></metadata>'
                   '<manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>'
                   '<spine><itemref idref="c"/></spine></package>')
        z.writestr("c.xhtml",
                   '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>Test</title></head>'
                   "<body><h1>A Test of the Panel</h1>%s</body></html>" % para)


if __name__ == "__main__":
    if len(sys.argv) >= 4 and sys.argv[1] == "png":
        png(sys.argv[2], sys.argv[3])
    elif len(sys.argv) >= 4 and sys.argv[1] == "play":
        play(sys.argv[2], sys.argv[3], len(sys.argv) > 4 and sys.argv[4] == "arm")
    elif len(sys.argv) == 3 and sys.argv[1] == "book":
        book(sys.argv[2])
    else:
        sys.exit(__doc__)
