"""Rebuild Flutto's checked-in app and Setup icons. No build-time dependency.

Edit crates/app/assets/brand/flutto/master.png, or add an exact-size PNG to
overrides/16.png, overrides/20.png, etc. Overrides are optional. The UI uses
32 and 96 px. Setup can use separate overrides/wizard-100.png (164x314) and
overrides/wizard-small-100.png (55x55), likewise at 125/150/175/200 percent.
Run python tools/flutto-icons.py [--check] with ImageMagick 7 on PATH.
"""
import argparse
from pathlib import Path
import struct
import subprocess

ROOT = Path(__file__).resolve().parents[1]
BRAND = ROOT / "crates/app/assets/brand/flutto"
SIZES = (16, 20, 24, 32, 40, 48, 64, 80, 96, 128, 256)


def convert(*args):
    return subprocess.check_output(["magick", *map(str, args)])


def source(key, width, height):
    override = BRAND / "overrides" / f"{key}.png"
    if not override.is_file():
        return None
    actual = convert("identify", "-format", "%wx%h", override).decode()
    if actual != f"{width}x{height}":
        raise ValueError(f"{override} must be {width}x{height}, found {actual}")
    return override


def png(n):
    path = source(n, n, n) or BRAND / "master.png"
    return convert(path, "-background", "none", "-resize", f"{n}x{n}",
                   "-gravity", "center", "-extent", f"{n}x{n}", "-strip", "PNG32:-")


def ico(frames):
    header = struct.pack("<HHH", 0, 1, len(frames))
    pos = len(header) + 16 * len(frames)
    for n, image in frames.items():
        header += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(image), pos)
        pos += len(image)
    return header + b"".join(frames.values())


def wizard(name, w, h, size):
    art = source(name, w, h)
    if art:
        args = [art]
    else:
        icon = source(size, size, size) or BRAND / "master.png"
        args = [icon, "-background", "none", "-resize", f"{size}x{size}",
                "-gravity", "center", "-extent", f"{w}x{h}"]
    pixels = convert(*args, "-flip", "-depth", "8", "BGRA:-")
    if len(pixels) != w * h * 4:
        raise ValueError(f"Invalid image for {name}")
    # BITMAPV5HEADER with explicit alpha masks; Inno preserves the transparent edges.
    head = struct.pack("<2sIII", b"BM", 138 + len(pixels), 0, 138)
    dib = struct.pack("<IiiHHIIiiII5I", 124, w, h, 1, 32, 3, len(pixels), 3780, 3780,
                      0, 0, 0xff0000, 0xff00, 0xff, 0xff000000, 0x73524742)
    return head + dib + bytes(48) + struct.pack("<IIII", 4, 0, 0, 0) + pixels


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    opt = parser.parse_args()
    frames = {n: png(n) for n in SIZES}
    products = {BRAND / "Flutto.ico": ico(frames), BRAND / "i32.png": frames[32],
                BRAND / "i96.png": frames[96]}
    for percent in (100, 125, 150, 175, 200):
        for tag, x, y, edge in [("", 164, 314, 132), ("small-", 55, 55, 48)]:
            name = f"wizard-{tag}{percent}"
            bmp = wizard(name, *(d * percent // 100 for d in (x, y, edge)))
            products[ROOT / "installer" / f"flutto-{name}.bmp"] = bmp
    for path, data in products.items():
        if path.is_file() and path.read_bytes() == data:
            continue
        if opt.check:
            raise SystemExit(f"Out of date: {path}")
        path.write_bytes(data)
    print(f"Flutto: {len(frames)} ICO sizes, {len(products)} assets verified")


if __name__ == "__main__":
    main()
