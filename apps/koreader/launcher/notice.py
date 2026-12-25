#!/usr/bin/env python3
"""Makes launcher/notice.h: the words the launcher puts on the panel while it unpacks
KOReader at its first start, as a picture (the launcher has no font).

  python3 apps/koreader/launcher/notice.py FONT.ttf

FONT.ttf: Noto Sans Regular, e.g. target/koreader/host-tree/fonts/noto/NotoSans-Regular.ttf
after `build.sh host` (SIL Open Font License). Needs Pillow. The result is committed;
run this again only to change the words.
"""
import sys

from PIL import Image, ImageDraw, ImageFont

LINES = ["Setting up KOReader", "This takes a moment, the first time only."]
SIZES = [40, 26]
W, H = 640, 150


def main(font_path):
    img = Image.new("L", (W, H), 255)
    d = ImageDraw.Draw(img)
    d.rectangle([0, 0, W - 1, H - 1], outline=0, width=3)
    y = 28
    for text, size in zip(LINES, SIZES):
        font = ImageFont.truetype(font_path, size)
        w = d.textlength(text, font=font)
        d.text(((W - w) / 2, y), text, fill=0, font=font)
        y += size + 22
    # 4 grey levels are plenty and keep the edges of the letters soft: 2 bits a pixel.
    px = img.load()
    out = bytearray()
    for yy in range(H):
        for xx in range(0, W, 4):
            b = 0
            for k in range(4):
                b |= (px[xx + k, yy] >> 6) << (6 - 2 * k)
            out.append(b)
    here = __file__.rsplit("/", 1)[0]
    with open(here + "/notice.h", "w") as f:
        f.write("/* Made by notice.py: \"%s\" / \"%s\", %dx%d, 2 bits a pixel\n" % (LINES[0], LINES[1], W, H))
        f.write(" * (0 black to 3 white), rows from the top, the leftmost pixel in the high bits. */\n")
        f.write("#define NOTICE_W %d\n#define NOTICE_H %d\n" % (W, H))
        f.write("static const unsigned char notice_bits[%d] = {\n" % len(out))
        for i in range(0, len(out), 20):
            f.write("\t" + ",".join(str(b) for b in out[i:i + 20]) + ",\n")
        f.write("};\n")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
